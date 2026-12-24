//! The ring around the view: which cells it draws and in
//! which pieces, as pure functions; the order of the ring and the sharp pass at rest; the
//! ring's state in a view. The session runs its calls at rest.

use std::time::Duration;

use ifpdf_view_drawing::{Region, TILE_SIDE, blocks, cells_area};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::split::{CallMark, choose};
use crate::view::{MoveKey, asked};

/// The growth of a document's kept store by ring calls, summed since it opened, past which the
/// ring stops for that document.
pub(crate) const AROUND_KEPT_BYTES: u64 = 100 << 20;

/// The share of the disk bound the ring's bytes of a document may fill, as its divisor: ¼.
///
pub(crate) const AROUND_DISK_SHARE: u64 = 4;

/// The sharp pass's estimate at or under which Auto takes it before the ring.
pub(crate) const SHARP_FIRST: f64 = 0.5;

/// The pixels of the split rule's estimate unit, 512 × 512.
const UNIT: f64 = 512.0 * 512.0;

/// The ring's size: none, one band ahead of the last pan, ½ or 1 screen.
///
///
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Around {
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "ahead")]
    Ahead,
    #[default]
    #[serde(rename = "half")]
    Half,
    #[serde(rename = "one")]
    One,
}

impl Around {
    /// The choices in the Debug drawer's order.
    pub const ALL: [Around; 4] = [Around::Off, Around::Ahead, Around::Half, Around::One];

    /// The stored and the settings' name.
    pub fn name(self) -> &'static str {
        match self {
            Around::Off => "off",
            Around::Ahead => "ahead",
            Around::Half => "half",
            Around::One => "one",
        }
    }

    /// The choice of a stored name; any other is the default.
    pub fn of(name: &str) -> Around {
        Around::ALL
            .into_iter()
            .find(|around| around.name() == name)
            .unwrap_or_default()
    }
}

/// The order of the work at rest: by the sharp pass's estimate,
/// the ring first, or the sharp pass first; the default Sharp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum RestOrder {
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "ring")]
    Ring,
    #[default]
    #[serde(rename = "sharp")]
    Sharp,
}

impl RestOrder {
    /// The choices in the Debug drawer's order.
    pub const ALL: [RestOrder; 3] = [RestOrder::Auto, RestOrder::Ring, RestOrder::Sharp];

    /// The stored and the settings' name.
    pub fn name(self) -> &'static str {
        match self {
            RestOrder::Auto => "auto",
            RestOrder::Ring => "ring",
            RestOrder::Sharp => "sharp",
        }
    }

    /// The choice of a stored name; any other is the default.
    pub fn of(name: &str) -> RestOrder {
        RestOrder::ALL
            .into_iter()
            .find(|order| order.name() == name)
            .unwrap_or_default()
    }
}

/// What the sharp pass's estimate reads: the split rule's (f̂, ĉ) at the pass key (page,
/// ceiling, octave) and at the quick pass's (page, 1, octave), the quick pass's own call times
/// summed, the window's ceiling, and the held need's cells, visible region and raster.
pub(crate) struct SharpCost<'a> {
    pub full: Option<(f64, f64)>,
    pub quick: Option<(f64, f64)>,
    pub calls: Duration,
    pub ceiling: u8,
    pub cells: &'a [(u32, u32)],
    pub visible: Region,
    pub raster: (u32, u32),
}





pub(crate) fn sharp_seconds(cost: &SharpCost) -> Option<f64> {
    let scale = f64::from(cost.ceiling).powi(2);
    let (fixed, cell) = match (cost.full, cost.quick) {
        (Some(full), _) => full,
        (None, Some((fixed, cell))) => (fixed, cell * scale),
        (None, None) if !cost.calls.is_zero() => return Some(cost.calls.as_secs_f64() * scale),
        (None, None) => return None,
    };
    let area = cells_area(cost.cells, cost.raster) as f64 / UNIT;
    let fixed = fixed.max(0.0);
    let calls = match choose(fixed, cell, cost.visible, cost.raster) {
        CallMark::Whole => 1,
        CallMark::Blocks(side) => blocks(cost.cells, cost.visible, side).len().max(1),
    };
    Some(calls as f64 * fixed + cell.max(0.0) * area)
}

/// Whether the sharp pass goes before the ring at rest: Auto when its estimate is at most
/// [`SHARP_FIRST`], the ring first with no estimate; Ring and Sharp fix the order.
pub(crate) fn sharp_first(order: RestOrder, seconds: Option<f64>) -> bool {
    match order {
        RestOrder::Ring => false,
        RestOrder::Sharp => true,
        RestOrder::Auto => seconds.is_some_and(|seconds| seconds <= SHARP_FIRST),
    }
}

/// A view's ring: the rest it was planned at, its pieces left, its job in flight, and what
/// the last rest's ring did.
#[derive(Clone, Debug, Default)]
pub(crate) struct AroundState {
    /// Raised by every stop: a job of an older one is dropped.
    pub generation: u64,
    /// The view's (page, ppi, layers, ceiling, visible region) at the rest it was planned at;
    /// `None` until planned, and after a stop (the next rest plans again).
    pub key: Option<MoveKey>,
    /// The pieces not yet asked, in order.
    pub pieces: Vec<Vec<(u32, u32)>>,
    /// A ring job runs.
    pub in_flight: bool,
    /// The page, ppi and visible region at the last rest planned: the next pan's start.
    pub rested: Option<(usize, u32, Region)>,
    /// The last rest's ring: its calls and their engine time; `None` before any ring.
    pub last: Option<(usize, Duration)>,
    /// The pans since the last rest: their page and ppi, the visible cells their needs
    /// lacked at their start (not held, not in memory) and of those the ones whose tile came
    /// from the disk at k 1, as (page, ppi, served, new); reset at the first pan after a rest,
    /// `None` before any.
    pub pan: Option<(usize, u32, usize, usize)>,
}

impl AroundState {
    /// Stops the ring: its plan dropped, its job's result to be thrown away.
    pub(crate) fn stop(&mut self) {
        self.generation += 1;
        self.key = None;
        self.pieces.clear();
        self.in_flight = false;
    }
}

/// The side of the need region a pan went to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Above,
    Below,
}

/// A rectangle of cells: columns `c0..c1`, rows `r0..r1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cells {
    c0: u32,
    c1: u32,
    r0: u32,
    r1: u32,
}

impl Cells {
    /// The cells meeting `region`.
    fn of(region: Region) -> Cells {
        Cells {
            c0: region.x / TILE_SIDE,
            c1: (region.x + region.width).div_ceil(TILE_SIDE),
            r0: region.y / TILE_SIDE,
            r1: (region.y + region.height).div_ceil(TILE_SIDE),
        }
    }

    fn empty(&self) -> bool {
        self.c0 >= self.c1 || self.r0 >= self.r1
    }

    /// Its box in raster pixels, clipped to the raster: what one engine call over it asks.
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

    fn area(&self, raster: (u32, u32)) -> u64 {
        let region = self.region(raster);
        u64::from(region.width) * u64::from(region.height)
    }

    fn center(&self, raster: (u32, u32)) -> (f64, f64) {
        let region = self.region(raster);
        (
            f64::from(region.x) + f64::from(region.width) / 2.0,
            f64::from(region.y) + f64::from(region.height) / 2.0,
        )
    }

    /// Its cells, row by row.
    fn cells(&self) -> Vec<(u32, u32)> {
        (self.r0..self.r1)
            .flat_map(|row| (self.c0..self.c1).map(move |column| (column, row)))
            .collect()
    }
}

/// The ring's pieces for a view's visible region on a raster, each one engine call's cells,
/// in the order they are drawn: the cells of the ring box less the need region, cut into the
/// fewest pieces of whole cells no larger than the need region; after a pan (`pan`, the visible
/// region's displacement since the last rest at its page and ppi) the pieces beyond the need on
/// its side first, then nearest first. Ahead is one band, half the visible side deep, beyond the
/// need on the pan's side; with no pan, ½.
pub(crate) fn plan(
    visible: Region,
    raster: (u32, u32),
    around: Around,
    pan: Option<(i64, i64)>,
) -> Vec<Vec<(u32, u32)>> {
    let need_region = asked(visible, raster);
    let need = Cells::of(need_region);
    let side = pan.filter(|&(dx, dy)| dx != 0 || dy != 0).map(|(dx, dy)| {
        match (dx.abs() >= dy.abs(), dx > 0, dy > 0) {
            (true, true, _) => Side::Right,
            (true, false, _) => Side::Left,
            (false, _, true) => Side::Below,
            (false, _, false) => Side::Above,
        }
    });
    let bands = match (around, side) {
        (Around::Off, _) => return Vec::new(),
        (Around::Ahead, Some(side)) => vec![ahead(need_region, need, visible, raster, side)],
        (Around::Ahead | Around::Half, _) => ring(visible, raster, need, 1),
        (Around::One, _) => ring(visible, raster, need, 2),
    };
    let most = need.area(raster).max(1);
    let mut pieces: Vec<Cells> = bands
        .into_iter()
        .filter(|band| !band.empty())
        .flat_map(|band| cut(band, most, raster))
        .collect();
    let middle = (
        f64::from(visible.x) + f64::from(visible.width) / 2.0,
        f64::from(visible.y) + f64::from(visible.height) / 2.0,
    );
    let key = |piece: &Cells| {
        let (x, y) = piece.center(raster);
        let beyond = side.is_some_and(|side| match side {
            Side::Right => x > f64::from(need_region.x + need_region.width),
            Side::Left => x < f64::from(need_region.x),
            Side::Below => y > f64::from(need_region.y + need_region.height),
            Side::Above => y < f64::from(need_region.y),
        });
        let distance = (x - middle.0).powi(2) + (y - middle.1).powi(2);
        (!beyond, distance, piece.r0, piece.c0)
    };
    pieces.sort_by(|a, b| {
        let (a, b) = (key(a), key(b));
        a.0.cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
            .then(a.3.cmp(&b.3))
    });
    pieces.iter().map(Cells::cells).collect()
}

/// The ring box's cells less the need's, as up to four bands: above and below the need (the
/// box's width), left and right of it (the need's rows). The box is the visible region widened
/// by `halves` halves of its width on the left and right and of its height above and below.
fn ring(visible: Region, raster: (u32, u32), need: Cells, halves: u32) -> Vec<Cells> {
    let dw = (visible.width * halves).div_ceil(2);
    let dh = (visible.height * halves).div_ceil(2);
    let left = visible.x.saturating_sub(dw);
    let top = visible.y.saturating_sub(dh);
    let right = (visible.x + visible.width).saturating_add(dw).min(raster.0);
    let bottom = (visible.y + visible.height)
        .saturating_add(dh)
        .min(raster.1);
    let boxed = Cells::of(Region {
        x: left,
        y: top,
        width: right.saturating_sub(left),
        height: bottom.saturating_sub(top),
    });
    let (r0, r1) = (boxed.r0.max(need.r0), boxed.r1.min(need.r1));
    vec![
        Cells {
            r1: need.r0.min(boxed.r1),
            ..boxed
        },
        Cells {
            r0: need.r1.max(boxed.r0),
            ..boxed
        },
        Cells {
            c0: boxed.c0,
            c1: need.c0.min(boxed.c1),
            r0,
            r1,
        },
        Cells {
            c0: need.c1.max(boxed.c0),
            c1: boxed.c1,
            r0,
            r1,
        },
    ]
}

/// Ahead's band: half the visible side deep beyond the need on `side`, along the need.
fn ahead(
    need_region: Region,
    need: Cells,
    visible: Region,
    raster: (u32, u32),
    side: Side,
) -> Cells {
    let dw = visible.width.div_ceil(2);
    let dh = visible.height.div_ceil(2);
    let grid = Cells::of(Region {
        x: 0,
        y: 0,
        width: raster.0,
        height: raster.1,
    });
    match side {
        Side::Right => Cells {
            c0: need.c1,
            c1: (need_region.x + need_region.width + dw)
                .div_ceil(TILE_SIDE)
                .min(grid.c1),
            ..need
        },
        Side::Left => Cells {
            c0: need_region.x.saturating_sub(dw) / TILE_SIDE,
            c1: need.c0,
            ..need
        },
        Side::Below => Cells {
            r0: need.r1,
            r1: (need_region.y + need_region.height + dh)
                .div_ceil(TILE_SIDE)
                .min(grid.r1),
            ..need
        },
        Side::Above => Cells {
            r0: need_region.y.saturating_sub(dh) / TILE_SIDE,
            r1: need.r0,
            ..need
        },
    }
}

/// A band cut along its long side into the fewest pieces of whole cells, each of at most `most`
/// pixels (a single line of cells when none fits).
fn cut(band: Cells, most: u64, raster: (u32, u32)) -> Vec<Cells> {
    let region = band.region(raster);
    let across = region.width >= region.height;
    let count = if across {
        band.c1 - band.c0
    } else {
        band.r1 - band.r0
    };
    let first = band.area(raster).div_ceil(most).clamp(1, u64::from(count));
    let first = u32::try_from(first).unwrap_or(count);
    for parts in first..=count {
        let pieces: Vec<Cells> = (0..parts)
            .map(|part| {
                let start = count * part / parts;
                let end = count * (part + 1) / parts;
                if across {
                    Cells {
                        c0: band.c0 + start,
                        c1: band.c0 + end,
                        ..band
                    }
                } else {
                    Cells {
                        r0: band.r0 + start,
                        r1: band.r0 + end,
                        ..band
                    }
                }
            })
            .collect();
        if parts == count || pieces.iter().all(|piece| piece.area(raster) <= most) {
            return pieces;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const SCREEN: (u32, u32) = (3456, 2160);

    fn region(x: u32, y: u32, (width, height): (u32, u32)) -> Region {
        Region {
            x,
            y,
            width,
            height,
        }
    }

    /// The cells meeting a region, by testing each cell's box: the second path to B and N.
    fn meeting(region: Region, raster: (u32, u32)) -> HashSet<(u32, u32)> {
        let mut out = HashSet::new();
        for column in 0..raster.0.div_ceil(TILE_SIDE) {
            for row in 0..raster.1.div_ceil(TILE_SIDE) {
                let (x, y) = (column * TILE_SIDE, row * TILE_SIDE);
                if x < region.x + region.width
                    && region.x < x + TILE_SIDE
                    && y < region.y + region.height
                    && region.y < y + TILE_SIDE
                {
                    out.insert((column, row));
                }
            }
        }
        out
    }

    fn area(cells: &[(u32, u32)], raster: (u32, u32)) -> u64 {
        ifpdf_view_drawing::cells_area(cells, raster)
    }

    fn center(cells: &[(u32, u32)], raster: (u32, u32)) -> (f64, f64) {
        let c0 = cells.iter().map(|c| c.0).min().unwrap();
        let c1 = cells.iter().map(|c| c.0).max().unwrap() + 1;
        let r0 = cells.iter().map(|c| c.1).min().unwrap();
        let r1 = cells.iter().map(|c| c.1).max().unwrap() + 1;
        Cells { c0, c1, r0, r1 }.center(raster)
    }

    /// ½ and 1 screen, the visible region in the middle, at an edge, at a corner
    /// and fit: the pieces' cells are exactly B less N, none twice, none in N, each piece at most
    /// A_N; in the middle of a large raster ½ is 4 pieces and 1 is 6;
    /// fit has none.
    #[test]
    fn the_ring_is_the_box_less_the_need() {
        let large = (20000, 12000);
        let cases = [
            (region(8000, 5000, SCREEN), large, Some((4, 6))),
            (region(0, 5000, SCREEN), large, None),
            (region(0, 0, SCREEN), large, None),
            (region(0, 0, SCREEN), SCREEN, Some((0, 0))),
        ];
        for (visible, raster, counts) in cases {
            for (around, halves) in [(Around::Half, 1), (Around::One, 2)] {
                let pieces = plan(visible, raster, around, None);
                let need = asked(visible, raster);
                let (dw, dh) = (
                    (visible.width * halves).div_ceil(2),
                    (visible.height * halves).div_ceil(2),
                );
                let (left, top) = (visible.x.saturating_sub(dw), visible.y.saturating_sub(dh));
                let boxed = region(
                    left,
                    top,
                    (
                        (visible.x + visible.width + dw).min(raster.0) - left,
                        (visible.y + visible.height + dh).min(raster.1) - top,
                    ),
                );
                let wanted: HashSet<(u32, u32)> = meeting(boxed, raster)
                    .difference(&meeting(need, raster))
                    .copied()
                    .collect();
                let all: Vec<(u32, u32)> = pieces.iter().flatten().copied().collect();
                let got: HashSet<(u32, u32)> = all.iter().copied().collect();
                assert_eq!(
                    got.len(),
                    all.len(),
                    "no cell twice: {visible:?} {around:?}"
                );
                assert_eq!(got, wanted, "B less N: {visible:?} {around:?}");
                let most = u64::from(need.width) * u64::from(need.height);
                for piece in &pieces {
                    assert!(area(piece, raster) <= most, "{piece:?} over A_N");
                }
                if let Some((half, one)) = counts {
                    let count = if around == Around::Half { half } else { one };
                    assert_eq!(pieces.len(), count, "{visible:?} {around:?}");
                }
            }
        }
    }

    /// after a zoom nearest first; after a pan right the right side's pieces
    /// first; Ahead after a pan right is one band right of N, half the visible width deep, along
    /// N's rows, and after a zoom equals ½.
    #[test]
    fn the_ring_goes_ahead_then_nearest() {
        let raster = (20000, 12000);
        let visible = region(8000, 5000, SCREEN);
        let need = asked(visible, raster);
        let middle = (
            f64::from(visible.x) + f64::from(visible.width) / 2.0,
            f64::from(visible.y) + f64::from(visible.height) / 2.0,
        );
        let distance = |cells: &Vec<(u32, u32)>| {
            let (x, y) = center(cells, raster);
            (x - middle.0).powi(2) + (y - middle.1).powi(2)
        };
        assert!(
            plan(visible, raster, Around::Off, None).is_empty(),
            "Off plans none"
        );
        let zoom = plan(visible, raster, Around::One, None);
        assert!(
            zoom.windows(2).all(|w| distance(&w[0]) <= distance(&w[1])),
            "nearest first after a zoom"
        );
        let pan = plan(visible, raster, Around::One, Some((900, 100)));
        let right = f64::from(need.x + need.width);
        let beyond = |cells: &Vec<(u32, u32)>| center(cells, raster).0 > right;
        let first = pan.iter().take_while(|p| beyond(p)).count();
        assert!(first > 0, "a right piece first");
        assert!(
            pan[first..].iter().all(|p| !beyond(p)),
            "every right piece before the rest"
        );

        let ahead = plan(visible, raster, Around::Ahead, Some((900, 100)));
        let c0 = (need.x + need.width) / TILE_SIDE;
        let c1 = (need.x + need.width + SCREEN.0 / 2).div_ceil(TILE_SIDE);
        let wanted: HashSet<(u32, u32)> = (c0..c1)
            .flat_map(|column| {
                (need.y / TILE_SIDE..(need.y + need.height).div_ceil(TILE_SIDE))
                    .map(move |row| (column, row))
            })
            .collect();
        let got: HashSet<(u32, u32)> = ahead.iter().flatten().copied().collect();
        assert_eq!(got, wanted, "one band right of N");
        assert_eq!(ahead.len(), 1);
        assert_eq!(
            plan(visible, raster, Around::Ahead, None),
            plan(visible, raster, Around::Half, None),
            "Ahead after a zoom is ½"
        );
    }





    #[test]
    fn the_order_at_rest_goes_by_cost() {
        let raster = (1024, 1024);
        let visible = region(0, 0, raster);
        let cells: Vec<(u32, u32)> = meeting(visible, raster).into_iter().collect();
        let cost = |full, quick, calls: f64| SharpCost {
            full,
            quick,
            calls: Duration::from_secs_f64(calls),
            ceiling: 4,
            cells: &cells,
            visible,
            raster,
        };
        assert!(sharp_first(RestOrder::Auto, Some(SHARP_FIRST)), "at 0.5 s");
        assert!(!sharp_first(RestOrder::Auto, Some(SHARP_FIRST + 1e-6)));
        assert!(!sharp_first(RestOrder::Auto, None), "no estimate: the ring");
        assert!(!sharp_first(RestOrder::Ring, Some(0.0)));
        assert!(sharp_first(RestOrder::Sharp, None));

        // The raster is 4 units of 512²; f̂ 1 s makes one call the cheapest.
        let full = sharp_seconds(&cost(Some((1.0, 0.1)), Some((0.0, 9.0)), 9.0));
        assert_eq!(full, Some(1.0 + 0.1 * 4.0), "the full k's estimate first");
        let full = |cell| sharp_seconds(&cost(Some((0.0, cell)), None, 0.0));
        assert!(sharp_first(RestOrder::Auto, full(0.1)), "0.4 s");
        assert!(!sharp_first(RestOrder::Auto, full(0.15)), "0.6 s");

        // ĉ 0.02 at k 1: 0.08 s for the pass at k 1, 1.28 s at k 4.
        let quick = sharp_seconds(&cost(None, Some((0.0, 0.02)), 0.0));
        assert_eq!(quick, Some(0.02 * 16.0 * 4.0), "ĉ × ceiling²");
        assert!(!sharp_first(RestOrder::Auto, quick));
        // 50 ms of quick calls: 0.8 s at k 4.
        let calls = sharp_seconds(&cost(None, None, 0.05));
        assert_eq!(calls, Some(0.05 * 16.0), "the calls × ceiling²");
        assert!(!sharp_first(RestOrder::Auto, calls));
        assert_eq!(sharp_seconds(&cost(None, None, 0.0)), None);
    }
}
