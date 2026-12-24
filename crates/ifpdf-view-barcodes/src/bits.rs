//! One plate of a page as one bit a pixel, in tiles of
//! 256 × 256, and its lines as the places where dark and light change.

use std::sync::Arc;

/// The side of a tile in pixels.
pub const SIDE: u32 = 256;
/// The words of a tile: a row is four of 64 bits, the first pixel the lowest bit.
const WORDS: usize = 1024;
/// The words of a row of a tile.
const ROW: u32 = SIDE / 64;
/// The counts an `Arc` keeps beside what it shares.
const SHARE: usize = 2 * size_of::<usize>();
/// The bytes of a tile's own words.
const TILE_BYTES: usize = WORDS * size_of::<u64>() + SHARE;
/// The least sample that counts as ink where a plate names none: 50 %.
///
pub const DARK: u8 = 128;

#[derive(Clone, Default)]
enum Tile {
    /// Not drawn yet.
    #[default]
    Missing,
    /// All of it dark or all light.
    Even(bool),
    Bits(Arc<[u64; WORDS]>),
}

/// Where a plate of a page is dark. A tile not drawn yet is neither dark nor light. A clone is
/// cheap: it shares the tiles.
#[derive(Clone)]
pub struct Bits {
    width: u32,
    height: u32,
    /// Tiles in a row.
    across: u32,
    /// The least sample that counts as ink, 1 or more.
    dark: u8,
    tiles: Vec<Tile>,
}

impl Bits {
    /// A plate of this size in pixels, nothing of it drawn, dark from [`DARK`] on.
    pub fn new(width: u32, height: u32) -> Self {
        Self::dark_from(width, height, DARK)
    }

    /// [`Bits::new`] where a sample counts as ink from `dark` on: 1 takes every sample above 0,
    /// and 0, which would make bare paper dark, is raised to 1.
    pub fn dark_from(width: u32, height: u32, dark: u8) -> Self {
        let across = width.div_ceil(SIDE);
        let tiles = u64::from(across) * u64::from(height.div_ceil(SIDE));
        Self {
            width,
            height,
            across,
            dark: dark.max(1),
            tiles: vec![Tile::Missing; usize::try_from(tiles).unwrap_or(0)],
        }
    }

    /// The bytes the bits of a plate of this size take at the worst: every tile its own words of
    /// 8 KiB with the counts of their share, whatever part of it the page covers, and the table of
    /// tiles.
    pub fn most(width: u32, height: u32) -> u64 {
        let tiles = u64::from(width.div_ceil(SIDE)) * u64::from(height.div_ceil(SIDE));
        tiles.saturating_mul((TILE_BYTES + size_of::<Tile>()) as u64)
    }

    /// The bytes the bits take now: the table, and the words of each tile that has its own.
    pub fn held(&self) -> u64 {
        let words = self.tiles.iter().map(|tile| match tile {
            Tile::Bits(words) => size_of_val(words.as_ref()) + SHARE,
            Tile::Missing | Tile::Even(_) => 0,
        });
        (size_of_val(self.tiles.as_slice()) + words.sum::<usize>()) as u64
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Puts in the tile of this column and row: `samples` are its coverage row by row, 255 full
    /// ink, from the tile's own first pixel, a new row every `stride`. What the samples lack
    /// counts as no ink; a tile outside the page is left out.
    pub fn set_tile(&mut self, column: u32, row: u32, samples: &[u8], stride: usize) {
        let (Some(wide), Some(high)) = (
            self.width.checked_sub(column.saturating_mul(SIDE)),
            self.height.checked_sub(row.saturating_mul(SIDE)),
        ) else {
            return;
        };
        let (wide, high) = (wide.min(SIDE) as usize, high.min(SIDE) as usize);
        let mut bits = [0u64; WORDS];
        let mut dark = 0usize;
        for (line, words) in samples
            .chunks(stride.max(1))
            .zip(bits.as_chunks_mut::<{ ROW as usize }>().0)
            .take(high)
        {
            for (word, part) in words.iter_mut().zip(line.chunks(64)) {
                for (bit, sample) in part.iter().enumerate() {
                    *word |= u64::from(*sample >= self.dark) << bit;
                }
            }
            // The columns past the page's edge, when the stride brings them.
            for (index, word) in words.iter_mut().enumerate() {
                let left = wide.saturating_sub(index * 64);
                if left < 64 {
                    *word &= (1u64 << left) - 1;
                }
                dark += word.count_ones() as usize;
            }
        }
        let tile = match dark {
            0 => Tile::Even(false),
            all if all == wide * high => Tile::Even(true),
            _ => Tile::Bits(Arc::new(bits)),
        };
        let index = self.index(column, row);
        if column < self.across
            && let Some(place) = self.tiles.get_mut(index)
        {
            *place = tile;
        }
    }

    /// Takes over the tiles `other`, a plate of the same size and dark from the same sample, has
    /// drawn; a clone's cost.
    pub fn take(&mut self, other: &Bits) {
        if (self.width, self.height, self.dark) != (other.width, other.height, other.dark) {
            return;
        }
        for (mine, tile) in self.tiles.iter_mut().zip(&other.tiles) {
            if !matches!(tile, Tile::Missing) {
                *mine = tile.clone();
            }
        }
    }

    fn index(&self, column: u32, row: u32) -> usize {
        row as usize * self.across as usize + column as usize
    }

    fn tile(&self, column: u32, row: u32) -> &Tile {
        self.tiles
            .get(self.index(column, row))
            .unwrap_or(&Tile::Missing)
    }

    /// Whether the pixel is dark; `None` outside the page and where nothing is drawn yet.
    pub fn get(&self, x: i64, y: i64) -> Option<bool> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        if x >= self.width || y >= self.height {
            return None;
        }
        match self.tile(x / SIDE, y / SIDE) {
            Tile::Missing => None,
            Tile::Even(dark) => Some(*dark),
            Tile::Bits(bits) => Some(bit(bits, x % SIDE, y % SIDE)),
        }
    }

    /// Whether every tile under the rectangle `[x0, y0, x1, y1]` is drawn, its part outside the
    /// page aside.
    pub(crate) fn drawn(&self, [x0, y0, x1, y1]: [f64; 4]) -> bool {
        let tiles = |from: f64, to: f64, size: u32| {
            let last = (to.ceil().min(f64::from(size)) as u32).max(1) - 1;
            (from.max(0.0) as u32 / SIDE)..=(last / SIDE)
        };
        tiles(y0, y1, self.height).all(|row| {
            tiles(x0, x1, self.width).all(|column| !matches!(self.tile(column, row), Tile::Missing))
        })
    }

    /// The words of 64 pixels from the word `first` of the row `y` on, into `out`: the page's
    /// first pixel is the lowest bit of its first word. What is not drawn, and what lies past the
    /// page, is light.
    pub(crate) fn words(&self, y: u32, first: u32, out: &mut [u64]) {
        for (at, word) in (first..).zip(out.iter_mut()) {
            let left = self.width.saturating_sub(at.saturating_mul(64));
            *word = if y >= self.height || left == 0 {
                0
            } else {
                match self.tile(at / ROW, y / SIDE) {
                    Tile::Missing | Tile::Even(false) => 0,
                    Tile::Even(true) if left < 64 => (1u64 << left) - 1,
                    Tile::Even(true) => !0,
                    Tile::Bits(bits) => {
                        let index = (y % SIDE * ROW + at % ROW) as usize;
                        bits.get(index).copied().unwrap_or(0)
                    }
                }
            };
        }
    }

    /// Whether every tile under the rectangle `[x0, y0, x1, y1)` is even and of one color.
    pub(crate) fn even(&self, [x0, y0, x1, y1]: [u32; 4]) -> bool {
        let mut color = None;
        for row in y0 / SIDE..=(y1.max(1) - 1) / SIDE {
            for column in x0 / SIDE..=(x1.max(1) - 1) / SIDE {
                match (self.tile(column, row), color) {
                    (Tile::Even(dark), None) => color = Some(*dark),
                    (Tile::Even(dark), Some(other)) if *dark == other => {}
                    _ => return false,
                }
            }
        }
        true
    }

    /// The pixels from `from` up to `to` of the row `at`, or of the column `at` when `down`, as
    /// stretches with no gap of tiles not drawn. `to` ends at the page's edge.
    pub(crate) fn line(&self, down: bool, at: u32, from: u32, to: u32) -> Vec<Stretch> {
        let (length, breadth) = if down {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        };
        let mut walk = Walk::default();
        if at >= breadth {
            return walk.out;
        }
        let to = to.min(length);
        let mut here = from;
        while here < to {
            let end = ((here / SIDE + 1) * SIDE).min(to);
            let tile = if down {
                self.tile(at / SIDE, here / SIDE)
            } else {
                self.tile(here / SIDE, at / SIDE)
            };
            match tile {
                Tile::Missing => walk.gap(),
                Tile::Even(dark) => walk.run(here, end, *dark),
                Tile::Bits(bits) if down => {
                    for y in here..end {
                        walk.run(y, y + 1, bit(bits, at % SIDE, y % SIDE));
                    }
                }
                Tile::Bits(bits) => {
                    let mut x = here;
                    while x < end {
                        let word = (at % SIDE * ROW + x % SIDE / 64) as usize;
                        let word = bits.get(word).copied().unwrap_or(0) >> (x % 64);
                        let dark = word & 1 == 1;
                        let same = if dark { !word } else { word }.trailing_zeros();
                        let next = (x + same.min(64 - x % 64)).min(end);
                        walk.run(x, next, dark);
                        x = next;
                    }
                }
            }
            here = end;
        }
        walk.gap();
        walk.out
    }
}

fn bit(bits: &[u64; WORDS], x: u32, y: u32) -> bool {
    bits.get((y * ROW + x / 64) as usize)
        .is_some_and(|word| word >> (x % 64) & 1 == 1)
}

/// A part of a line drawn without a gap.
#[derive(Default)]
pub(crate) struct Stretch {
    /// Whether its first run is dark.
    pub dark: bool,
    /// Where each run begins, and the end of the last.
    pub edges: Vec<i32>,
}

/// Puts a line together from its runs.
#[derive(Default)]
struct Walk {
    out: Vec<Stretch>,
    open: Stretch,
    /// The color of the last run, and its end.
    dark: bool,
    end: u32,
}

impl Walk {
    fn run(&mut self, from: u32, to: u32, dark: bool) {
        if self.open.edges.is_empty() {
            self.open.dark = dark;
            self.open.edges.push(from as i32);
        } else if dark != self.dark {
            self.open.edges.push(from as i32);
        }
        self.dark = dark;
        self.end = to;
    }

    fn gap(&mut self) {
        if !self.open.edges.is_empty() {
            self.open.edges.push(self.end as i32);
            self.out.push(std::mem::take(&mut self.open));
        }
    }
}
