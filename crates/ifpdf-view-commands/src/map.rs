//! The map for the lens: while the view rests, the pieces the
//! deeper zoom will need are drawn ahead, outward from the pointer, so that the lens is sharp
//! where it comes without a call of its own. Here the plan and a view's state; the job is the
//! session's.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ifpdf_view_drawing::{Region, TILE_SIDE, Tile};

use crate::view::MoveKey;




pub(crate) const MAP_SIDE: u32 = 8;

/// The growth of a document's kept store by map calls, summed since it opened, within which the
/// map keeps it, beside the ring's own: no call starts once the sum and the largest
/// growth of one map call so far would pass it.
pub(crate) const MAP_KEPT_BYTES: u64 = 100 << 20;





pub(crate) const MAP_PIN_BYTES: u64 = 1 << 30;

/// A rectangle of cells: columns `c0..c1`, rows `r0..r1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cells {
    c0: u32,
    c1: u32,
    r0: u32,
    r1: u32,
}

impl Cells {
    /// The cells meeting `region`, within the raster's.
    fn of(region: Region, raster: (u32, u32)) -> Cells {
        let (columns, rows) = (
            raster.0.div_ceil(TILE_SIDE).max(1),
            raster.1.div_ceil(TILE_SIDE).max(1),
        );
        Cells {
            c0: region.x / TILE_SIDE,
            c1: (region.x + region.width).div_ceil(TILE_SIDE).min(columns),
            r0: region.y / TILE_SIDE,
            r1: (region.y + region.height).div_ceil(TILE_SIDE).min(rows),
        }
    }

    /// The box of `cells`, none of an empty list.
    fn around(cells: &[(u32, u32)]) -> Option<Cells> {
        let (c0, r0) = cells
            .iter()
            .copied()
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1)))?;
        let (c1, r1) = cells
            .iter()
            .copied()
            .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))?;
        Some(Cells {
            c0,
            c1: c1 + 1,
            r0,
            r1: r1 + 1,
        })
    }

    fn empty(&self) -> bool {
        self.c0 >= self.c1 || self.r0 >= self.r1
    }

    /// Its box in raster pixels, cut to the raster.
    fn region(&self, raster: (u32, u32)) -> Region {
        let x = self.c0 * TILE_SIDE;
        let y = self.r0 * TILE_SIDE;
        Region {
            x,
            y,
            width: (self.c1 * TILE_SIDE).min(raster.0).saturating_sub(x),
            height: (self.r1 * TILE_SIDE).min(raster.1).saturating_sub(y),
        }
    }

    /// Its cells, row by row.
    fn cells(&self) -> impl Iterator<Item = (u32, u32)> {
        let (c0, c1) = (self.c0, self.c1);
        (self.r0..self.r1).flat_map(move |row| (c0..c1).map(move |column| (column, row)))
    }
}

/// The middle of a region, raster pixels.
fn middle(region: Region) -> (f64, f64) {
    (
        f64::from(region.x) + f64::from(region.width) / 2.0,
        f64::from(region.y) + f64::from(region.height) / 2.0,
    )
}

/// The map's pieces: the cells of `parts` (the field's parts of the visible region,
/// `Field::parts`), each part apart, in B × B squares on a grid of B from the raster's corner,
/// cut by the parts' sides, nearest `toward` first; `None` (the pointer outside the area): the
/// region's middle. Pure: what is drawn is the job's to skip. A cell two parts meet is in the
/// first one's piece alone.
pub(crate) fn map_plan(
    parts: &[Region],
    raster: (u32, u32),
    side: u32,
    toward: Option<(f64, f64)>,
) -> Vec<Vec<(u32, u32)>> {
    let side = side.max(1);
    let mut had: HashSet<(u32, u32)> = HashSet::new();
    let mut pieces: Vec<Vec<(u32, u32)>> = Vec::new();
    for part in parts {
        let cells = Cells::of(*part, raster);
        if part.width == 0 || part.height == 0 || cells.empty() {
            continue;
        }
        for row in cells.r0 / side..=(cells.r1 - 1) / side {
            for column in cells.c0 / side..=(cells.c1 - 1) / side {
                let square = Cells {
                    c0: cells.c0.max(column * side),
                    c1: cells.c1.min((column + 1) * side),
                    r0: cells.r0.max(row * side),
                    r1: cells.r1.min((row + 1) * side),
                };
                let piece: Vec<(u32, u32)> =
                    square.cells().filter(|cell| had.insert(*cell)).collect();
                if !piece.is_empty() {
                    pieces.push(piece);
                }
            }
        }
    }
    let region = parts
        .iter()
        .filter(|part| part.width > 0 && part.height > 0)
        .copied()
        .reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Region {
                x,
                y,
                width: (a.x + a.width).max(b.x + b.width) - x,
                height: (a.y + a.height).max(b.y + b.height) - y,
            }
        });
    if let Some(region) = region {
        nearest_first(&mut pieces, toward, region, raster);
    }
    pieces
}

/// The pieces left, sorted anew by the distance of their middle from `toward`, as `map_plan`:
/// the piece that holds `toward` first, the lens's own place; `None`: from `region`'s middle.
pub(crate) fn nearest_first(
    pieces: &mut [Vec<(u32, u32)>],
    toward: Option<(f64, f64)>,
    region: Region,
    raster: (u32, u32),
) {
    let to = toward.unwrap_or_else(|| middle(region));
    let key = |piece: &Vec<(u32, u32)>| {
        let Some(cells) = Cells::around(piece) else {
            return (true, f64::INFINITY, u32::MAX, u32::MAX);
        };
        let shape = cells.region(raster);
        let holds = (f64::from(shape.x)..f64::from(shape.x + shape.width)).contains(&to.0)
            && (f64::from(shape.y)..f64::from(shape.y + shape.height)).contains(&to.1);
        let (x, y) = middle(shape);
        let distance = (x - to.0).powi(2) + (y - to.1).powi(2);
        (!holds, distance, cells.r0, cells.c0)
    };
    let mut keyed: Vec<_> = pieces
        .iter_mut()
        .map(|piece| (key(piece), std::mem::take(piece)))
        .collect();
    keyed.sort_by(|(a, _), (b, _)| {
        a.0.cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
            .then(a.3.cmp(&b.3))
    });
    for (slot, (_, piece)) in pieces.iter_mut().zip(keyed) {
        *slot = piece;
    }
}

/// A piece's cells sorted by the distance of their middle from `toward`, nearest first; `None`:
/// from `region`'s middle. The first ones the call returns are the ones pinned.
pub(crate) fn nearest_cells(cells: &mut [(u32, u32)], toward: Option<(f64, f64)>, region: Region) {
    let to = toward.unwrap_or_else(|| middle(region));
    let side = f64::from(TILE_SIDE);
    let distance = |&(column, row): &(u32, u32)| {
        let (x, y) = (
            (f64::from(column) + 0.5) * side,
            (f64::from(row) + 0.5) * side,
        );
        (x - to.0).powi(2) + (y - to.1).powi(2)
    };
    cells.sort_by(|a, b| {
        distance(a)
            .total_cmp(&distance(b))
            .then(a.1.cmp(&b.1))
            .then(a.0.cmp(&b.0))
    });
}

/// A view's map: its key (page, ppi, layers, ceiling, visible region), its pieces left, its job,
/// its generation, its pins by cell.
#[derive(Clone, Debug, Default)]
pub(crate) struct MapState {
    /// Raised by every stop: a job of an older one is dropped.
    pub generation: u64,
    /// The view's (page, ppi, layers, ceiling, visible region), the map's ppi it was planned at, and
    /// whether the disk took its tiles then: one that comes later gets a plan of its own.
    /// `None` until planned, and after a stop (the next rest plans again).
    pub key: Option<(MoveKey, u32, bool)>,
    /// The pieces not yet asked, in order.
    pub pieces: Vec<Vec<(u32, u32)>>,
    /// A map job runs.
    pub in_flight: bool,
    /// The map's tiles held in memory, by cell: pins inside the cache's bound, of the
    /// planned page and ppi.
    pub pins: HashMap<(u32, u32), Arc<Tile>>,
}

impl MapState {
    /// Stops the map: its plan dropped, its job's result to be thrown away; its pins stay.
    pub(crate) fn stop(&mut self) {
        self.generation += 1;
        self.key = None;
        self.pieces.clear();
        self.in_flight = false;
    }

    /// Releases every pin: the bytes they held.
    pub(crate) fn release(&mut self) -> u64 {
        let bytes = self.pins.values().map(|tile| tile.bytes()).sum();
        self.pins.clear();
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Raster pixels of a cell's corner.
    fn px(cells: u32) -> u32 {
        cells * TILE_SIDE
    }

    fn region(c0: u32, r0: u32, columns: u32, rows: u32) -> Region {
        Region {
            x: px(c0),
            y: px(r0),
            width: px(columns),
            height: px(rows),
        }
    }

    /// The square of the grid of `side` a piece lies in; panics where it spans two.
    fn square(piece: &[(u32, u32)], side: u32) -> (u32, u32) {
        let (column, row) = (piece[0].0 / side, piece[0].1 / side);
        assert!(
            piece
                .iter()
                .all(|&(c, r)| (c / side, r / side) == (column, row)),
            "{piece:?} spans two squares of {side}"
        );
        (column, row)
    }

    /// The distance of a piece's middle from a point, cells.
    fn distance(piece: &[(u32, u32)], to: (f64, f64)) -> f64 {
        let cells = Cells::around(piece).unwrap();
        let (x, y) = middle(cells.region((px(30), px(20))));
        ((x - to.0).powi(2) + (y - to.1).powi(2)).sqrt() / f64::from(TILE_SIDE)
    }

    /// the map's pieces cover the visible region once, on a grid fixed to
    /// the raster, nearest the pointer first; a part of a repeat's field is cut apart.
    #[test]
    fn the_map_goes_outward() {
        const B: u32 = 4;
        let raster = (px(30), px(20));
        let visible = region(2, 3, 9, 6);
        // The pointer at the visible region's left third, inside a cell.
        let left = (
            f64::from(px(2) + px(3)) + 10.0,
            f64::from(px(3) + px(3)) + 10.0,
        );
        let plan = map_plan(&[visible], raster, B, Some(left));

        // Every cell of the region in exactly one piece, and no other.
        let mut seen: Vec<(u32, u32)> = plan.iter().flatten().copied().collect();
        seen.sort_unstable();
        let mut all: Vec<(u32, u32)> = (3..9)
            .flat_map(|row| (2..11).map(move |column| (column, row)))
            .collect();
        all.sort_unstable();
        assert_eq!(seen, all, "each cell once");
        // Each piece within one square of the grid of 4 from the raster's corner; those cut by
        // the region's sides smaller: columns 2..4, 4..8 and 8..11, rows 3..4, 4..8 and 8..9.
        for piece in &plan {
            let (column, row) = square(piece, B);
            let whole = Cells {
                c0: column * B,
                c1: (column + 1) * B,
                r0: row * B,
                r1: (row + 1) * B,
            };
            let cut = Cells {
                c0: whole.c0.max(2),
                c1: whole.c1.min(11),
                r0: whole.r0.max(3),
                r1: whole.r1.min(9),
            };
            assert_eq!(
                Cells::around(piece),
                Some(cut),
                "the square cut by the region"
            );
            assert_eq!(piece.len() as u32, (cut.c1 - cut.c0) * (cut.r1 - cut.r0));
        }
        assert_eq!(plan.len(), 3 * 3, "three columns of squares, three rows");
        // The order by distance from the pointer, the nearest piece holding the pointer's cell.
        let cell = (
            (left.0 / f64::from(TILE_SIDE)) as u32,
            (left.1 / f64::from(TILE_SIDE)) as u32,
        );
        assert!(plan[0].contains(&cell), "the pointer's piece first");
        let distances: Vec<f64> = plan[1..].iter().map(|p| distance(p, left)).collect();
        assert!(
            distances.windows(2).all(|pair| pair[0] <= pair[1]),
            "nearest first: {distances:?}"
        );

        // The pointer moved to the right: the same pieces, the order turned.
        let right = (f64::from(px(11)) - 10.0, left.1);
        let turned = map_plan(&[visible], raster, B, Some(right));
        let sorted = |plan: &[Vec<(u32, u32)>]| {
            let mut pieces = plan.to_vec();
            pieces.sort();
            pieces
        };
        assert_eq!(sorted(&turned), sorted(&plan), "the same pieces");
        assert_ne!(turned[0], plan[0], "another first");
        let distances: Vec<f64> = turned[1..].iter().map(|p| distance(p, right)).collect();
        assert!(distances.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(
            distance(&turned[0], left) > distance(&plan[0], left),
            "the order turned"
        );

        // The region moved by 5 cells: every piece of the new plan and of the old within one
        // square of the same grid, so that the new plan meets the old one's pieces whole.
        let moved = map_plan(&[region(7, 3, 9, 6)], raster, B, Some(left));
        for piece in plan.iter().chain(&moved) {
            square(piece, B);
        }

        // A repeat's field of two parts meeting inside one square: no piece crosses the side.
        let parts = [region(2, 3, 4, 2), region(6, 3, 3, 2)];
        let split = map_plan(&parts, raster, B, Some(left));
        for piece in &split {
            let box_ = Cells::around(piece).unwrap();
            assert!(
                box_.c1 <= 6 || box_.c0 >= 6,
                "{piece:?} crosses the parts' side at column 6"
            );
        }
        let count: usize = split.iter().map(Vec::len).sum();
        assert_eq!(count, 7 * 2, "every cell of both parts once");

        // `toward` `None`: the order from the region's middle.
        let none = map_plan(&[visible], raster, B, None);
        let center = middle(visible);
        assert!(none[0].contains(&(
            (center.0 / f64::from(TILE_SIDE)) as u32,
            (center.1 / f64::from(TILE_SIDE)) as u32
        )));
        let distances: Vec<f64> = none[1..].iter().map(|p| distance(p, center)).collect();
        assert!(distances.windows(2).all(|pair| pair[0] <= pair[1]));
    }
}
