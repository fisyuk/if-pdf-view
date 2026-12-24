//! A page's total coverage at the measurement resolution, kept to mark a view at any zoom:
//! each cell the greatest Σ v of its pixels, so a
//! place over the limit is never averaged away, however small the view.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use ifpdf_view_drawing::{Region, Tile};

/// A page's total coverage at the measurement resolution, in cells of `cell` × `cell` pixels, each
/// its greatest Σ v; the blocks, `side` pixels a side, row by row, every one there. Cells are
/// counted from their block's corner, so none lies in two blocks.
pub struct Sums {
    pub page: usize,
    pub ppi: u32,
    raster: (u32, u32),
    side: u32,
    cell: u32,
    blocks: Vec<Arc<[u16]>>,
}

/// The numbers and the count of the blocks, no cell: `Over` and `Marks` derive theirs, and a page
/// has millions.
impl fmt::Debug for Sums {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sums")
            .field("page", &self.page)
            .field("ppi", &self.ppi)
            .field("raster", &self.raster)
            .field("side", &self.side)
            .field("cell", &self.cell)
            .field("blocks", &self.blocks.len())
            .finish()
    }
}

/// The sums a marking reads; two are equal when they are the same allocation.
#[derive(Clone, Debug)]
pub struct PageSums(pub Arc<Sums>);

impl PartialEq for PageSums {
    fn eq(&self, other: &PageSums) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PageSums {}

/// The cells along `length` pixels in blocks of `side`: each block's own, its last one narrower.
fn cells_along(length: u32, side: u32, cell: u32) -> u64 {
    let (whole, rest) = (length / side, length % side);
    u64::from(whole) * u64::from(side.div_ceil(cell)) + u64::from(rest.div_ceil(cell))
}

/// The bytes of a page's cells.
pub fn sums_bytes(raster: (u32, u32), side: u32, cell: u32) -> u64 {
    let (side, cell) = (side.max(1), cell.max(1));
    2 * cells_along(raster.0, side, cell) * cells_along(raster.1, side, cell)
}

/// The least cell with which a page of `raster` pixels, in blocks of `side`, takes at most `most`
/// bytes: cells are counted from each block's corner, so their count depends on the side. A
/// block's one cell is the largest there is.
pub fn cell_for(raster: (u32, u32), side: u32, most: u64) -> u32 {
    let side = side.max(1);
    (1..side)
        .find(|cell| sums_bytes(raster, side, *cell) <= most)
        .unwrap_or(side)
}

/// One block's cells from its tiles: Σ v of every plate but those of `left_out`, saturating, the
/// greatest of each cell of `cell` × `cell` pixels counted from the corner of `region`.
pub fn block_sums(
    tiles: &[Tile],
    region: Region,
    cell: u32,
    left_out: &BTreeSet<String>,
) -> Arc<[u16]> {
    let step = cell.max(1) as usize;
    let columns = (region.width as usize).div_ceil(step);
    let rows = (region.height as usize).div_ceil(step);
    let mut cells = vec![0u16; columns * rows];
    let mut sums: Vec<u16> = Vec::new();
    for tile in tiles {
        // The part of the tile in the region, from each one's corner.
        let left = tile.region.x.max(region.x);
        let top = tile.region.y.max(region.y);
        let right = (tile.region.x + tile.region.width).min(region.x + region.width);
        let bottom = (tile.region.y + tile.region.height).min(region.y + region.height);
        if left >= right || top >= bottom {
            continue;
        }
        let width = (right - left) as usize;
        let counted = || (tile.plates.iter()).filter(|plate| !left_out.contains(&plate.name));
        for y in top..bottom {
            sums.clear();
            sums.resize(width, 0);
            let row = (y - tile.region.y) as usize * tile.region.width as usize;
            let start = row + (left - tile.region.x) as usize;
            for samples in counted().filter_map(|plate| plate.samples.get(start..start + width)) {
                for (sum, v) in sums.iter_mut().zip(samples) {
                    *sum = sum.saturating_add(u16::from(*v));
                }
            }
            let at = (y - region.y) as usize / step * columns;
            let Some(line) = cells.get_mut(at..at + columns) else {
                continue;
            };
            let from = (left - region.x) as usize;
            if step == 1 {
                for (most, sum) in line.iter_mut().skip(from).zip(&sums) {
                    *most = (*most).max(*sum);
                }
                continue;
            }
            for (x, sum) in (from..).zip(&sums) {
                if let Some(most) = line.get_mut(x / step) {
                    *most = (*most).max(*sum);
                }
            }
        }
    }
    cells.into()
}

impl Sums {
    /// A page's sums of all its blocks, row by row, each by [`block_sums`]; `None` where one is
    /// missing or of another size.
    pub fn new(
        (page, ppi): (usize, u32),
        raster: (u32, u32),
        side: u32,
        cell: u32,
        blocks: Vec<Arc<[u16]>>,
    ) -> Option<Sums> {
        if side == 0 || cell == 0 {
            return None;
        }
        let sums = Sums {
            page,
            ppi,
            raster,
            side,
            cell,
            blocks,
        };
        let length = |at: u32, whole: u32| (whole - at * side).min(side).div_ceil(cell) as usize;
        let mut sizes = (0..raster.1.div_ceil(side)).flat_map(|row| {
            (0..raster.0.div_ceil(side))
                .map(move |column| length(column, raster.0) * length(row, raster.1))
        });
        let fits = sums.blocks.iter().all(|b| sizes.next() == Some(b.len()));
        (fits && sizes.next().is_none()).then_some(sums)
    }

    /// The cells of the whole page, along one side of it, that the pixel `at` of a raster at `ppi`
    /// touches, first and last: the measurement pixels ⌊at · q / p⌋ to ⌈(at + 1) · q / p⌉ − 1,
    /// clamped to the `length` of the page.
    fn touched(&self, at: u32, ppi: u32, length: u32) -> (usize, usize) {
        let (at, p, q) = (
            u64::from(at),
            u64::from(ppi.max(1)),
            u64::from(self.ppi.max(1)),
        );
        let last = u64::from(length.saturating_sub(1));
        let first = (at * q / p).min(last);
        let end = (((at + 1) * q).div_ceil(p) - 1).clamp(first, last);
        let (side, cell) = (u64::from(self.side), u64::from(self.cell));
        let of = |pixel: u64| (pixel / side * side.div_ceil(cell) + pixel % side / cell) as usize;
        (of(first), of(end))
    }

    /// Raises `line`, the cells `columns` of the page, to those of its row of cells `row`.
    fn raise(&self, row: usize, (first, last): (usize, usize), line: &mut [u16]) {
        let per = self.side.div_ceil(self.cell) as usize;
        let across = self.raster.0.div_ceil(self.side) as usize;
        let whole = cells_along(self.raster.0, self.side, self.cell) as usize;
        let mut line = line;
        let mut at = first;
        while at <= last && !line.is_empty() {
            let block = at / per;
            // The page's last block is narrower: its rows are.
            let width = (whole - (block * per).min(whole)).min(per);
            let end = (block * per + width).min(last + 1);
            if end <= at {
                return;
            }
            let (part, rest) = line.split_at_mut((end - at).min(line.len()));
            line = rest;
            let start = row % per * width + at % per;
            let cells = (self.blocks.get(row / per * across + block))
                .and_then(|cells| cells.get(start..start + part.len()));
            for (most, sum) in part.iter_mut().zip(cells.unwrap_or_default()) {
                *most = (*most).max(*sum);
            }
            at = end;
        }
    }

    /// The pixels of `region`, of the page's raster at `ppi`, that touch a cell over `most`, a byte
    /// a pixel: 255 there, 0 elsewhere.
    pub(crate) fn mask(&self, region: Region, ppi: u32, most: u16) -> Vec<u8> {
        let (width, height) = (region.width as usize, region.height as usize);
        let mut mask = Vec::with_capacity(width * height);
        if width == 0 {
            return mask;
        }
        let columns: Vec<(usize, usize)> = (region.x..region.x + region.width)
            .map(|x| self.touched(x, ppi, self.raster.0))
            .collect();
        let (first, last) = (
            columns.first().map_or(0, |of| of.0),
            columns.last().map_or(0, |of| of.1),
        );
        let mut line = vec![0u16; last - first + 1];
        let mut before = None;
        for y in region.y..region.y + region.height {
            let rows = self.touched(y, ppi, self.raster.1);
            // Finer than the measurement, a row of the view reads what the one over it read.
            if before == Some(rows) {
                mask.extend_from_within(mask.len() - width..);
                continue;
            }
            before = Some(rows);
            line.fill(0);
            for row in rows.0..=rows.1 {
                self.raise(row, (first, last), &mut line);
            }
            mask.extend(columns.iter().map(|(from, to)| {
                let cells = line.get(from - first..=to - first).unwrap_or_default();
                match cells.iter().any(|sum| *sum > most) {
                    true => 255,
                    false => 0,
                }
            }));
        }
        mask
    }
}
