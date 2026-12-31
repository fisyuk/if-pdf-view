//! The plates of a page, packed. Flat packaging artwork is mostly cells of one value.

use std::sync::Arc;

use crate::sheet::{Fault, TILE, Tile, check_raster, tile_size, tiles_of};

const SIDE: usize = TILE as usize;
/// The side of a cell, in pixels.
const CELL: usize = 16;
/// Cells across a tile.
const ACROSS: usize = SIDE / CELL;
const CELLS: usize = ACROSS * ACROSS;
const SAMPLES: usize = CELL * CELL;

/// The plates of one page as they come, in tiles.
#[derive(Debug, Clone)]
pub struct Kept {
    raster: (u32, u32),
    plates: usize,
    bound: u64,
    held: u64,
    tiles: Vec<Option<Arc<Kit>>>,
    /// Which tiles were ever put, by index. It outlives a release, as `greatest` does.
    seen: Vec<bool>,
    unseen: usize,
    greatest: Vec<u8>,
}

/// Tiles packed for a [`Kept`]: made in a job, put on the joining thread.
#[derive(Debug)]
pub struct Packed {
    raster: (u32, u32),
    tiles: Vec<(usize, Arc<Kit>)>,
    greatest: Vec<u8>,
}

/// One tile of all plates.
#[derive(Debug)]
pub(crate) struct Kit {
    plates: Vec<Plate>,
}

/// One tile of one plate.
#[derive(Debug)]
enum Plate {
    Flat(u8),
    Cells(Box<Cells>),
}

#[derive(Debug)]
struct Cells {
    values: [u8; CELLS],
    /// A bit for each cell of mixed values.
    mixed: [u64; CELLS / 64],
    /// The samples of the mixed cells, in their order. A cell cut by the page's edge repeats its last ones.
    samples: Vec<u8>,
}

impl Kit {
    fn bytes(&self) -> u64 {
        let cells = |plate: &Plate| match plate {
            Plate::Flat(_) => 0,
            Plate::Cells(cells) => size_of::<Cells>() + cells.samples.len(),
        };
        let heap: usize = self.plates.iter().map(cells).sum();
        (kit_bytes(self.plates.len()) + heap) as u64
    }
}

/// A tile of flat plates, with the counts of its `Arc`.
fn kit_bytes(plates: usize) -> usize {
    size_of::<Kit>() + 2 * size_of::<usize>() + plates * size_of::<Plate>()
}

/// What a page takes before a tile is put.
fn frame_bytes(raster: (u32, u32), plates: usize) -> Option<u64> {
    let (columns, rows) = tiles_of(raster);
    let one = size_of::<Option<Arc<Kit>>>() + size_of::<bool>();
    let all = columns.checked_mul(rows)?.checked_mul(one)?;
    u64::try_from(all.checked_add(plates)?).ok()
}

impl Plate {
    /// The samples of a tile of `w` pixels across, and the greatest of them.
    fn pack(samples: &[u8], w: usize) -> (Self, u8) {
        let first = samples.first().copied().unwrap_or(0);
        if samples.iter().all(|&v| v == first) {
            return (Self::Flat(first), first);
        }
        let greatest = samples.iter().copied().max().unwrap_or(0);
        let mut values = [0; CELLS];
        let mut mixed = [0; CELLS / 64];
        let mut kept = Vec::new();
        let mut cell = [0; SAMPLES];
        for (band, (rows, line)) in samples
            .chunks(w * CELL)
            .zip(values.as_chunks_mut::<ACROSS>().0)
            .enumerate()
        {
            for (x, value) in line.iter_mut().enumerate().take(w.div_ceil(CELL)) {
                let mut last = [0; CELL];
                let mut rows = rows.chunks_exact(w);
                for to in cell.as_chunks_mut::<CELL>().0 {
                    if let Some(from) = rows.next().and_then(|r| r.get(x * CELL..)) {
                        let end = from.get(..CELL.min(from.len())).and_then(|s| s.last());
                        last = [end.copied().unwrap_or(0); CELL];
                        for (l, &v) in last.iter_mut().zip(from) {
                            *l = v;
                        }
                    }
                    to.copy_from_slice(&last);
                }
                let one = cell.first().copied().unwrap_or(0);
                *value = one;
                if cell.iter().any(|&v| v != one) {
                    let n = band * ACROSS + x;
                    if let Some(word) = mixed.get_mut(n / 64) {
                        *word |= 1 << (n % 64);
                    }
                    kept.extend_from_slice(&cell);
                }
            }
        }
        kept.shrink_to_fit();
        let cells = Cells {
            values,
            mixed,
            samples: kept,
        };
        (Self::Cells(Box::new(cells)), greatest)
    }
}

impl Cells {
    /// The cell `n`: its samples where they are mixed, else its value.
    fn at(&self, n: usize) -> Result<&[u8], u8> {
        let word = self.mixed.get(n / 64).copied().unwrap_or(0);
        let bit = 1u64 << (n % 64);
        if word & bit != 0 {
            let before: u32 = self.mixed.iter().take(n / 64).map(|w| w.count_ones()).sum();
            let place = (before + (word & (bit - 1)).count_ones()) as usize * SAMPLES;
            if let Some(samples) = self.samples.get(place..place + SAMPLES) {
                return Ok(samples);
            }
        }
        Err(self.values.get(n).copied().unwrap_or(0))
    }
}

impl Kept {
    /// Nothing kept yet, `bytes` at most.
    pub fn new(raster: (u32, u32), plates: usize, bytes: u64) -> Result<Self, Fault> {
        check_raster(raster)?;
        let held = frame_bytes(raster, plates).ok_or(Fault::TooLarge)?;
        if held > bytes {
            return Err(Fault::TooLarge);
        }
        let (columns, rows) = tiles_of(raster);
        let count = columns * rows;
        Ok(Self {
            raster,
            plates,
            bound: bytes,
            held,
            tiles: vec![None; count],
            seen: vec![false; count],
            unseen: count,
            greatest: vec![0; plates],
        })
    }

    /// The bytes a page takes in the worst case, no cell of one value; none where they cannot be counted.
    pub fn most(raster: (u32, u32), plates: usize) -> Option<u64> {
        check_raster(raster).ok()?;
        let (columns, rows) = tiles_of(raster);
        let plate = size_of::<Cells>() + CELLS * SAMPLES;
        let tile = plates.checked_mul(plate)?.checked_add(kit_bytes(plates))?;
        let all = tile.checked_mul(columns.checked_mul(rows)?)?;
        frame_bytes(raster, plates)?.checked_add(u64::try_from(all).ok()?)
    }

    /// Packs tiles, for the job that draws them.
    pub fn pack(&self, tiles: &[Tile]) -> Result<Packed, Fault> {
        let mut greatest = vec![0; self.plates];
        let mut packed = Vec::with_capacity(tiles.len());
        for tile in tiles {
            let (w, h) = tile_size(self.raster, tile.at).ok_or(Fault::Tile)?;
            if tile.plates.len() != self.plates {
                return Err(Fault::Count);
            }
            let mut plates = Vec::with_capacity(self.plates);
            for (samples, most) in tile.plates.iter().zip(&mut greatest) {
                if samples.len() != (w * h) as usize {
                    return Err(Fault::Tile);
                }
                let (plate, top) = Plate::pack(samples, w as usize);
                *most = top.max(*most);
                plates.push(plate);
            }
            let index = tile.at.1 as usize * tiles_of(self.raster).0 + tile.at.0 as usize;
            packed.push((index, Arc::new(Kit { plates })));
        }
        Ok(Packed {
            raster: self.raster,
            tiles: packed,
            greatest,
        })
    }

    /// Keeps packed tiles; one put twice is replaced, for View draws a block again after a stop.
    ///
    /// Over the bound nothing is put, and the caller goes to the next lower resolution.
    pub fn put(&mut self, packed: Packed) -> Result<(), Fault> {
        if packed.raster != self.raster || packed.greatest.len() != self.plates {
            return Err(Fault::Stale);
        }
        let more: u64 = packed.tiles.iter().map(|(_, kit)| kit.bytes()).sum();
        let old = |(n, _): &(usize, Arc<Kit>)| {
            self.tiles
                .get(*n)
                .and_then(|t| t.as_ref())
                .map(|k| k.bytes())
        };
        // A tile named twice in one call would count its old one twice: the bound is then kept a little early.
        let less: u64 = packed.tiles.iter().filter_map(old).sum();
        if (self.held + more).saturating_sub(less) > self.bound {
            return Err(Fault::TooLarge);
        }
        for (n, kit) in packed.tiles {
            if let (Some(place), Some(seen)) = (self.tiles.get_mut(n), self.seen.get_mut(n)) {
                self.held += kit.bytes();
                if let Some(old) = place.replace(kit) {
                    self.held -= old.bytes();
                }
                if !std::mem::replace(seen, true) {
                    self.unseen -= 1;
                }
            }
        }
        for (most, top) in self.greatest.iter_mut().zip(packed.greatest) {
            *most = top.max(*most);
        }
        Ok(())
    }

    /// The bytes held now.
    pub fn held(&self) -> u64 {
        self.held
    }

    /// The greatest sample of a plate in all tiles ever put; none for a plate that is not there.
    pub fn greatest(&self, plate: usize) -> Option<u8> {
        self.greatest.get(plate).copied()
    }

    /// Whether every tile of the page was put at some time.
    pub fn whole(&self) -> bool {
        self.unseen == 0
    }

    /// The samples of a rectangle of the page (left, top, right, bottom), rows from the top; none while a tile of it
    /// is missing, and none off the page.
    pub fn read(&self, plate: usize, rect: [u32; 4]) -> Option<Vec<u8>> {
        let [x0, y0, x1, y1] = rect;
        if plate >= self.plates || x0 >= x1 || y0 >= y1 || x1 > self.raster.0 || y1 > self.raster.1
        {
            return None;
        }
        let mut out = vec![0; (x1 - x0) as usize * (y1 - y0) as usize];
        self.cut(rect)?
            .read(plate, rect, &mut out, (x1 - x0) as usize, 0);
        Some(out)
    }

    pub(crate) fn raster(&self) -> (u32, u32) {
        self.raster
    }

    pub(crate) fn plates(&self) -> usize {
        self.plates
    }

    /// The tiles under a rectangle of the page, for a job to hold; none while one is missing.
    pub(crate) fn cut(&self, rect: [u32; 4]) -> Option<Cut> {
        let ([left, top], [right, bottom]) = tiles_under(rect);
        let columns = tiles_of(self.raster).0;
        let mut tiles = Vec::with_capacity((right - left) * (bottom - top));
        for row in top..bottom {
            for tile in self
                .tiles
                .get(row * columns + left..row * columns + right)?
            {
                tiles.push(Arc::clone(tile.as_ref()?));
            }
        }
        Some(Cut {
            left,
            top,
            columns: right - left,
            tiles,
        })
    }

    /// Lets go of each tile of which `needed`, by its index, is false.
    pub(crate) fn release(&mut self, needed: &[bool]) {
        for (tile, _) in self
            .tiles
            .iter_mut()
            .zip(needed)
            .filter(|(_, needed)| !**needed)
        {
            if let Some(kit) = tile.take() {
                self.held -= kit.bytes();
            }
        }
    }
}

/// The first and the one past the last column and row of tiles under a rectangle that is not empty.
pub(crate) fn tiles_under([x0, y0, x1, y1]: [u32; 4]) -> ([usize; 2], [usize; 2]) {
    (
        [(x0 / TILE) as usize, (y0 / TILE) as usize],
        [x1.div_ceil(TILE) as usize, y1.div_ceil(TILE) as usize],
    )
}

/// Tiles held for one job.
#[derive(Debug)]
pub(crate) struct Cut {
    left: usize,
    top: usize,
    columns: usize,
    tiles: Vec<Arc<Kit>>,
}

impl Cut {
    /// Writes a rectangle of the page into rows of `width` bytes, the first at `start`. What does not fit is left.
    pub(crate) fn read(
        &self,
        plate: usize,
        rect: [u32; 4],
        out: &mut [u8],
        width: usize,
        start: usize,
    ) {
        let [x0, y0, x1, y1] = rect.map(|v| v as usize);
        for (n, kit) in self.tiles.iter().enumerate() {
            let (tx, ty) = (
                (self.left + n % self.columns) * SIDE,
                (self.top + n / self.columns) * SIDE,
            );
            // The part of the rectangle in this tile, by the tile's corner.
            let (l, t) = (x0.max(tx) - tx, y0.max(ty) - ty);
            let (r, b) = (
                x1.min(tx + SIDE).saturating_sub(tx),
                y1.min(ty + SIDE).saturating_sub(ty),
            );
            if l >= r || t >= b {
                continue;
            }
            // Where the tile's pixel (x, y) goes.
            let at = |x: usize, y: usize| start + (ty + y - y0) * width + (tx + x - x0);
            let cells = match kit.plates.get(plate) {
                Some(Plate::Cells(cells)) => cells,
                Some(Plate::Flat(value)) => {
                    for y in t..b {
                        if let Some(to) = out.get_mut(at(l, y)..at(r, y)) {
                            to.fill(*value);
                        }
                    }
                    continue;
                }
                None => continue,
            };
            for cy in t / CELL..b.div_ceil(CELL) {
                let rows = t.max(cy * CELL)..b.min((cy + 1) * CELL);
                for cx in l / CELL..r.div_ceil(CELL) {
                    let (from, till) = (l.max(cx * CELL), r.min((cx + 1) * CELL));
                    let cell = cells.at(cy * ACROSS + cx);
                    for y in rows.clone() {
                        let Some(to) = out.get_mut(at(from, y)..at(till, y)) else {
                            continue;
                        };
                        match cell {
                            Err(value) => to.fill(value),
                            Ok(samples) => {
                                let row = (y - cy * CELL) * CELL;
                                let line = row + from - cx * CELL..row + till - cx * CELL;
                                if let Some(from) = samples.get(line) {
                                    to.copy_from_slice(from);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
