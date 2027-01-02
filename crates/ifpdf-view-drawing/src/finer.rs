//! A cell's picture made from finer tiles in memory and, where it has no exact one, at k 1 in the disk
//! store: which
//! tiles ([`finer`]) and their plates reduced to the cell's ppi
//! ([`Finer::reduce`]), a stand-in until the cell's own tile is drawn. Where the ratio is the
//! window's 2 or 4 and the finer tiles are of k 1, it is the own tile, byte for byte, on a page whose
//! sides are whole pixels: the engine averages the same samples. On another the pixels in which a
//! side of the page ends are whole or empty in the own tile, as without smoothing,
//! and here a mean of the finer pixels, which end nearer to that side; and as the own tile's
//! samples are no more those of the finer raster but the cell's raster times k, the sample whose
//! corner alone a slanted edge touches may be painted in one of the two only. Lines of
//! width 0, and those thinner than a pixel with `/SA true`, aside: the own tile has them a pixel wide
//! (`Options::output_pixel`), the finer tiles a pixel of their own, so here they stay gray until the
//! own tile comes. So do the straight horizontal
//! and vertical lines of any width with `/SA true`: the own tile has them on its whole pixels, the
//! finer tiles on theirs.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ifpdf_view_document::Document;

use crate::{
    DrawError, Drawn, Lines, Plate, ROUGH_K, Region, Render, TILE_SIDE, Tile, TileCache, TileKey,
    tile_region,
};

/// The most a finer tile's ppi may be over the cell's, within a hundredth: three clicks out.
pub const FINER_RATIO: u32 = 8;

/// The bytes of finer planes one call of [`finer`] gives to read, one cell's always.
pub const FINER_BYTES: u64 = 64 << 20;

/// A tile a finer cell is held by.
#[derive(Clone, Copy)]
struct Held {
    k: u8,
    /// The count of its plates; 1 on disk, where a file tells it once it is read.
    plates: usize,
    /// It is read from the disk store, at k 1.
    disk: bool,
}

/// A level's cells in memory and on disk, each with its tiles.
type Cells = HashMap<(u32, u32), Vec<Held>>;

/// The tile a finer cell is read from, and whether it is sharp there; none where the cell is not
/// held, or not taken.
type Pick = Option<(Held, bool)>;

/// A level's tiles, and how its raster lies on the cell's.
struct Level {
    scale: Scale,
    held: Cells,
}

/// From a finer raster to a coarser one of the same page, in units of 1/`to` of a finer pixel: a
/// coarse pixel is `from` units wide, a finer one `to`. The rasters share the page's bottom, so
/// the coarse rows stand `down` units lower than their number says.
#[derive(Clone, Copy, Debug)]
struct Scale {
    from: u32,
    to: u32,
    /// The finer raster.
    raster: (u32, u32),
    down: i64,
}

impl Scale {
    fn new((from, raster): (u32, (u32, u32)), (to, coarse): (u32, (u32, u32))) -> Scale {
        Scale {
            from,
            to,
            raster,
            down: i64::from(raster.1) * i64::from(to) - i64::from(coarse.1) * i64::from(from),
        }
    }

    /// Whether `k` samples a side of a finer pixel give a coarse one a window's `ceiling` of them,
    /// within a hundredth, for ppi are rounded.
    fn sharp(&self, k: u8, ceiling: u8) -> bool {
        100 * u64::from(self.from) * u64::from(k) >= 99 * u64::from(ceiling) * u64::from(self.to)
    }

    fn across(&self, start: u32, length: u32) -> Axis {
        self.axis(start, length, 0, self.raster.0)
    }

    fn along(&self, start: u32, length: u32) -> Axis {
        self.axis(start, length, self.down, self.raster.1)
    }

    /// The finer pixels under the coarse ones from `start` on, and the cells they lie in. Beyond
    /// the finer raster is paper: the first and the last cell bear the pixels there.
    fn axis(&self, start: u32, length: u32, shift: i64, size: u32) -> Axis {
        let (from, to) = (i64::from(self.from), i64::from(self.to));
        let (low, high) = (i64::from(start), i64::from(start) + i64::from(length));
        let first = (low * from + shift).div_euclid(to).max(0);
        let last = up(high * from + shift, to).min(i64::from(size));
        let side = i64::from(TILE_SIDE);
        let mut cells = Vec::new();
        if first < last {
            let (one, end) = (first / side, (last - 1) / side);
            for cell in one..=end {
                let begins = up(cell * side * to - shift, from).clamp(low, high);
                let ends = ((cell + 1) * side * to - shift).div_euclid(from);
                cells.push(Under {
                    cell: whole(cell),
                    begins: if cell == one { start } else { whole(begins) },
                    ends: whole(if cell == end {
                        high
                    } else {
                        ends.clamp(low, high)
                    }),
                });
            }
        }
        Axis {
            cells,
            pixels: whole((last - first).max(0)),
        }
    }
}

/// ⌈`a` / `b`⌉ of a positive `b`.
fn up(a: i64, b: i64) -> i64 {
    (a + b - 1).div_euclid(b)
}

fn whole(value: i64) -> u32 {
    u32::try_from(value.max(0)).unwrap_or(u32::MAX)
}

/// The finer cells under a side of a cell, and the count of the finer pixels under it.
struct Axis {
    cells: Vec<Under>,
    pixels: u32,
}

/// A finer cell under a side of a cell: the coarse pixels that begin with it and that end with it,
/// those lying on its neighbor too left out.
struct Under {
    cell: u32,
    begins: u32,
    ends: u32,
}

/// A rectangle of a cell that one level's tiles cover whole.
#[derive(Clone, Debug)]
struct Covered {
    region: Region,
    scale: Scale,
    /// The finer cells under it, each with its k and whether it is read from the disk store.
    cells: Vec<(u32, u32, u8, bool)>,
    /// The least k among them.
    k: u8,
    /// The bytes of the finer planes under it, by the share of its cells that memory holds.
    bytes: u64,
    /// The bytes of one plane of the whole cells read from the disk: how many planes they hold a
    /// file tells once it is read.
    files: u64,
}

impl Covered {
    fn area(&self) -> u64 {
        u64::from(self.region.width) * u64::from(self.region.height)
    }

    /// The samples a side of a coarse pixel it gives, in parts of the coarse ppi.
    fn samples(&self) -> u64 {
        u64::from(self.scale.from) * u64::from(self.k)
    }

    fn holds(&self, inner: Region) -> bool {
        let outer = self.region;
        inner.x >= outer.x
            && inner.y >= outer.y
            && inner.x + inner.width <= outer.x + outer.width
            && inner.y + inner.height <= outer.y + outer.height
    }
}

impl Level {
    /// The tile a held cell is read from: of the least k that reaches the ceiling, nearest the own
    /// tile's samples, else of the greatest; and whether it reaches it.
    fn pick(&self, cell: (u32, u32), ceiling: u8) -> Pick {
        let held = self.held.get(&cell)?;
        let sharp = held.iter().filter(|of| self.scale.sharp(of.k, ceiling));
        if let Some(of) = sharp.min_by_key(|of| of.k) {
            return Some((*of, true));
        }
        Some((*held.iter().max_by_key(|of| of.k)?, false))
    }

    /// The rectangles of the cell of `region` that this level's tiles cover whole, none of them
    /// wider where it is: by the sharp tiles alone, or by all.
    fn covered(&self, region: Region, ceiling: u8, sharp: bool) -> Vec<Covered> {
        let across = self.scale.across(region.x, region.width);
        let along = self.scale.along(region.y, region.height);
        let pick = |row: &Under, column: &Under| {
            self.pick((column.cell, row.cell), ceiling)
                .filter(|(_, reaches)| *reaches || !sharp)
        };
        let grid: Vec<Vec<Pick>> = (along.cells.iter())
            .map(|row| {
                across
                    .cells
                    .iter()
                    .map(|column| pick(row, column))
                    .collect()
            })
            .collect();
        let mut found = Vec::new();
        for top in 0..grid.len() {
            let mut all = vec![true; across.cells.len()];
            for bottom in top..grid.len() {
                for (all, held) in all.iter_mut().zip(grid.get(bottom).into_iter().flatten()) {
                    *all &= held.is_some();
                }
                let mut left = 0;
                for run in all.chunk_by(|a, b| a == b) {
                    let columns = left..left + run.len();
                    left = columns.end;
                    if run.first() == Some(&true) {
                        found.extend(self.rectangle(
                            &across,
                            &along,
                            columns,
                            top..bottom + 1,
                            &grid,
                        ));
                    }
                }
            }
        }
        found
    }

    fn rectangle(
        &self,
        across: &Axis,
        along: &Axis,
        columns: std::ops::Range<usize>,
        rows: std::ops::Range<usize>,
        grid: &[Vec<Pick>],
    ) -> Option<Covered> {
        let wide = across.cells.get(columns.clone())?;
        let high = along.cells.get(rows.clone())?;
        let side = |of: &[Under]| {
            let (begins, ends) = (of.first()?.begins, of.last()?.ends);
            (begins < ends).then(|| (begins, ends - begins))
        };
        let ((x, width), (y, height)) = (side(wide)?, side(high)?);
        let mut cells = Vec::with_capacity(wide.len() * high.len());
        let (mut least, mut most, mut files) = (u8::MAX, 0, 0u64);
        for (row, held) in high.iter().zip(grid.get(rows)?) {
            for (column, held) in wide.iter().zip(held.get(columns.clone())?) {
                let (Held { k, plates, disk }, _) = (*held)?;
                cells.push((column.cell, row.cell, k, disk));
                least = least.min(k);
                if disk {
                    files += 1;
                } else {
                    most = most.max(plates);
                }
            }
        }
        let read = |axis: Axis| u64::from(axis.pixels);
        let pixels = read(self.scale.across(x, width)) * read(self.scale.along(y, height));
        let count = |of: usize| u64::try_from(of).unwrap_or(u64::MAX);
        let all = count(cells.len()).max(1);
        Some(Covered {
            region: Region {
                x,
                y,
                width,
                height,
            },
            scale: self.scale,
            cells,
            k: least,
            bytes: pixels * count(most) * (all - files) / all,
            // A file is read whole.
            files: files * u64::from(TILE_SIDE * TILE_SIDE),
        })
    }
}

/// What a cell's stand-in is made from: the largest rectangle one level's
/// sharp tiles cover, at equal areas of the least ppi; where none does, or where one level's tiles
/// cover a larger one round it, that of all the tiles, at equal areas of the most samples, the
/// sharp one laid into it.
fn choose(levels: &[Level], region: Region, ceiling: u8) -> Option<(Covered, Option<Covered>)> {
    let covered = |sharp: bool| {
        (levels.iter()).flat_map(move |level| level.covered(region, ceiling, sharp).into_iter())
    };
    let sharp = covered(true).max_by_key(|of| (of.area(), Reverse(of.scale.from)));
    if sharp.as_ref().is_some_and(|sharp| sharp.region == region) {
        return sharp.map(|sharp| (sharp, None));
    }
    let round = |of: &Covered| {
        (sharp.as_ref()).is_none_or(|sharp| of.area() > sharp.area() && of.holds(sharp.region))
    };
    let by = |of: &Covered| (of.area(), of.samples(), Reverse(of.scale.from));
    match covered(false).filter(round).max_by_key(by) {
        Some(wide) => Some((wide, sharp)),
        None => sharp.map(|sharp| (sharp, None)),
    }
}

/// A rectangle of a cell with the finer tiles that cover it, held.
#[derive(Clone, Debug)]
struct Patch {
    region: Region,
    scale: Scale,
    tiles: Vec<Arc<Tile>>,
}

/// A cell's finer tiles, chosen by [`finer`]: the larger rectangle, and the sharp one laid into
/// it where it is not the larger itself.
#[derive(Clone, Debug)]
pub struct Finer {
    key: TileKey,
    wide: Patch,
    sharp: Option<Patch>,
}

/// The stand-ins of `cells` of a page's raster at `ppi`, in their order, by the tiles in memory at
/// most [`FINER_RATIO`] times finer under a smoothing `ceiling`: at most `most` of them and
/// [`FINER_BYTES`] of finer planes, one cell always; and how many of the cells were looked at, for
/// a cell with no finer tile is passed over. With `rough`, rough tiles too, where no exact one
/// covers as much: a stand-in is only shown, but a tool's marks would read it. A cell of a
/// level that memory has no exact tile of is read from the disk where the store's index holds it at
/// k 1, before a rough one: a rectangle may mix both sources. A tile from the disk is counted
/// whole, by the most planes of those read before in the call and then by what it held, and put in
/// no cache: so the first cell from the disk is taken whatever it holds. No tile's recency in
/// memory changes. Never on the interface thread: it lists the cache and reads files.
pub fn finer(
    cache: &TileCache,
    render: &dyn Render,
    document: &Document,
    (page, ppi): (usize, u32),
    drawn: &Drawn,
    (ceiling, rough): (u8, bool),
    (cells, most): (&[(u32, u32)], usize),
) -> Result<(Vec<Finer>, usize), DrawError> {
    let cache = &cache.of(drawn);
    let of = (document.hash(), drawn.options(), page);
    let mut held: BTreeMap<u32, Cells> = BTreeMap::new();
    let last = u64::from(ppi) * u64::from(FINER_RATIO) * 101 / 100;
    for (key, plates) in cache.finer_than(of, ppi, last, rough) {
        let cells = held.entry(key.ppi).or_default();
        let tiles = cells.entry((key.column, key.row)).or_default();
        tiles.push(Held {
            k: key.k,
            plates,
            disk: false,
        });
    }
    let store = cache.store();
    for (level, cells) in store.map_or_else(Vec::new, |store| store.levels_k1(of, ppi, last)) {
        let held = held.entry(level).or_default();
        for cell in cells {
            let tiles = held.entry(cell).or_default();
            if tiles.iter().all(|of| of.k == ROUGH_K) {
                tiles.push(Held {
                    k: 1,
                    plates: 1,
                    disk: true,
                });
            }
        }
    }
    let coarse = render.raster(document, page, ppi)?;
    let mut levels = Vec::with_capacity(held.len());
    for (level, held) in held {
        let raster = render.raster(document, page, level)?;
        let scale = Scale::new((level, raster), (ppi, coarse));
        levels.push(Level { scale, held });
    }
    let (mut taken, mut looked, mut bytes) = (Vec::new(), 0, 0u64);
    // The most planes of a tile this call has read from the disk.
    let mut most_read = 0u64;
    for &(column, row) in cells {
        if taken.len() >= most {
            break;
        }
        let region = tile_region(column, row, coarse);
        if let Some((wide, sharp)) = choose(&levels, region, ceiling) {
            let likely = |of: &Covered| {
                let files = of.files.saturating_mul(most_read);
                of.bytes.saturating_add(files)
            };
            let read = likely(&wide).saturating_add(sharp.as_ref().map_or(0, likely));
            if bytes.saturating_add(read) > FINER_BYTES && !taken.is_empty() {
                break;
            }
            let mut pin = |of: Covered| {
                bytes = bytes.saturating_add(of.bytes);
                let tile = |&(column, row, k, disk): &(u32, u32, u8, bool)| {
                    let key = key(document, (page, of.scale.from), drawn, (column, row, k));
                    let Some(store) = store.filter(|_| disk) else {
                        return cache.peek(&key);
                    };
                    let (tile, _) = store.read(&key, of.scale.raster, 1)?;
                    bytes = bytes.saturating_add(tile.full_bytes());
                    most_read = most_read.max(u64::try_from(tile.planes()).unwrap_or(u64::MAX));
                    Some(Arc::new(tile))
                };
                Some(Patch {
                    region: of.region,
                    scale: of.scale,
                    tiles: of.cells.iter().map(tile).collect::<Option<_>>()?,
                })
            };
            // A tile let go since the listing leaves the cell without a stand-in.
            let sharp = match sharp {
                Some(sharp) => pin(sharp).map(Some),
                None => Some(None),
            };
            if let (Some(wide), Some(sharp)) = (pin(wide), sharp) {
                let key = key(document, (page, ppi), drawn, (column, row, 0));
                taken.push(Finer { key, wide, sharp });
            }
        }
        looked += 1;
    }
    Ok((taken, looked))
}

fn key(
    document: &Document,
    (page, ppi): (usize, u32),
    drawn: &Drawn,
    (column, row, k): (u32, u32, u8),
) -> TileKey {
    TileKey {
        hash: document.hash(),
        options: drawn.options(),
        page,
        ppi,
        k,
        column,
        row,
    }
}

impl Finer {
    /// The cell's key at k 0, which the engine never gives: no exact tile has it, and a stand-in is
    /// kept in no map by it, where a rough tile's may be ([`ROUGH_K`]).
    pub fn key(&self) -> TileKey {
        self.key
    }

    /// The rectangle of the cell its tile covers.
    pub fn region(&self) -> Region {
        self.wide.region
    }

    /// The finer plates reduced to the cell's ppi ("The reduction"): every plate of any of the
    /// tiles, the first one's order first, the pixels of the sharp rectangle over the larger's. Of
    /// tiles with lines the share is reduced as a plate, and the inks to a line's whole ones: their
    /// mean weighted with the share, the ground's where that is 0.
    pub fn reduce(&self) -> Tile {
        let patches = || std::iter::once(&self.wide).chain(&self.sharp);
        let mut plates: Vec<Plate> = Vec::new();
        let region = self.wide.region;
        let pixels = size(region.width) * size(region.height);
        let tiles = || patches().flat_map(|of| &of.tiles);
        let mut lines = tiles().any(|tile| tile.lines.is_some()).then(|| Lines {
            share: vec![0; pixels],
            ground: Vec::new(),
        });
        // The shares' sums a pixel, whole.
        let mut shares = vec![0u64; if lines.is_some() { pixels } else { 0 }];
        if let Some(lines) = &mut lines {
            for patch in patches() {
                let share = |tile: &Tile| tile.lines.as_ref().map(|of| of.share.clone());
                let area = patch.area();
                patch.sum(&patch.planes(share), region, |at, sum| {
                    if let (Some(share), Some(whole)) =
                        (lines.share.get_mut(at), shares.get_mut(at))
                    {
                        (*share, *whole) = (mean(sum, area), sum);
                    }
                });
            }
        }
        for plate in patches()
            .flat_map(|of| &of.tiles)
            .flat_map(|tile| &tile.plates)
        {
            if plates.iter().any(|known| known.name == plate.name) {
                continue;
            }
            let name = plate.name.as_str();
            let mut samples = vec![0; pixels];
            if let Some(lines) = &mut lines {
                let ground =
                    tiles().find(|tile| tile.lines.is_some() && tile.plate(name).is_some());
                let ground = ground.map_or(0, |tile| tile.ground(name));
                samples.fill(ground);
                for patch in patches() {
                    let inks = |tile: &Tile| {
                        let share = &tile.lines.as_ref()?.share;
                        let of = tile.plate(name)?.samples.iter().zip(share);
                        Some(
                            of.map(|(v, share)| u16::from(*v) * u16::from(*share))
                                .collect(),
                        )
                    };
                    patch.sum(&patch.planes(inks), region, |at, sum| {
                        let whole = shares.get(at).copied().unwrap_or(0);
                        let share = lines.share.get(at).copied().unwrap_or(0);
                        if let Some(sample) = samples.get_mut(at) {
                            *sample = if share == 0 { ground } else { mean(sum, whole) };
                        }
                    });
                }
                lines.ground.push(ground);
            } else {
                for patch in patches() {
                    patch.reduce(name, &mut samples, region);
                }
            }
            plates.push(plate.like(samples));
        }
        Tile {
            key: self.key,
            region,
            plates,
            lines,
            ring: None,
            free: false,
        }
    }
}

/// A finer tile's plane: its region and its samples.
type Finest<'a, T> = (Region, std::borrow::Cow<'a, [T]>);

/// `sum` over `of`, rounded at the half up; 0 over nothing.
fn mean(sum: u64, of: u64) -> u8 {
    let mean = (sum + of / 2).checked_div(of).unwrap_or(0);
    u8::try_from(mean).unwrap_or(u8::MAX)
}

fn size(side: u32) -> usize {
    usize::try_from(side).unwrap_or(usize::MAX)
}

impl Patch {
    /// The plate `name` over the patch's pixels, written into `samples` of `whole`, which holds
    /// them: each the mean of the finer pixels under it by their overlap, rounded at the half up,
    /// as the engine averages its own samples; outside the finer raster, and in a tile without
    /// the plate, nothing is printed.
    fn reduce(&self, name: &str, samples: &mut [u8], whole: Region) {
        let tiles: Vec<Finest<'_, u8>> = (self.tiles.iter())
            .filter_map(|tile| Some((tile.region, tile.plate(name)?.samples[..].into())))
            .collect();
        let area = self.area();
        self.sum(&tiles, whole, |at, sum| {
            if let Some(sample) = samples.get_mut(at) {
                *sample = mean(sum, area);
            }
        });
    }

    /// The units of overlap in a coarse pixel.
    fn area(&self) -> u64 {
        u64::from(self.scale.from) * u64::from(self.scale.from)
    }

    /// What `of` makes of each finer tile, those it makes nothing of left out.
    fn planes<T: Clone>(&self, of: impl Fn(&Tile) -> Option<Vec<T>>) -> Vec<Finest<'_, T>> {
        let made = |tile: &Arc<Tile>| Some((tile.region, of(tile)?.into()));
        self.tiles.iter().filter_map(made).collect()
    }

    /// Gives `out` each of the patch's pixels, by its place in `whole`, which holds them, and the
    /// sum of the finer samples under it by their overlap.
    fn sum<T: Copy + Into<u32>>(
        &self,
        tiles: &[Finest<'_, T>],
        whole: Region,
        mut out: impl FnMut(usize, u64),
    ) where
        [T]: ToOwned<Owned = Vec<T>>,
    {
        let Scale { from, to, .. } = self.scale;
        let (from, to) = (u64::from(from), u64::from(to));
        // The finer columns under the patch, from `first`, and where each side of a coarse pixel
        // falls among them: whole columns before it and the units into the next.
        let wide = u64::from(self.scale.raster.0);
        let edge = |x: u32| (u64::from(x) * from).min(wide * to);
        let region = self.region;
        let first = edge(region.x) / to;
        let sides: Vec<(usize, u64)> = (region.x..=region.x + region.width)
            .map(|x| (index(edge(x) / to - first), edge(x) % to))
            .collect();
        let count = sides.last().map_or(0, |(at, _)| at + 1);
        let mut sums = vec![0u32; count];
        let mut before = vec![0u64; count];
        let (width, skip) = (size(whole.width).max(1), size(region.x - whole.x));
        for y in region.y..region.y + region.height {
            let row = size(y - whole.y) * width + skip;
            self.add_rows(tiles, y, first, &mut sums);
            if sums.iter().all(|sum| *sum == 0) {
                (row..row + size(region.width)).for_each(|at| out(at, 0));
                continue;
            }
            let mut sum = 0u64;
            for (before, column) in before.iter_mut().zip(&sums) {
                *before = sum;
                sum += u64::from(*column);
            }
            let at = |&(column, units): &(usize, u64)| {
                let whole = before.get(column).map_or(0, |before| before * to);
                whole + sums.get(column).map_or(0, |sum| u64::from(*sum) * units)
            };
            let mut left = sides.first().map_or(0, at);
            for (place, side) in (row..).zip(sides.iter().skip(1)) {
                let right = at(side);
                out(place, right - left);
                left = right;
            }
        }
    }

    /// Sums the finer rows under the coarse row `y` by their overlap, column by column from
    /// `first`: a sample of 16 bits fits up to 65,536 ppi.
    fn add_rows<T: Copy + Into<u32>>(
        &self,
        tiles: &[Finest<'_, T>],
        y: u32,
        first: u64,
        sums: &mut [u32],
    ) where
        [T]: ToOwned<Owned = Vec<T>>,
    {
        sums.fill(0);
        let (from, to) = (i64::from(self.scale.from), i64::from(self.scale.to));
        let top = i64::from(y) * from + self.scale.down;
        let bottom = top + from;
        for (region, samples) in tiles {
            let (upper, lower) = (i64::from(region.y), i64::from(region.y + region.height));
            let rows = top.div_euclid(to).max(upper)..up(bottom, to).min(lower);
            // The tile's columns before the patch's first, and the patch's before the tile's.
            let x = u64::from(region.x);
            let (cut, skip) = (
                index(first.saturating_sub(x)),
                index(x.saturating_sub(first)),
            );
            for row in rows {
                let over = bottom.min((row + 1) * to) - top.max(row * to);
                let over = u32::try_from(over).unwrap_or(0);
                let width = size(region.width);
                let start = index((row - upper).unsigned_abs()) * width;
                let Some(row) = samples.get(start + cut.min(width)..start + width) else {
                    continue;
                };
                for (sum, v) in sums.iter_mut().skip(skip).zip(row) {
                    *sum += over * (*v).into();
                }
            }
        }
    }
}

fn index(value: u64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiles::tests::document;
    use crate::{Composite, OwnColor, PlatesRequest, ShownInks, TileStore, WideColor, tile_cells};
    use ifpdf_view_document::Document;

    /// A page of these points, its raster rounded as the engine's; it draws nothing.
    struct Sheet([f64; 2]);

    impl Render for Sheet {
        fn plates(&self, _: &Document, _: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
            unreachable!("a stand-in asks no plates")
        }
        fn composite(
            &self,
            _: &Document,
            _: &Tile,
            _: &ShownInks,
        ) -> Result<Composite<u16>, DrawError> {
            unreachable!()
        }
        fn tints(&self, _: &Document, _: [u16; 4]) -> Result<OwnColor, DrawError> {
            unreachable!()
        }
        fn from_lab(&self, _: [f32; 3]) -> Result<WideColor, DrawError> {
            unreachable!()
        }
        fn to_lab(&self, _: WideColor) -> Result<[f32; 3], DrawError> {
            unreachable!()
        }
        fn size(&self, _: &Document, _: usize) -> Result<[f64; 2], DrawError> {
            Ok(self.0)
        }
        fn raster(&self, _: &Document, _: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
            let [width, height] = self
                .0
                .map(|side| (side * f64::from(ppi) / 72.0).round() as u32);
            Ok((width, height))
        }
    }

    /// A plate's name and its value at a pixel of the raster.
    type Painted<'a> = (&'a str, &'a dyn Fn(u32, u32) -> u8);

    /// Puts a tile of `key` with the `plates`.
    fn put(cache: &TileCache, key: TileKey, raster: (u32, u32), plates: &[Painted]) {
        let region = tile_region(key.column, key.row, raster);
        let plates = (plates.iter())
            .map(|(name, value)| {
                Plate::new(
                    *name,
                    None,
                    (region.y..region.y + region.height)
                        .flat_map(|y| (region.x..region.x + region.width).map(move |x| value(x, y)))
                        .collect::<Vec<u8>>(),
                )
            })
            .collect();
        drop(cache.put(Tile {
            key,
            region,
            plates,
            lines: None,
            ring: None,
            free: false,
        }));
    }

    /// The reduction's formula, pixel by pixel in whole numbers, of a finer plate `v`.
    fn formula(scale: Scale, (x, y): (u32, u32), v: &dyn Fn(u32, u32) -> u8) -> u8 {
        let (from, to) = (i128::from(scale.from), i128::from(scale.to));
        let spans = |at: u32, down: i64, size: u32| {
            let low = i128::from(at) * from + i128::from(down);
            let part = move |of: u32| {
                let start = i128::from(of) * to;
                (low + from).min(start + to) - low.max(start)
            };
            let near = low.div_euclid(to).max(0)..(low + from).div_euclid(to) + 1;
            let cells = near
                .filter(move |of| *of < i128::from(size))
                .map(|of| of as u32);
            (cells.map(move |of| (of, part(of)))).filter(|(_, part)| *part > 0)
        };
        let rows = spans(y, scale.down, scale.raster.1);
        let sum: i128 = rows
            .flat_map(|(row, high)| {
                let columns = spans(x, 0, scale.raster.0);
                columns.map(move |(column, wide)| (column, row, wide * high))
            })
            .map(|(column, row, share)| share * i128::from(v(column, row)))
            .sum();
        let area = from * from;
        ((sum + area / 2) / area) as u8
    }

    /// stand-ins from k 1 tiles on disk equal those from the same tiles
    /// in memory, at a ratio of 2 (the own tile) and of 3 (a stand-in); no tile read for them
    /// enters the cache; one call reads at most [`FINER_BYTES`] of files, one cell's always.
    /// the same of a level partly in memory: only the tiles memory has
    /// no exact ones of are read, and they count against the bytes beside memory's.
    #[test]
    fn stand_ins_from_the_disk_are_those_from_memory() {
        let one = document(1);
        let drawn = Drawn::default();
        let noise = |x: u32, y: u32| (x.wrapping_mul(97) ^ y.wrapping_mul(57) ^ (x * y)) as u8;
        let folder = std::env::temp_dir().join(format!("ifpdf-view-finer-{}", std::process::id()));
        let whole = |(width, height): (u32, u32)| {
            let region = Region {
                x: 0,
                y: 0,
                width,
                height,
            };
            tile_cells(region, (width, height)).unwrap()
        };
        let sheet = Sheet([300.0, 200.0]);
        for from in [144, 216] {
            let raster = |ppi| sheet.raster(&one, 1, ppi).unwrap();
            let (fine, coarse) = (raster(from), raster(72));
            let memory = TileCache::new(u64::MAX, None);
            let keys: Vec<TileKey> = (whole(fine).into_iter())
                .map(|(column, row)| key(&one, (1, from), &drawn, (column, row, 1)))
                .collect();
            std::fs::remove_dir_all(&folder).ok();
            let store = TileStore::open(&folder, u64::MAX).unwrap();
            for key in &keys {
                put(&memory, *key, fine, &[("Noise", &noise)]);
                store.write(memory.peek(key).unwrap(), Arc::default(), 1);
            }
            store.settle();
            let disk = TileCache::new(u64::MAX, Some(store.clone()));
            let cells = whole(coarse);
            let stand = |cache: &TileCache, rough: bool| {
                let (made, looked) = finer(
                    cache,
                    &sheet,
                    &one,
                    (1, 72),
                    &drawn,
                    (1, rough),
                    (&cells, usize::MAX),
                )
                .unwrap();
                assert_eq!(looked, cells.len());
                made.iter().map(Finer::reduce).collect::<Vec<Tile>>()
            };
            let expected = stand(&memory, false);
            assert_eq!(
                stand(&disk, false),
                expected,
                "the same stand-ins at {from}"
            );
            assert!(store.reads() > 0, "read from the disk at {from}");
            assert!(
                keys.iter().all(|key| !disk.contains(key)),
                "no tile read enters the cache at {from}"
            );
            if from != 144 {
                continue;
            }

            // of 3 × 2 finer cells memory has the first column, and the second one rough; the
            // disk has all but the first column's lower tile.
            std::fs::remove_dir_all(&folder).ok();
            let store = TileStore::open(&folder, u64::MAX).unwrap();
            let both = TileCache::new(u64::MAX, Some(store.clone()));
            let other = |x: u32, y: u32| !noise(x, y);
            for key in &keys {
                match key.column {
                    0 => put(&both, *key, fine, &[("Noise", &noise)]),
                    1 => {
                        let rough = TileKey { k: ROUGH_K, ..*key };
                        put(&both, rough, fine, &[("Noise", &other)]);
                    }
                    _ => {}
                }
                if (key.column, key.row) != (0, 1) {
                    store.write(memory.peek(key).unwrap(), Arc::default(), 1);
                }
            }
            store.settle();
            let before = store.reads();
            assert_eq!(stand(&both, true), expected, "a level in both");
            assert_eq!(store.reads() - before, 4, "what memory has is not read");
        }

        // Four cells of 2 × 2 finer tiles of 65 plates: a cell's tiles are over 16 MiB, three fit
        // in the bytes, the fourth would pass them, however short their files are.
        let sheet = Sheet([512.0, 512.0]);
        let fine = sheet.raster(&one, 1, 144).unwrap();
        std::fs::remove_dir_all(&folder).ok();
        let store = TileStore::open(&folder, u64::MAX).unwrap();
        let plate = vec![7u8; (TILE_SIDE * TILE_SIDE) as usize];
        let tile = |(column, row): (u32, u32)| Tile {
            key: key(&one, (1, 144), &drawn, (column, row, 1)),
            region: tile_region(column, row, fine),
            plates: (0..65)
                .map(|at| Plate::new(format!("P{at}"), None, plate.clone()))
                .collect(),
            lines: None,
            ring: None,
            free: false,
        };
        for cell in whole(fine) {
            store.write(Arc::new(tile(cell)), Arc::default(), 1);
        }
        store.settle();
        let cells = whole(sheet.raster(&one, 1, 72).unwrap());
        // then with one of each cell's four tiles in memory.
        for held in [false, true] {
            let cache = TileCache::new(u64::MAX, Some(store.clone()));
            for (column, row) in cells.iter().filter(|_| held) {
                drop(cache.put(tile((column * 2, row * 2))));
            }
            let before = store.reads();
            let (made, looked) = finer(
                &cache,
                &sheet,
                &one,
                (1, 72),
                &drawn,
                (1, false),
                (&cells, usize::MAX),
            )
            .unwrap();
            assert_eq!(
                (made.len(), looked),
                (3, 3),
                "the bytes stop the fourth, in memory too: {held}"
            );
            let read = (store.reads() - before) * 65 * u64::from(TILE_SIDE * TILE_SIDE);
            assert!(read <= FINER_BYTES, "{read} bytes read");
        }
        std::fs::remove_dir_all(&folder).ok();
    }

    /// a ratio not whole, the weights split between two pixels, against the formula; solid
    /// plates stay solid, at the deepest ratio too; a plate one tile lacks is blank there.
    #[test]
    fn a_ratio_not_whole_is_the_formula() {
        let one = document(1);
        let noise = |x: u32, y: u32| (x.wrapping_mul(97) ^ y.wrapping_mul(57) ^ (x * y)) as u8;
        let left = |x: u32, y: u32| if x < TILE_SIDE { noise(y, x) } else { 0 };
        let solid = |_: u32, _: u32| 255;
        for (from, to, page) in [
            (216, 144, [130.0, 90.3]),
            (815, 407, [40.0, 30.2]),
            (4608, 3258, [4.1, 3.03]),
        ] {
            let sheet = Sheet(page);
            let raster = |ppi| sheet.raster(&one, 1, ppi).unwrap();
            let (fine, coarse) = (raster(from), raster(to));
            let scale = Scale::new((from, fine), (to, coarse));
            let cache = TileCache::new(u64::MAX, None);
            let whole = tile_region(0, 0, (u32::MAX, u32::MAX));
            let all = |(width, height): (u32, u32)| {
                let region = Region {
                    width,
                    height,
                    ..whole
                };
                tile_cells(region, (width, height)).unwrap()
            };
            for (column, row) in all(fine) {
                let key = key(&one, (1, from), &Drawn::default(), (column, row, 1));
                let plates: [Painted; 3] = [("Noise", &noise), ("Solid", &solid), ("Left", &left)];
                let plates = &plates[..if column == 0 { 3 } else { 2 }];
                put(&cache, key, fine, plates);
            }
            let (cells, layers) = (all(coarse), Drawn::default());
            let of = (1, to);
            let (made, looked) = finer(
                &cache,
                &sheet,
                &one,
                of,
                &layers,
                (2, false),
                (&cells, cells.len()),
            )
            .unwrap();
            assert_eq!((made.len(), looked), (cells.len(), cells.len()));
            for (made, (column, row)) in made.iter().zip(cells) {
                let tile = made.reduce();
                assert_eq!(
                    tile.region,
                    tile_region(column, row, coarse),
                    "the whole cell"
                );
                assert_eq!((tile.key.ppi, tile.key.k), (to, 0));
                let expected: [Painted; 3] =
                    [("Noise", &noise), ("Solid", &solid), ("Left", &left)];
                for (name, value) in expected {
                    let region = tile.region;
                    let samples = tile.plate(name).map(|plate| &plate.samples);
                    for (at, y) in (region.y..region.y + region.height).enumerate() {
                        for (along, x) in (region.x..region.x + region.width).enumerate() {
                            let made =
                                samples.map_or(0, |of| of[at * region.width as usize + along]);
                            let wanted = formula(scale, (x, y), value);
                            let inside = y > 0 && y + 1 < coarse.1 && x + 1 < coarse.0;
                            assert!(
                                made.abs_diff(wanted) <= 1
                                    && (name != "Solid" || !inside || made == 255),
                                "{from}:{to} {name} at {x},{y}: {made}, not {wanted}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// A cache for the choice alone: tiles of no samples.
    struct Memory {
        cache: TileCache,
        sheet: Sheet,
        document: Document,
    }

    /// The page: 512 × 512 pixels at 128 ppi, four cells.
    const PPI: u32 = 128;

    impl Memory {
        fn new() -> Memory {
            Memory {
                cache: TileCache::new(u64::MAX, None),
                sheet: Sheet([288.0; 2]),
                document: document(1),
            }
        }

        fn holds(&self, ppi: u32, k: u8, cells: &[(u32, u32)]) {
            self.holds_at((1, ppi), &Drawn::default(), (k, 1), cells);
        }

        fn holds_at(
            &self,
            of: (usize, u32),
            layers: &Drawn,
            (k, plates): (u8, usize),
            cells: &[(u32, u32)],
        ) {
            let raster = self.sheet.raster(&self.document, 1, of.1).unwrap();
            for &(column, row) in cells {
                let key = key(&self.document, of, layers, (column, row, k));
                let plate = |index: usize| Plate::new(index.to_string(), None, Vec::new());
                drop(self.cache.put(Tile {
                    key,
                    region: tile_region(column, row, raster),
                    plates: (0..plates).map(plate).collect(),
                    lines: None,
                    ring: None,
                    free: false,
                }));
            }
        }

        fn finer(&self, ceiling: u8, cells: &[(u32, u32)]) -> (Vec<Finer>, usize) {
            let layers = Drawn::default();
            let (render, of) = (&self.sheet, (1, PPI));
            finer(
                &self.cache,
                render,
                &self.document,
                of,
                &layers,
                (ceiling, false),
                (cells, 32),
            )
            .unwrap()
        }

        /// The first cell's stand-in: each rectangle with its ppi and the ks of its tiles.
        fn first(&self, ceiling: u8) -> Vec<(Region, u32, Vec<u8>)> {
            let (made, looked) = self.finer(ceiling, &[(0, 0)]);
            assert_eq!(looked, 1);
            let patches = made
                .iter()
                .flat_map(|of| [Some(&of.wide), of.sharp.as_ref()]);
            let of = |patch: &Patch| {
                let ks = patch.tiles.iter().map(|tile| tile.key.k).collect();
                (patch.region, patch.scale.from, ks)
            };
            patches.flatten().map(of).collect()
        }
    }

    fn cells(columns: std::ops::Range<u32>, rows: std::ops::Range<u32>) -> Vec<(u32, u32)> {
        rows.flat_map(|row| columns.clone().map(move |column| (column, row)))
            .collect()
    }

    fn region(x: u32, y: u32, width: u32, height: u32) -> Region {
        Region {
            x,
            y,
            width,
            height,
        }
    }

    /// an L of finer cells gives its largest rectangle, against brute force over the
    /// pixels, at a ratio not whole and rows that stand apart.
    #[test]
    fn the_largest_rectangle_of_an_l() {
        let mut memory = Memory::new();
        memory.sheet = Sheet([288.0, 288.3]);
        let mut held = cells(0..3, 0..3);
        held.retain(|cell| !matches!(cell, (2, 0) | (2, 1)));
        memory.holds(230, 4, &held);
        let raster = |ppi| memory.sheet.raster(&memory.document, 1, ppi).unwrap();
        let scale = Scale::new((230, raster(230)), (PPI, raster(PPI)));
        // Of each pixel, whether every finer cell under it is held.
        let under = |at: u32, down: i64| {
            let low = i64::from(at) * 230 + down;
            let last = (low + 230 - 1).div_euclid(i64::from(PPI)).max(0);
            let first = low.div_euclid(i64::from(PPI)).max(0);
            (first / 256) as u32..=(last / 256) as u32
        };
        let covered = |x: u32, y: u32| {
            under(y, scale.down).all(|row| under(x, 0).all(|column| held.contains(&(column, row))))
        };
        let mut largest = 0;
        for top in 0..256 {
            let mut open = [true; 256];
            for bottom in top..256 {
                for (x, open) in open.iter_mut().enumerate().filter(|(_, open)| **open) {
                    *open = covered(x as u32, bottom);
                }
                let runs = open.chunk_by(|a, b| a == b).filter(|run| run[0]);
                let widest = runs.map(<[bool]>::len).max().unwrap_or(0) as u32;
                largest = largest.max(widest * (bottom + 1 - top));
            }
        }
        let made = memory.first(4);
        assert_eq!(made.len(), 1);
        let of = made[0].0;
        assert_eq!(of.width * of.height, largest, "{of:?}");
        let mut pixels =
            (of.y..of.y + of.height).flat_map(|y| (of.x..of.x + of.width).map(move |x| (x, y)));
        assert!(pixels.all(|(x, y)| covered(x, y)), "{of:?}");
    }

    /// which level, and what is never taken.
    #[test]
    fn sharpness_goes_before_area_and_nothing_is_lost() {
        let whole = region(0, 0, 256, 256);
        let half = region(0, 0, 128, 256);
        let ones = |n: usize| vec![1u8; n];

        let memory = Memory::new();
        memory.holds(256, 1, &cells(0..2, 0..2));
        memory.holds(512, 4, &cells(0..2, 0..4));
        let wide = (whole, 256, ones(4));
        assert_eq!(memory.first(4), [wide.clone(), (half, 512, vec![4; 8])]);

        let memory = Memory::new();
        memory.holds(256, 1, &cells(0..2, 0..2));
        memory.holds(512, 4, &[(1, 1)]);
        let patch = (region(64, 64, 64, 64), 512, vec![4]);
        assert_eq!(memory.first(4), [wide.clone(), patch], "a box's patch");

        let memory = Memory::new();
        memory.holds(256, 4, &cells(0..1, 0..2));
        memory.holds(256, 1, &cells(1..2, 0..2));
        let stopped = (whole, 256, vec![4, 1, 4, 1]);
        assert_eq!(memory.first(4), [stopped, (half, 256, vec![4; 2])]);

        let memory = Memory::new();
        memory.holds(192, 2, &cells(0..2, 0..2));
        memory.holds(512, 1, &cells(0..2, 0..4));
        assert_eq!(
            memory.first(2),
            [(whole, 192, vec![2; 4])],
            "the window's ceiling"
        );

        let memory = Memory::new();
        for k in [1, 2] {
            memory.holds(256, k, &cells(0..2, 0..2));
        }
        assert_eq!(
            memory.first(2),
            std::slice::from_ref(&wide),
            "the k nearest the own tile"
        );
        memory.holds(512, 1, &cells(0..4, 0..4));
        assert_eq!(
            memory.first(2),
            std::slice::from_ref(&wide),
            "the least ppi"
        );

        let memory = Memory::new();
        memory.holds(192, 1, &cells(0..2, 0..2));
        memory.holds(256, 1, &cells(0..2, 0..2));
        assert_eq!(memory.first(4), [wide], "nothing sharp: the most samples");

        let memory = Memory::new();
        let all = cells(0..9, 0..9);
        memory.holds(64, 4, &all);
        memory.holds(1040, 4, &all);
        memory.holds_at((2, 256), &Drawn::default(), (1, 1), &all);
        let absent = Drawn {
            layers: crate::LayerChoice::Absent,
            ..Drawn::default()
        };
        memory.holds_at((1, 256), &absent, (1, 1), &all);
        assert_eq!(
            memory.first(4),
            [],
            "coarser, too fine, another page, other layers"
        );
        memory.holds(1024, 1, &all);
        assert_eq!(memory.first(4).len(), 1, "eight times finer");
    }

    /// the bytes' bound stops the list, one cell over it is still taken, and the cells
    /// looked at are counted; the cache then evicts in the same order as without it.
    #[test]
    fn the_bytes_stop_the_list_and_no_recency_changes() {
        let memory = Memory::new();
        // 8 times finer, a cell reads 2048 × 2048 pixels, 4 MiB a plate; the first has no tile.
        let cell = |column: u32, row: u32| cells(column * 8..column * 8 + 8, row * 8..row * 8 + 8);
        let document = &Drawn::default();
        for (column, row) in [(1, 0), (0, 1), (1, 1)] {
            memory.holds_at((1, 1024), document, (1, 8), &cell(column, row));
        }
        let order = [(0, 0), (1, 0), (0, 1), (1, 1)];
        let (made, looked) = memory.finer(4, &order);
        assert_eq!((made.len(), looked), (2, 3), "two of 32 MiB");
        memory.holds_at((1, 1024), document, (1, 17), &cell(1, 0));
        let (made, looked) = memory.finer(4, &order);
        assert_eq!((made.len(), looked), (1, 2), "one of 68 MiB");

        let raster = (1024, 1024);
        let old = |column| key(&memory.document, (1, 256), document, (column, 0, 1));
        let even: [Painted; 1] = [("0", &|_, _| 1)];
        let cache = TileCache::new(2 << 16, None);
        // The stand-in of the first cell reads the older one alone.
        put(&cache, old(0), raster, &even);
        put(&cache, old(2), raster, &even);
        let of = (1, PPI);
        let first = (&order[..1], 32);
        let made = finer(
            &cache,
            &memory.sheet,
            &memory.document,
            of,
            document,
            (2, false),
            first,
        );
        assert_eq!(made.map(|(made, _)| made.len()), Ok(1));
        put(&cache, old(3), raster, &even);
        assert!(
            !cache.contains(&old(0)) && cache.contains(&old(2)),
            "the oldest went"
        );
    }
}
