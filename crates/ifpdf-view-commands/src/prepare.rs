//! The level ahead: its ppis, its blocks and their
//! order, as pure functions. The session runs its calls while a window waits and at rest.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use ifpdf_view_drawing::TILE_SIDE;

use crate::view::{MAX_LEVEL, MIN_LEVEL, ppi_of};

/// The side of a level's block in cells.
pub const PREPARE_SIDE: u32 = 8;
/// The most level calls at once in a session.
pub const PREPARE_CALLS: usize = 3;
/// A block call's working memory, m(S).
pub const PREPARE_CALL_BYTES: u64 = 320 << 20;
/// The level's share of the disk bound per document: one part in this many.
pub(crate) const PREPARE_DISK_SHARE: u64 = 2;
/// The most the level's calls at rest may grow a document's kept store, summed since its
/// opening.
pub(crate) const PREPARE_KEPT_BYTES: u64 = 100 << 20;
/// How long a window waits at least before its mark shows: no sign for a shorter wait.
pub(crate) const PREPARE_MARK: Duration = Duration::from_millis(300);

/// The session's switch of the level ahead: `Off` in `Session::new`, no wait and no level
/// at rest, so that tests and benches open and rest as before; `Rest` for the setting Off, the
/// level at rest only; `Open` for the setting On, the wait at an opening and the level at rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Prepare {
    #[default]
    Off,
    Rest,
    Open,
}

/// Why a window's wait ended, as the timing log names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// Every block of `L` done: written or failed.
    Done,
    /// The disk share stopped `L`'s blocks.
    Capped,
    /// `view.draw.stop` or the setting turned off.
    User,
    /// The window closed while it waited.
    Closed,
}

impl Ended {
    /// The cause's code in the timing log's `prepared` line.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Ended::Done => "done",
            Ended::Capped => "capped",
            Ended::User => "user",
            Ended::Closed => "closed",
        }
    }
}

/// A window's level ahead: its wait, the level it draws and that level's blocks left.
#[derive(Clone, Debug, Default)]
pub(crate) struct PrepareState {
    /// Raised by every stop: a job of an older one is dropped.
    pub generation: u64,
    /// The install the window waits from; `None` once the wait is over, or with none.
    pub waits: Option<Instant>,
    /// The level being drawn, (page, ppi), and whether its calls are at rest (not the wait's);
    /// `None` until planned, and after a stop (the next rest plans again from the disk).
    pub level: Option<(usize, u32, bool)>,
    /// The level's blocks not yet asked, in order.
    pub blocks: Vec<Block>,
    /// The level's plan stopped at the disk share: once its blocks are done, the document's
    /// level ends.
    pub capped: bool,
    /// The wait's level: its cells planned at its first plan (0: not planned yet), and of those
    /// the cells not done.
    pub planned: usize,
    pub left: usize,
    /// The cells of the need whose first picture was shown at that plan: what the wait had done
    /// before its first block.
    pub pictured: usize,
    /// The levels done, (page, ppi): planned with no block left, or ended by the share.
    pub done: HashSet<(usize, u32)>,
    /// How the last wait ended, for the timing log; `None` before any end.
    pub ended: Option<Ended>,
}

impl PrepareState {
    /// Stops the level: its plan dropped, its jobs' results to be thrown away; the wait goes on.
    pub(crate) fn stop(&mut self) {
        self.generation += 1;
        self.level = None;
        self.blocks.clear();
        self.capped = false;
    }

    /// The share of the wait's work done, 0 to 1: the first picture's cells and the level's done,
    /// of the first picture's and the level's planned. Before the plan, 0.
    pub(crate) fn share(&self) -> f64 {
        if self.planned == 0 {
            return 0.0;
        }
        let done = self.planned.saturating_sub(self.left.min(self.planned));
        (self.pictured + done) as f64 / (self.pictured + self.planned) as f64
    }
}

/// How a level's blocks share the machine with the views' own passes: the most of them
/// in flight together, min(`pool` − 1, `fit`), at least 1, so that one worker of the job pool
/// stays free and the passes lie within the level's memory too; and the threads each asks of the
/// budget `threads` while a window's full pass and its blocks go side by side, an even share among
/// as many calls as may go then, at least 1. `fit`: the calls whose working memory the level's
/// share holds; `n`: the most blocks at once.
pub(crate) fn beside(pool: usize, fit: usize, n: usize, threads: usize) -> (usize, usize) {
    let bound = pool.saturating_sub(1).min(fit).max(1);
    let calls = (n + 1).min(bound);
    (bound, (threads / calls).max(1))
}

/// The device ppis of `L` and 2`L`. `L` is the smallest of 100 % × 2ⁿ (n ≥ 0) at least
/// twice the fit's scale; each ppi as the view computes the ppi of a zoom: the scale clamped
/// within the levels at the display's scale `display`, then rounded (`View::scale_of`,
/// `View::ppi`), so that a zoom to 100 % × 2ⁿ asks the same keys. `natural` and `fit` are the
/// scales `Zoom::Natural(None)` and `Zoom::Fit` give; `lines` as in [`ppi_of`].
pub(crate) fn levels(natural: f64, fit: f64, display: f64, lines: bool) -> (u32, u32) {
    let ppi = |scale: f64| {
        let level = (scale * display).clamp(MIN_LEVEL, MAX_LEVEL) / display * display;
        ppi_of(level, lines)
    };
    let mut scale = natural;
    for _ in 0..64 {
        if scale >= 2.0 * fit || scale * display >= MAX_LEVEL {
            break;
        }
        scale *= 2.0;
    }
    (ppi(scale), ppi(2.0 * scale))
}

/// One block of a level: its place on the grid of blocks and its cells not held on disk
/// at k 1, by row, then column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Block {
    pub(crate) at: (u32, u32),
    pub(crate) cells: Vec<(u32, u32)>,
}

/// A level's plan: the blocks to make in their order, and whether the disk share stopped it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) blocks: Vec<Block>,
    pub(crate) capped: bool,
}

/// The blocks of `side` × `side` cells over a raster of `raster` pixels, aligned at the
/// raster's top left corner, the last column and row narrower; center-out from `center` (raster
/// pixels, clamped to the raster) by the squared distance from the block's center, ties by row,
/// then column. Each block keeps its cells not in `held`;
/// a block with none is skipped. The blocks stop before the first whose
/// cells, `cell_bytes` each, would pass `room` with those before it (`capped`).
pub(crate) fn plan(
    raster: (u32, u32),
    side: u32,
    center: (f64, f64),
    held: &HashSet<(u32, u32)>,
    cell_bytes: u64,
    room: u64,
) -> Plan {
    let side = side.max(1);
    let cells = (raster.0.div_ceil(TILE_SIDE), raster.1.div_ceil(TILE_SIDE));
    let grid = (cells.0.div_ceil(side), cells.1.div_ceil(side));
    let (cx, cy) = (
        center.0.clamp(0.0, f64::from(raster.0)),
        center.1.clamp(0.0, f64::from(raster.1)),
    );
    let span = |at: u32, count: u32, length: u32| {
        let first = at * side;
        let end = (first + side).min(count);
        let middle =
            (f64::from(first * TILE_SIDE) + f64::from((end * TILE_SIDE).min(length))) / 2.0;
        (first..end, middle)
    };
    let mut order: Vec<(f64, u32, u32)> = Vec::new();
    for row in 0..grid.1 {
        let (_, y) = span(row, cells.1, raster.1);
        for column in 0..grid.0 {
            let (_, x) = span(column, cells.0, raster.0);
            let (dx, dy) = (x - cx, y - cy);
            order.push((dx * dx + dy * dy, row, column));
        }
    }
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut out = Plan::default();
    let mut bytes = 0u64;
    for (_, row, column) in order {
        let (rows, _) = span(row, cells.1, raster.1);
        let (columns, _) = span(column, cells.0, raster.0);
        let missing: Vec<(u32, u32)> = rows
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .filter(|cell| !held.contains(cell))
            .collect();
        if missing.is_empty() {
            continue;
        }
        let more = u64::try_from(missing.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(cell_bytes);
        if bytes.saturating_add(more) > room {
            out.capped = true;
            break;
        }
        bytes = bytes.saturating_add(more);
        out.blocks.push(Block {
            at: (column, row),
            cells: missing,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    /// The ppi a zoom to `percent` asks at a display of `display_ppi` logical pixels per inch
    /// and a display scale `display`: `View::scale_at`'s scale, then `View::scale_of`'s clamp
    /// and `View::ppi`'s rounding.
    fn zoom_ppi(percent: f64, display_ppi: f64, display: f64) -> u32 {
        let scale = percent / 100.0 * display_ppi / crate::display::ASSUMED;
        let level = (scale * display).clamp(MIN_LEVEL, MAX_LEVEL) / display * display;
        ppi_of(level, false)
    }

    /// The pixels of a block's cells' box, clipped to the raster: its center.
    fn middle(block: &Block, raster: (u32, u32)) -> (f64, f64) {
        let edge = |pick: fn(&(u32, u32)) -> u32, length: u32| {
            let first = block.cells.iter().map(pick).min().unwrap() * TILE_SIDE;
            let end = ((block.cells.iter().map(pick).max().unwrap() + 1) * TILE_SIDE).min(length);
            (f64::from(first) + f64::from(end)) / 2.0
        };
        (edge(|c| c.0, raster.0), edge(|c| c.1, raster.1))
    }

    /// The blocks follow center-out from `center`: the first holds it, then by the squared
    /// distance, ties by row, then column.
    fn center_out(plan: &Plan, raster: (u32, u32), center: (f64, f64)) {
        let first = &plan.blocks[0];
        let side = TILE_SIDE as f64;
        let (column, row) = (
            (center.0.min(f64::from(raster.0) - 1.0) / side) as u32,
            (center.1.min(f64::from(raster.1) - 1.0) / side) as u32,
        );
        assert!(
            first.cells.contains(&(column, row)),
            "the first block holds the center"
        );
        let keys: Vec<(f64, u32, u32)> = plan
            .blocks
            .iter()
            .map(|block| {
                let (x, y) = middle(block, raster);
                let (dx, dy) = (x - center.0.min(f64::from(raster.0)), y - center.1);
                (dx * dx + dy * dy, block.at.1, block.at.0)
            })
            .collect();
        for pair in keys.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            assert!(
                a.0 < b.0 || (a.0 == b.0 && (a.1, a.2) < (b.1, b.2)),
                "center-out: {a:?} before {b:?}"
            );
        }
    }

    /// the calls at once leave one worker free and stay within the memory, yet a small
    /// machine always has room for one, or its wait would never end; the calls side by side share
    /// the threads evenly, so that the pass is not left the least grant.
    #[test]
    fn the_blocks_and_the_pass_share_the_machine() {
        for ((pool, fit, n, threads), expected) in [
            ((5, 64, 3, 17), (4, 4)),
            ((4, 64, 3, 17), (3, 5)),
            ((5, 64, 3, 5), (4, 1)),
            ((2, 64, 1, 1), (1, 1)),
            ((1, 0, 1, 1), (1, 1)),
        ] {
            assert_eq!(
                beside(pool, fit, n, threads),
                expected,
                "a pool of {pool}, memory for {fit}, {n} blocks, {threads} threads"
            );
        }
    }

    /// `L` is 100 % on a large sheet and 200 % on A4 at a fit of 77 %, 2`L` the zoom
    /// twice `L`'s, each the ppi the zoom to that percent asks. All are whole, so a page of lines
    /// alone, whose ppi is rounded down, has the same, at 1.25 too, where the level comes out a
    /// little under 120 ppi.
    #[test]
    fn the_level_is_a_zoom_of_a_power_of_two() {
        for (display_ppi, display) in [(72.0, 2.0), (127.0, 2.0), (96.0, 1.0), (96.0, 1.25)] {
            let natural = display_ppi / crate::display::ASSUMED;
            for lines in [false, true] {
                let sheet = levels(natural, 0.1 * natural, display, lines);
                assert_eq!(
                    sheet,
                    (
                        zoom_ppi(100.0, display_ppi, display),
                        zoom_ppi(200.0, display_ppi, display)
                    ),
                    "a large sheet at {display_ppi}, lines {lines}"
                );
                let a4 = levels(natural, 0.77 * natural, display, lines);
                assert_eq!(
                    a4,
                    (
                        zoom_ppi(200.0, display_ppi, display),
                        zoom_ppi(400.0, display_ppi, display)
                    ),
                    "A4 at 77 % at {display_ppi}, lines {lines}"
                );
            }
        }
    }




    #[test]
    fn the_blocks_cover_the_raster_center_out() {
        let none = HashSet::new();
        for raster in [(2600u32, 1100u32), (300, 200)] {
            let all: HashSet<(u32, u32)> = (0..raster.1.div_ceil(TILE_SIDE))
                .flat_map(|y| (0..raster.0.div_ceil(TILE_SIDE)).map(move |x| (x, y)))
                .collect();
            for center in [
                (f64::from(raster.0) / 2.0, f64::from(raster.1) / 2.0),
                (f64::from(raster.0) + 500.0, 10.0),
            ] {
                let plan = plan(raster, 4, center, &none, 1, u64::MAX);
                let cells: Vec<(u32, u32)> =
                    plan.blocks.iter().flat_map(|b| b.cells.clone()).collect();
                let unique: HashSet<(u32, u32)> = cells.iter().copied().collect();
                assert_eq!(unique.len(), cells.len(), "no cell twice on {raster:?}");
                assert_eq!(unique, all, "the raster's cells on {raster:?}");
                assert!(!plan.capped);
                center_out(&plan, raster, center);
            }
        }
    }



    #[test]
    fn the_plan_skips_held_blocks_and_stops_at_the_share() {
        let raster = (2600, 1100);
        let center = (1300.0, 550.0);
        let whole = plan(raster, 4, center, &HashSet::new(), 1, u64::MAX);
        let first = &whole.blocks[0];
        let mut held: HashSet<(u32, u32)> = first.cells.iter().copied().collect();
        held.insert(whole.blocks[1].cells[0]);
        let skipped = plan(raster, 4, center, &held, 1, u64::MAX);
        assert!(
            skipped.blocks.iter().all(|block| block.at != first.at),
            "held: skipped"
        );
        assert_eq!(skipped.blocks[0].at, whole.blocks[1].at);
        assert_eq!(skipped.blocks[0].cells, whole.blocks[1].cells[1..]);
        assert_eq!(skipped.blocks.len(), whole.blocks.len() - 1);

        let two = u64::try_from(whole.blocks[0].cells.len() + whole.blocks[1].cells.len()).unwrap();
        let capped = plan(raster, 4, center, &HashSet::new(), 3, 3 * two + 2);
        assert_eq!(
            capped.blocks,
            whole.blocks[..2],
            "the third would pass the share"
        );
        assert!(capped.capped);
    }
}
