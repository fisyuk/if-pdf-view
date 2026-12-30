//! The split rule: which of a pass's ordered missing
//! cells the next engine call asks. The grid is one of 256 (`TILE_SIDE`); a call asks a block of
//! 1 × 1, 2 × 2 or 4 × 4 cells, or the pass's missing cells at once. Each open document keeps
//! a page's estimate per pass kind and octave (⌊log2 ppi⌋), set by a
//! probe of three calls: a block (t0), another (t1), then more (t2), each timed from its job's
//! start to the poll that takes its result, with the area it asked. The probe's calls are kept
//! across needs. The first call carries a once-per-document cost,
//! so t1 is the second's. The choice of the block's side is made per need, from the estimate and
//! the need's visible region and raster. A rough pass on a page with a finished k 1 call has a
//! probe of two calls, a block, then the rest, and its first is like any other:
//! [`Marks::alike`].
//!
//! Every finished plates call teaches its octave, under
//! every call rule: at one ppi, the first call there kept apart (it makes the engine's prepared
//! page; not where it is like any other), the smallest and the largest of the others make an estimate
//! once they are a pair. And an octave with no estimate of its own takes `Whole`, never blocks, from
//! the numbers carried from the page's nearest measured octave.
//!
//! A `Whole` pass is split, screen first or in strips, by the numbers of [`Marks::split`].
//!
//! The quick picture comes first: a k 1 pass that
//! goes as `Whole`, by own or carried numbers, makes its first call in one only where that brings
//! the first picture little later than a block of 512 would ([`one_call`]); else that block goes
//! first, then the rest.
//!
//! A k 1 call may go in strips asked at once:
//! [`Marks::in_strips`]. It teaches as the call of one strip, a true call of that area; its ĉ is
//! 1.0 to 1.7 times one call's, so f̂ comes out low, and an octave that had one goes `Whole`.

use std::collections::HashMap;
use std::time::Duration;

use ifpdf_view_drawing::work::Strips;
use ifpdf_view_drawing::{ROUGH_K, Region, TILE_SIDE, blocks, cells_area, tile_cells, tile_region};

/// How a pass's missing cells go to engine calls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CallRule {
    /// By each page's estimate, probed once per page, pass kind and octave.
    #[default]
    Measured,
    /// One cell of 256 per call (tests and measurements).
    Tiles,

    Whole,
    /// One block of this side (256, 512 or 1024) per call (measurements).
    Blocks(u32),
}

/// How a pass at a need goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallMark {
    /// One block of this side per call, center-out.
    Blocks(u32),
    /// A pass's missing cells in one call.
    Whole,
}

/// The estimates of two calls, in seconds: a call's fixed part, the cost of 512 × 512 pixels asked
/// and the first call's excess; and a choice by them (`mark`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Estimate {
    pub page: usize,
    /// The `max_k` of the pass: 1 for the quick k = 1 pass and for Off's, else the
    /// full pass's ceiling, 2 or 4.
    pub max_k: u8,
    /// ⌊log2 ppi⌋.
    pub octave: u32,
    /// The ppi of its calls (a probe's over two ppis: of the third).
    pub ppi: u32,
    /// The choice at the need of the probe's third call, or of the last call at the pair's ppi;
    /// each need chooses again.
    pub mark: CallMark,
    /// f̂ = t1 − ĉ · A1 / 512².
    pub fixed: f64,
    /// ĉ = (t2 − t1) · 512² / (A2 − A1).
    pub cell: f64,
    /// ĉ⁺ = max(ĉ, 0) + 0.05 · t2 · 512² / (A2 − A1): ĉ with the noise of two calls, what another
    /// octave is told.
    pub cell_above: f64,
    /// t0 − t1: the first call's excess over the second's, the once-per-document cost (a page
    /// record the first call builds); never part of f̂. About 0 where the first call is like any
    /// other ([`Marks::alike`]): it is one of the pair then.
    pub once: f64,
    /// A2 − A1, pixels: an estimate is replaced only by a pair of no smaller base.
    pub base: u64,
    /// Its calls are a pair: at one ppi, neither the first there unless that one is like any other
    /// ([`Marks::alike`]), the larger at least twice the smaller and one unit more. Only such an
    /// estimate is carried to other octaves.
    pub sound: bool,
    /// Its octave and pass kind had a call in strips: the pass goes `Whole` there, whatever
    /// `mark` says.
    pub strips: bool,
}

/// The block sides of the choice.
const SIDES: [u32; 3] = [256, 512, 1024];

/// The probe's block side when the pass has no side yet.
const PROBE_SIDE: u32 = 512;

/// The fewest missing blocks a probe starts on: the first, the second, and at least three
/// others; the same where it has no second ([`Marks::alike`]). Below it a pass is one call and the
/// estimate stays unset (ĉ would rest on one block's difference, within one call's noise).
const PROBE_BLOCKS: usize = 5;

/// The most blocks of the full pass's third probe call, after a quick pass by blocks: the
/// rest of the pass would cost a whole call.
const PROBE_LAST: usize = 4;

/// The choice's bound: the smallest side whose time stays within it × the fastest.
const WITHIN: f64 = 1.25;

/// The pixels of the estimate's unit, 512 × 512.
const UNIT: f64 = 512.0 * 512.0;

/// Two calls are a pair when the larger asks at least this many times the smaller...
const PAIR_TIMES: u64 = 2;

/// ... and at least this many pixels more, one unit: blocks of 256 and 512 alone never make one.
const PAIR_MORE: u64 = 512 * 512;

/// The share of the larger call's time taken as noise in ĉ⁺.
///
const NOISE: f64 = 0.05;

/// The least fixed part carried to another octave, seconds: light pages and blank areas
/// (f̂ 0 to 30 ms) are probed.
const CARRY_FIXED: f64 = 0.05;

/// The first picture's budget, seconds: where a block of 512 keeps it, one
/// call may bring the first picture later by a fixed bound only ([`one_call`]), ...
const FIRST: f64 = 0.2;

/// ... by the octave's own numbers half the budget, ...
const LATE_OWN: f64 = 0.1;

/// ... by carried ones, whose c′ is an upper bound, the whole of it; ...
const LATE_CARRIED: f64 = 0.2;

/// ... and where even the block misses it, by this many times the block's time: the screen weighs
/// twice the first picture.
const LATE_TIMES: f64 = 2.0;

/// ⌊log2 ppi⌋: an estimate made at one octave decides only that octave.
pub(crate) fn octave(ppi: u32) -> u32 {
    ppi.max(1).ilog2()
}

/// A pass: page, `max_k`, ppi;
/// a rough one's `max_k` is [`ROUGH_K`].
pub(crate) type Pass = (usize, u8, u32);

/// One call: the pixels it asked and its time to View.
type Probed = (u64, Duration);

/// A call that went in strips: the strips, and the engine's time of the whole call.
pub(crate) type InStrips = (Strips, Duration);

/// What a mark rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarkBy {
    /// The call rule alone, a fixed one.
    Rule,
    /// The estimate of the pass's own octave.
    Own,
    /// The numbers carried from another octave: always `Whole`.
    Carried,
}

/// A probe's step: its ppi, whether it was not the first call there, and the call.
#[derive(Clone, Copy, Debug)]
struct Step {
    ppi: u32,
    warm: bool,
    call: Probed,
}

/// The calls of one ppi: the first apart, the smallest and the largest of the others by area, of
/// equal areas the faster. A first call like any other ([`Marks::alike`]) is among these too.
#[derive(Clone, Copy, Debug)]
struct Calls {
    ppi: u32,
    first: Duration,
    ends: Option<(Probed, Probed)>,
}

/// What a page's calls of one pass kind and octave taught: the probe's steps, over the octave's
/// needs and ppis, until an estimate stands (none of a probe whose first call is like any
/// other, [`Marks::alike`]); the calls of the last ppi; whether one went in strips.
#[derive(Clone, Debug, Default)]
struct Taught {
    probe: Vec<Step>,
    calls: Option<Calls>,
    strips: bool,
}

impl Taught {
    /// Counts a call at `ppi`; whether it may be one of a pair: it is not the first there, or it
    /// is one like any other (`alike`: [`Marks::alike`]).
    fn count(&mut self, ppi: u32, call: Probed, alike: bool) -> bool {
        let Some(calls) = self.calls.as_mut().filter(|calls| calls.ppi == ppi) else {
            self.calls = Some(Calls {
                ppi,
                first: call.1,
                ends: alike.then_some((call, call)),
            });
            return alike;
        };
        let (mut least, mut most) = calls.ends.unwrap_or((call, call));
        let faster = |than: Probed| call.0 == than.0 && call.1 < than.1;
        if call.0 < least.0 || faster(least) {
            least = call;
        }
        if call.0 > most.0 || faster(most) {
            most = call;
        }
        calls.ends = Some((least, most));
        true
    }
}

/// Whether two areas of calls, the smaller first, are a pair's.
fn pair(small: u64, large: u64) -> bool {
    large >= PAIR_TIMES * small && large >= small + PAIR_MORE
}

/// The next call of a pass: its cells, and whether it is a step of the probe.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Next {
    pub cells: Vec<(u32, u32)>,
    pub probe: bool,
    /// A margin strip: stopped by any new need.
    pub strip: bool,
}

/// The estimates and the probes in progress of one open document, forgotten with it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Marks {
    estimates: HashMap<(usize, u8, u32), Estimate>,
    taught: HashMap<(usize, u8, u32), Taught>,
}

impl Marks {
    /// The estimate at `octave` of the quick pass that goes with a pass of `max_k`: the k 1 one's,
    /// for a rough pass its own, and for a pass above k 1 the rough one's where k 1 has none.
    ///
    fn quick(&self, (page, max_k): (usize, u8), octave: u32) -> Option<&Estimate> {
        let at = |kind: u8| self.estimates.get(&(page, kind, octave));
        match max_k {
            ROUGH_K => at(ROUGH_K),
            1 => at(1),
            _ => at(1).or_else(|| at(ROUGH_K)),
        }
    }

    /// Whether a call of `pass` may go in strips: at k 1, rough or exact,
    /// once the page has a finished k 1 call at any scale. The page's first one would decode its
    /// images once a strip.
    pub(crate) fn in_strips(&self, (page, max_k, _): Pass) -> bool {
        max_k <= 1 && self.known(page)
    }

    /// Whether the page has a finished k 1 call at any scale: its images are most likely decoded.
    fn known(&self, page: usize) -> bool {
        (self.taught.keys()).any(|&(taught, kind, _)| taught == page && kind <= 1)
    }

    /// The steps the probe of a pass's octave has made.
    fn steps(&self, (page, max_k, ppi): Pass) -> usize {
        (self.taught.get(&(page, max_k, octave(ppi)))).map_or(0, |taught| taught.probe.len())
    }

    /// Whether an unprobed pass's first call is like any other, so that each need asks one block,
    /// then the rest, and keeps no step: a rough pass prepares no page, and on a
    /// [`Marks::known`] one its block decodes nothing, most likely. One that does raises f̂ and
    /// lowers ĉ, so the page goes in one call with no block first, here and in the octaves this
    /// is carried to, until a later pair replaces the estimate: rare, and accepted. Not where a
    /// probe began before the page was known.
    fn alike(&self, pass: Pass) -> bool {
        pass.1 == ROUGH_K && self.steps(pass) == 0 && self.known(pass.0)
    }

    /// How a pass goes at a need under `rule`, and what that rests on: the rule's own; under
    /// `Measured` the choice by the page's estimate at the pass kind and the ppi's octave, at the
    /// need's `visible` region and `raster`, `Whole` where a call there went in strips; a pass
    /// above k 1 whose k 1 pass chooses `Whole` by its octave's estimate is `Whole` (no probe above
    /// k 1); with no such estimate the `Whole` carried from another octave; `None` while
    /// unprobed.
    pub(crate) fn mark(
        &self,
        rule: CallRule,
        (page, max_k, ppi): Pass,
        visible: Region,
        raster: (u32, u32),
    ) -> Option<(CallMark, MarkBy)> {
        match rule {
            CallRule::Tiles => Some((CallMark::Blocks(TILE_SIDE), MarkBy::Rule)),
            CallRule::Whole => Some((CallMark::Whole, MarkBy::Rule)),
            CallRule::Blocks(side) => Some((CallMark::Blocks(side), MarkBy::Rule)),
            CallRule::Measured => {
                let of = |e: &Estimate| match e.strips {
                    true => CallMark::Whole,
                    false => choose(e.fixed, e.cell, visible, raster),
                };
                let quick = self.quick((page, max_k), octave(ppi)).map(of);
                if max_k > 1 && quick == Some(CallMark::Whole) {
                    return Some((CallMark::Whole, MarkBy::Own));
                }
                let own = self.estimates.get(&(page, max_k, octave(ppi))).map(of);
                own.map(|mark| (mark, MarkBy::Own)).or_else(|| {
                    self.carried((page, max_k), ppi, visible, raster)
                        .map(|_| (CallMark::Whole, MarkBy::Carried))
                })
            }
        }
    }

    /// The numbers (f′, c′) by which a page's passes at an octave without a k 1 estimate go as
    /// `Whole` at a need, [`carry`]'s from the page's sound k 1 estimate of
    /// the nearest octave below, else of the nearest above; `None` where an estimate above k 1 of
    /// this octave chooses blocks there (nothing else would put a wrong carry right).
    fn carried(
        &self,
        (page, max_k): (usize, u8),
        ppi: u32,
        visible: Region,
        raster: (u32, u32),
    ) -> Option<(f64, f64)> {
        let here = octave(ppi);
        if self.quick((page, max_k), here).is_some() {
            return None;
        }
        let blocks_above = self.estimates.values().any(|e| {
            (e.page, e.octave) == (page, here)
                && e.max_k > 1
                && choose(e.fixed, e.cell, visible, raster) != CallMark::Whole
        });
        if blocks_above {
            return None;
        }
        let sound = |octave: u32| {
            self.quick((page, max_k), octave)
                .filter(|estimate| estimate.sound)
        };
        let source = (0..here)
            .rev()
            .find_map(sound)
            .or_else(|| (here + 1..u32::BITS).find_map(sound))?;
        carry(source, ppi, visible, raster)
    }

    /// The next call of a pass over its `missing` cells (center-out) at a need of `region`:
    /// all for a request over the whole raster; under a `Whole` mark with the page's estimate
    /// (`Measured`), the missing cells meeting the visible region first when the need goes
    /// screen first, then the margin's strips in turn, a call's found cells left out by
    /// strips when cheaper; else all, and under a carried `Whole`; but of a k 1 pass's
    /// first call (`called`: the pass has made one) only its first block of 512 with a visible
    /// cell, if any, where [`one_call`] says the whole of it shows too late; the first
    /// block of the mark's side; unprobed, the probe's next step: a block, another (at least
    /// [`PROBE_BLOCKS`] missing at its start), then the rest of the pass, or at most
    /// [`PROBE_LAST`] blocks for a pass above k 1 whose k 1 pass goes by blocks, whose side it
    /// probes with. A probe left by its need goes on at the next need of its pass. Where the
    /// first call is like any other ([`Marks::alike`]) there is no second block, and each need
    /// starts anew: a block, then, `called`, the rest.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn next(
        &self,
        rule: CallRule,
        pass: Pass,
        missing: &[(u32, u32)],
        region: Region,
        visible: Region,
        raster: (u32, u32),
        whole: bool,
        called: bool,
    ) -> Next {
        let all = || Next {
            cells: missing.to_vec(),
            probe: false,
            strip: false,
        };
        if missing.is_empty() || whole {
            return all();
        }
        let (page, max_k, ppi) = pass;
        match self.mark(rule, pass, visible, raster) {
            Some((CallMark::Whole, by)) => {
                let screen = tile_cells(visible, raster).unwrap_or_default();
                let next = self.whole(rule, pass, missing, region, visible, raster, &screen);
                let numbers = match by {
                    MarkBy::Rule => None,
                    MarkBy::Own => self.split(rule, pass).map(|own| (own, LATE_OWN)),
                    MarkBy::Carried => self
                        .carried((page, max_k), ppi, visible, raster)
                        .map(|carried| (carried, LATE_CARRIED)),
                };
                let Some((numbers, late)) = numbers.filter(|_| max_k <= 1 && !called) else {
                    return next;
                };
                // The first block has a visible cell wherever one is missing.
                let Some(block) = blocks(&next.cells, visible, PROBE_SIDE)
                    .into_iter()
                    .next()
                    .filter(|block| block.iter().any(|cell| screen.contains(cell)))
                else {
                    return next;
                };
                let areas = (cells_area(&next.cells, raster), cells_area(&block, raster));
                if one_call(numbers, areas, late) {
                    return next;
                }
                Next {
                    cells: block,
                    ..next
                }
            }
            Some((CallMark::Blocks(side), _)) => Next {
                cells: blocks(missing, visible, side)
                    .into_iter()
                    .next()
                    .unwrap_or_default(),
                probe: false,
                strip: false,
            },
            None => {
                let quick = |kind: u8| match self.mark(rule, (page, kind, ppi), visible, raster) {
                    Some((CallMark::Blocks(side), _)) if max_k > 1 => Some(side),
                    _ => None,
                };
                let quick_side = quick(1).or_else(|| quick(ROUGH_K));
                let side = quick_side.unwrap_or(PROBE_SIDE);
                let groups = blocks(missing, visible, side);
                let done = match (self.alike(pass), called) {
                    (true, false) => 0,
                    (true, true) => 2,
                    (false, _) => self.steps(pass),
                };
                let count = match done {
                    0 if groups.len() < PROBE_BLOCKS => return all(),
                    0 | 1 => 1,
                    _ if quick_side.is_some() => PROBE_LAST,
                    _ => groups.len(),
                };
                Next {
                    cells: groups.into_iter().take(count).flatten().collect(),
                    probe: true,
                    strip: false,
                }
            }
        }
    }

    /// A `Whole` pass's next call ([`Marks::next`]) before the quick picture's rule: the missing
    /// cells of the `screen` (those meeting the visible region) first when the need goes screen
    /// first, then the margin's strips in turn, a call's found cells left out by strips when
    /// cheaper; all where [`Marks::split`] has no numbers.
    #[allow(clippy::too_many_arguments)]
    fn whole(
        &self,
        rule: CallRule,
        pass: Pass,
        missing: &[(u32, u32)],
        region: Region,
        visible: Region,
        raster: (u32, u32),
        screen: &[(u32, u32)],
    ) -> Next {
        let call = |cells: Vec<(u32, u32)>, strip: bool| Next {
            cells,
            probe: false,
            strip,
        };
        let Some((fixed, cell)) = self.split(rule, pass) else {
            return call(missing.to_vec(), false);
        };
        let candidate: Vec<(u32, u32)> = if self.screen_first(rule, pass, region, visible, raster) {
            missing
                .iter()
                .filter(|c| screen.contains(c))
                .copied()
                .collect()
        } else {
            missing.to_vec()
        };
        if candidate.is_empty() {
            // The margin: its first strip in turn, at the pass's k.
            let strip = bounds(screen)
                .and_then(|box_| strips(missing, box_).into_iter().next())
                .unwrap_or_else(|| missing.to_vec());
            return call(strip, true);
        }
        let cells = gap_strip(&candidate, visible, raster, fixed, cell).unwrap_or(candidate);
        call(cells, false)
    }

    /// The numbers for splitting a `Whole` pass under `Measured`: f̂ (at least 0) and ĉ (above
    /// 0) of its pass kind's estimate at the octave, else of the quick pass's there
    /// ([`Marks::quick`]), for a pass above k 1 alone, its ĉ then × k²: k² samples a pixel cost
    /// about k² as much, and f̂ stays. Never carried numbers: c′, an upper bound, would cut a
    /// flat page into strips.
    fn split(&self, rule: CallRule, (page, max_k, ppi): Pass) -> Option<(f64, f64)> {
        if rule != CallRule::Measured {
            return None;
        }
        let (estimate, scale) = match self.estimates.get(&(page, max_k, octave(ppi))) {
            Some(own) => (own, 1.0),
            None => (
                self.quick((page, max_k), octave(ppi))?,
                f64::from(max_k).powi(2),
            ),
        };
        (estimate.cell > 0.0).then_some((estimate.fixed.max(0.0), estimate.cell * scale))
    }

    /// Whether a `Whole` pass at a need of `region` goes screen first: the margin costs
    /// more than its strips' calls, ĉ · (A_need − A_vis) / 512² > s · f̂, A_need the need's
    /// box, A_vis that of the cells meeting the visible region, s the margin's strips.
    pub(crate) fn screen_first(
        &self,
        rule: CallRule,
        pass: Pass,
        region: Region,
        visible: Region,
        raster: (u32, u32),
    ) -> bool {
        if !matches!(
            self.mark(rule, pass, visible, raster),
            Some((CallMark::Whole, _))
        ) {
            return false;
        }
        let Some((fixed, cell)) = self.split(rule, pass) else {
            return false;
        };
        let (Ok(need), Ok(screen)) = (tile_cells(region, raster), tile_cells(visible, raster))
        else {
            return false;
        };
        let Some(box_) = bounds(&screen) else {
            return false;
        };
        let s = strips(&need, box_).len();
        let margin = cells_area(&need, raster) as f64 - cells_area(&screen, raster) as f64;
        s > 0 && cell * margin / UNIT > s as f64 * fixed
    }

    /// Sets a page's estimate at a pass kind and the ppi's octave: a
    /// sound one, ĉ⁺ = ĉ, its base the largest, so that no pair of a stub's calls replaces it.
    #[cfg(test)]
    pub(crate) fn set_estimate(&mut self, (page, max_k, ppi): Pass, fixed: f64, cell: f64) {
        let key = (page, max_k, octave(ppi));
        self.taught.remove(&key);
        self.estimates.insert(
            key,
            Estimate {
                page,
                max_k,
                octave: octave(ppi),
                ppi,
                mark: CallMark::Whole,
                fixed,
                cell,
                cell_above: cell,
                once: 0.0,
                base: u64::MAX,
                sound: true,
                strips: false,
            },
        );
    }

    /// Records a finished call of `pass` (the pixels it asked, its time to View), under any call
    /// rule, `probe` when it was the probe's step. The probe's third makes the
    /// estimate from the second and itself where the octave has none. The smallest and the
    /// largest call of the ppi but its first, once a pair, make it where the octave has none or
    /// its base is no larger than theirs. A probe's call like any other ([`Marks::alike`]) is no
    /// step, and counts for that pair though the first of its ppi; the same call outside a probe,
    /// under carried numbers, does not. An estimate's choice is taken at `visible` and `raster`.
    /// A call that went `in_strips` counts as one of its strips: its area by their number, its
    /// time with their mean one in place of the engine's.
    pub(crate) fn record(
        &mut self,
        (page, max_k, ppi): Pass,
        call: Probed,
        in_strips: Option<InStrips>,
        probe: bool,
        visible: Region,
        raster: (u32, u32),
    ) {
        let key = (page, max_k, octave(ppi));
        let call = in_strips.map_or(call, |(strips, engine)| {
            let area = call.0 / strips.count.max(1) as u64;
            (area, call.1.saturating_sub(engine) + strips.each)
        });
        let estimate = |first: Duration, small: Probed, large: Probed, sound: bool| {
            let (fixed, cell) = judge(small, large);
            let base = large.0.saturating_sub(small.0);
            let noise = NOISE * large.1.as_secs_f64() * UNIT / base.max(1) as f64;
            Estimate {
                page,
                max_k,
                octave: octave(ppi),
                ppi,
                mark: choose(fixed, cell, visible, raster),
                fixed,
                cell,
                cell_above: cell.max(0.0) + noise,
                once: first.as_secs_f64() - small.1.as_secs_f64(),
                base,
                sound,
                strips: false,
            }
        };
        let alike = probe && self.alike((page, max_k, ppi));
        let taught = self.taught.entry(key).or_default();
        taught.strips |= in_strips.is_some();
        let warm = taught.count(ppi, call, alike);
        if probe && !alike && !self.estimates.contains_key(&key) {
            taught.probe.push(Step { ppi, warm, call });
            if let [first, second, third] = taught.probe[..] {
                let sound = second.warm
                    && third.warm
                    && second.ppi == third.ppi
                    && pair(second.call.0, third.call.0);
                let made = estimate(first.call.1, second.call, third.call, sound);
                self.estimates.insert(key, made);
            }
        }
        if let Some(Calls {
            first,
            ends: Some((small, large)),
            ..
        }) = taught.calls
            && pair(small.0, large.0)
            && self
                .estimates
                .get(&key)
                .is_none_or(|stands| large.0 - small.0 >= stands.base)
        {
            let made = estimate(first, small, large, true);
            self.estimates.insert(key, made);
        }
        if let Some(estimate) = self.estimates.get_mut(&key) {
            estimate.strips = taught.strips;
            taught.probe.clear();
        }
    }

    /// Every estimate, by page, pass kind and octave.
    pub(crate) fn estimates(&self) -> Vec<Estimate> {
        let mut all: Vec<Estimate> = self.estimates.values().copied().collect();
        all.sort_by_key(|e| (e.page, e.max_k, e.octave));
        all
    }
}

/// The estimates of two calls, a probe's second and third or a pair's smaller and larger:
/// t = f + ĉ · A / 512², so
/// ĉ = (t2 − t1) · 512² / (A2 − A1) and f̂ = t1 − ĉ · A1 / 512². A later call no larger than
/// the earlier gives ĉ 0 (`Whole`).
pub(crate) fn judge((a1, t1): Probed, (a2, t2): Probed) -> (f64, f64) {
    let (t1, t2) = (t1.as_secs_f64(), t2.as_secs_f64());
    let cell = if a2 > a1 {
        (t2 - t1) * UNIT / (a2 - a1) as f64
    } else {
        0.0
    };
    (t1 - cell * a1 as f64 / UNIT, cell)
}

/// The choice at a need: for each side b of 256, 512 and 1024, the n_b blocks meeting the
/// `visible` region, their area A_b clipped to the `raster`, T_b = n_b · f̂ + ĉ · A_b / 512²;
/// one call T_W = f̂ + ĉ · A_W / 512², A_W the bounding box of the cells meeting it; the
/// smallest side with T_b ≤ 1.25 × the least of the four, else `Whole`. f̂ below 0 counts as 0;
/// ĉ ≤ 0 is `Whole`.
pub(crate) fn choose(fixed: f64, cell: f64, visible: Region, raster: (u32, u32)) -> CallMark {
    if cell.is_nan() || cell <= 0.0 {
        return CallMark::Whole;
    }
    let Ok(cells) = tile_cells(visible, raster) else {
        return CallMark::Whole;
    };
    let fixed = fixed.max(0.0);
    let time = |calls: usize, area: u64| calls as f64 * fixed + cell * area as f64 / UNIT;
    let one = time(1, cells_area(&cells, raster));
    let sides = SIDES.map(|side| {
        let groups = blocks(&cells, visible, side);
        let area: u64 = groups
            .iter()
            .map(|group| {
                group
                    .first()
                    .map_or(0, |cell| block_area(*cell, side, raster))
            })
            .sum();
        (side, time(groups.len(), area))
    });
    let fastest = sides.iter().map(|(_, t)| *t).fold(one, f64::min);
    sides
        .iter()
        .find(|(_, t)| *t <= WITHIN * fastest)
        .map_or(CallMark::Whole, |(side, _)| CallMark::Blocks(*side))
}

/// Whether a k 1 pass's first call goes whole: `areas`, the pixels of its
/// box and of its first block of 512, and the numbers (f, c), own or carried. The block takes
/// t = f + c · A_block / 512², one call brings the first picture later by
/// c · (A_call − A_block) / 512², and may by `late` where the block keeps the first picture's
/// budget, else by twice t: there each further call would pay f again.
fn one_call((fixed, cell): (f64, f64), areas: (u64, u64), late: f64) -> bool {
    let (call, block) = (areas.0 as f64 / UNIT, areas.1 as f64 / UNIT);
    let first = fixed + cell * block;
    let bound = if first <= FIRST {
        late
    } else {
        LATE_TIMES * first
    };
    cell * (call - block) <= bound
}

/// The numbers (f′, c′) of a page's measured octave carried to a view at `ppi`, where
/// they make it `Whole` at the need. Below the ppi an estimate is taken unscaled, f′
/// for a lower bound and c′ for an upper one: deeper, a pixel covers less of the page, and the
/// work outside the region is taken not to shrink.
/// From above, a pixel covers s = (q / p)² times the
/// page's area, q the estimate's ppi and p the view's, so c grows and f falls at most s times:
/// f′ = max(f̂, 0) / s, c′ = ĉ⁺ · s. `None`, the probe: f′ under 0.05 s, or blocks chosen, never
/// carried (on a page whose f grows with depth each would cost a whole call), but for a side of
/// which one block holds every visible cell.
fn carry(source: &Estimate, ppi: u32, visible: Region, raster: (u32, u32)) -> Option<(f64, f64)> {
    let s = (f64::from(source.ppi) / f64::from(ppi.max(1)))
        .max(1.0)
        .powi(2);
    let (fixed, cell) = (source.fixed.max(0.0) / s, source.cell_above * s);
    if fixed < CARRY_FIXED {
        return None;
    }
    let whole = match choose(fixed, cell, visible, raster) {
        CallMark::Whole => true,
        CallMark::Blocks(side) => {
            tile_cells(visible, raster).is_ok_and(|cells| blocks(&cells, visible, side).len() <= 1)
        }
    };
    whole.then_some((fixed, cell))
}

/// The bounds of cells: the least column and row, the largest column and row.
fn bounds(cells: &[(u32, u32)]) -> Option<(u32, u32, u32, u32)> {
    let (first, rest) = cells.split_first()?;
    Some(rest.iter().fold(
        (first.0, first.1, first.0, first.1),
        |(c0, r0, c1, r1), &(c, r)| (c0.min(c), r0.min(r), c1.max(c), r1.max(r)),
    ))
}

/// `cells` outside a box of cells in up to four strips, in turn: above, below (across), then
/// left and right (between them); the empty ones left out.
fn strips(cells: &[(u32, u32)], (c0, r0, c1, r1): (u32, u32, u32, u32)) -> Vec<Vec<(u32, u32)>> {
    let mut parts: [Vec<(u32, u32)>; 4] = Default::default();
    for &(c, r) in cells {
        let part = if r < r0 {
            0
        } else if r > r1 {
            1
        } else if c < c0 {
            2
        } else if c > c1 {
            3
        } else {
            continue;
        };
        if let Some(part) = parts.get_mut(part) {
            part.push((c, r));
        }
    }
    parts.into_iter().filter(|part| !part.is_empty()).collect()
}

/// A call's found cells left out: when the cells of the `candidate`'s box it does not
/// ask fill one rectangle H, the box's strips around H, if the area no longer drawn again costs
/// more than the calls added, ĉ · (A_box − Σ A_strip) / 512² > (s − 1) · f̂; the first of them,
/// those meeting the visible region first, the nearest its center first.
fn gap_strip(
    candidate: &[(u32, u32)],
    visible: Region,
    raster: (u32, u32),
    fixed: f64,
    cell: f64,
) -> Option<Vec<(u32, u32)>> {
    let (c0, r0, c1, r1) = bounds(candidate)?;
    let asked: std::collections::HashSet<(u32, u32)> = candidate.iter().copied().collect();
    let box_: Vec<(u32, u32)> = (r0..=r1)
        .flat_map(|r| (c0..=c1).map(move |c| (c, r)))
        .collect();
    let hole: Vec<(u32, u32)> = box_
        .iter()
        .filter(|c| !asked.contains(c))
        .copied()
        .collect();
    let (h0, g0, h1, g1) = bounds(&hole)?;
    if ((h1 - h0 + 1) * (g1 - g0 + 1)) as usize != hole.len() {
        return None;
    }
    let mut parts = strips(candidate, (h0, g0, h1, g1));
    let drawn: u64 = parts.iter().map(|part| cells_area(part, raster)).sum();
    let saved = cells_area(&box_, raster).saturating_sub(drawn) as f64;
    if cell * saved / UNIT <= (parts.len() as f64 - 1.0) * fixed {
        return None;
    }
    let screen = tile_cells(visible, raster).unwrap_or_default();
    let center = (
        f64::from(visible.x) + f64::from(visible.width) / 2.0,
        f64::from(visible.y) + f64::from(visible.height) / 2.0,
    );
    let distance = |part: &Vec<(u32, u32)>| {
        let (a, b, c, d) = bounds(part).unwrap_or_default();
        let low = tile_region(a, b, raster);
        let high = tile_region(c, d, raster);
        let along =
            |p: f64, from: u32, to: u32| (f64::from(from) - p).max(p - f64::from(to)).max(0.0);
        let dx = along(center.0, low.x, high.x + high.width);
        let dy = along(center.1, low.y, high.y + high.height);
        dx * dx + dy * dy
    };
    parts.sort_by(|a, b| {
        let meets = |part: &Vec<(u32, u32)>| !part.iter().any(|c| screen.contains(c));
        meets(a)
            .cmp(&meets(b))
            .then(distance(a).total_cmp(&distance(b)))
    });
    parts.into_iter().next()
}

/// The pixels of the block of `side` holding `cell`, clipped to the raster.
fn block_area((column, row): (u32, u32), side: u32, raster: (u32, u32)) -> u64 {
    let per = (side / TILE_SIDE).max(1);
    let (x, y) = (column / per * side, row / per * side);
    u64::from(side.min(raster.0.saturating_sub(x)))
        * u64::from(side.min(raster.1.saturating_sub(y)))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use ifpdf_view_drawing::work::Strips;
    use ifpdf_view_drawing::{ROUGH_K, Region, cells_area, tile_cells};

    use super::{CallMark, CallRule, MarkBy, Marks, Next, Pass, choose};

    const RULE: CallRule = CallRule::Measured;

    /// The probe's cold first call: a once-per-document cost over a warm call's t1.
    const T0: f64 = 50.0;

    /// The pixels of `n` cells of 512 × 512.
    const fn units(n: u64) -> u64 {
        n * 512 * 512
    }

    /// A raster of 20000 × 20000 and a window of 3456 × 2160 at its origin.
    const RASTER: (u32, u32) = (20000, 20000);
    const WINDOW: Region = Region {
        x: 0,
        y: 0,
        width: 3456,
        height: 2160,
    };

    /// The 256 cells of `columns` × `rows` cells of 512 at the raster's origin.
    fn cells_of_512(columns: u32, rows: u32) -> Vec<(u32, u32)> {
        (0..2 * rows)
            .flat_map(|row| (0..2 * columns).map(move |column| (column, row)))
            .collect()
    }

    /// A quick probe at 300 ppi on page 1, over 8 missing blocks of 512 under the window: its
    /// three calls asked through `next`, recorded with the areas of whole 512 cells (1, 1, then
    /// the other 6), and the marks after. The first takes [`T0`], the second t1, the third t2.
    fn probed(t1: f64, t2: f64) -> Marks {
        let mut marks = Marks::default();
        let mut missing = cells_of_512(4, 2);
        for (blocks, time) in [(1, T0), (1, t1), (6, t2)] {
            let next = marks.next(
                RULE,
                (1, 1, 300),
                &missing,
                WINDOW,
                WINDOW,
                RASTER,
                false,
                false,
            );
            assert!(next.probe, "a probe's step");
            assert_eq!(next.cells.len(), 4 * blocks, "{blocks} blocks of 512");
            missing.retain(|cell| !next.cells.contains(cell));
            marks.record(
                (1, 1, 300),
                (units(blocks as u64), Duration::from_secs_f64(time)),
                None,
                true,
                WINDOW,
                RASTER,
            );
        }
        marks
    }

    fn mark(marks: &Marks, max_k: u8, ppi: u32) -> Option<CallMark> {
        let mark = marks.mark(RULE, (1, max_k, ppi), WINDOW, RASTER);
        mark.map(|(mark, _)| mark)
    }

    /// each pass's `max_k` keeps its own estimate, so a 4 × 4 pass's
    /// sizes no 2 × 2 pass; a k 1 pass that chose `Whole` makes the pass at 2 `Whole`, as at 4.
    #[test]
    fn each_max_k_keeps_its_estimate() {
        let mut marks = Marks::default();
        marks.set_estimate((1, 4, 300), 1.0, 1.0);
        assert!(mark(&marks, 4, 300).is_some());
        assert_eq!(
            mark(&marks, 2, 300),
            None,
            "the 4 × 4 estimate is not the 2 × 2 one"
        );
        let heavy = probed(1.0, 1.2);
        assert_eq!(mark(&heavy, 1, 300), Some(CallMark::Whole));
        assert_eq!(mark(&heavy, 2, 300), Some(CallMark::Whole));
        assert_eq!(mark(&heavy, 4, 300), Some(CallMark::Whole));
    }

    /// a pass above k 1 with no estimate of its own is split by the k 1 pass's ĉ × k²,
    /// one with its own by that as it is. Over 6 units of margin in 2 strips, f̂ = 1 s: screen
    /// first above ĉ = 1/3 s.
    #[test]
    fn the_quick_cost_is_scaled_by_k_squared() {
        let region = Region {
            width: WINDOW.width + 256,
            height: WINDOW.height + 256,
            ..WINDOW
        };
        let screen_first = |marks: &Marks, max_k: u8| {
            marks.screen_first(RULE, (1, max_k, 300), region, WINDOW, RASTER)
        };
        let mut marks = Marks::default();
        marks.set_estimate((1, 1, 300), 1.0, 0.1);
        assert!(!screen_first(&marks, 1), "the k 1 pass");
        assert!(screen_first(&marks, 2), "ĉ × 4");
        marks.set_estimate((1, 2, 300), 1.0, 0.1);
        assert!(!screen_first(&marks, 2), "its own ĉ");
    }



    #[test]
    fn the_split_rule() {
        // A request over the whole raster is one call.
        let marks = Marks::default();
        let all = cells_of_512(1, 1);
        let next = marks.next(RULE, (1, 1, 300), &all, WINDOW, WINDOW, RASTER, true, false);
        assert_eq!(next.cells, all);

        let heavy = probed(1.0, 1.2);
        assert_eq!(mark(&heavy, 1, 300), Some(CallMark::Whole), "f̂ = 0.96 t1");
        let rest = cells_of_512(3, 3);
        let next = heavy.next(
            RULE,
            (1, 1, 300),
            &rest,
            WINDOW,
            WINDOW,
            RASTER,
            false,
            false,
        );
        assert_eq!(next.cells.len(), rest.len(), "one call");
        let light = probed(1.0, 6.0);
        assert_eq!(mark(&light, 1, 300), Some(CallMark::Blocks(256)), "f̂ = 0");
        let next = light.next(
            RULE,
            (1, 1, 300),
            &rest,
            WINDOW,
            WINDOW,
            RASTER,
            false,
            false,
        );
        assert_eq!(next.cells.len(), 1, "one cell of 256");
        let once = light.estimates()[0].once;
        assert!((once - (T0 - 1.0)).abs() < 1e-9, "the once cost t0 − t1");
        let even = probed(1.0, 3.5);
        assert_eq!(mark(&even, 1, 300), Some(CallMark::Whole), "ĉ = f̂ = t1 / 2");

        // Too few blocks for a probe: one call, the estimate unset.
        let mut few = Marks::default();
        let four = cells_of_512(2, 2);
        let next = few.next(
            RULE,
            (1, 1, 300),
            &four,
            WINDOW,
            WINDOW,
            RASTER,
            false,
            false,
        );
        assert_eq!((next.cells.len(), next.probe), (16, false));
        few.record(
            (1, 1, 300),
            (units(4), Duration::from_secs(1)),
            None,
            false,
            WINDOW,
            RASTER,
        );
        few.record(
            (1, 1, 300),
            (units(4), Duration::from_secs(1)),
            None,
            false,
            WINDOW,
            RASTER,
        );
        assert_eq!(mark(&few, 1, 300), None, "4 blocks leave it unset");

        // A full pass where the quick pass is `Whole`: one call, no probe.
        assert_eq!(mark(&heavy, 4, 300), Some(CallMark::Whole));
        let next = heavy.next(
            RULE,
            (1, 4, 300),
            &rest,
            WINDOW,
            WINDOW,
            RASTER,
            false,
            false,
        );
        assert_eq!((next.cells.len(), next.probe), (rest.len(), false));

        // After the light quick probe, a full pass of 12 missing blocks (of 256, its side):
        // one block, one block, then 4; then its own estimate.
        let mut full = light.clone();
        let mut missing: Vec<(u32, u32)> = (0..12).map(|column| (column, 0)).collect();
        for (count, time) in [(1, 30.0), (1, 2.0), (4, 5.0)] {
            assert_eq!(mark(&full, 4, 300), None, "the full pass unprobed");
            let next = full.next(
                RULE,
                (1, 4, 300),
                &missing,
                WINDOW,
                WINDOW,
                RASTER,
                false,
                false,
            );
            assert!(next.probe);
            assert_eq!(next.cells.len(), count, "the full probe's calls");
            missing.retain(|cell| !next.cells.contains(cell));
            let area = next.cells.len() as u64 * 256 * 256;
            full.record(
                (1, 4, 300),
                (area, Duration::from_secs_f64(time)),
                None,
                next.probe,
                WINDOW,
                RASTER,
            );
        }
        assert!(mark(&full, 4, 300).is_some(), "the full pass estimated");

        // An estimate of 300 ppi decides 400 ppi (one octave), not 600 ppi.
        assert_eq!(mark(&light, 1, 400), Some(CallMark::Blocks(256)));
        assert_eq!(mark(&light, 1, 600), None);
    }

    /// A need of a visible region at (x, x) of a 60000 × 60000 raster, with its margin of 256:
    /// the page's passes at it, their calls by `next` and their times by hand.
    struct Place {
        visible: Region,
        region: Region,
        cells: Vec<(u32, u32)>,
    }

    const DEEP: (u32, u32) = (60000, 60000);

    impl Place {
        fn at(x: u32, (width, height): (u32, u32)) -> Place {
            Place::of(Region {
                x,
                y: x,
                width,
                height,
            })
        }

        fn of(visible: Region) -> Place {
            let x = visible.x.saturating_sub(256);
            let y = visible.y.saturating_sub(256);
            let region = Region {
                x,
                y,
                width: visible.x + visible.width + 256 - x,
                height: visible.y + visible.height + 256 - y,
            };
            Place {
                visible,
                region,
                cells: tile_cells(region, DEEP).unwrap(),
            }
        }

        fn mark(&self, marks: &Marks, pass: Pass) -> Option<(CallMark, MarkBy)> {
            marks.mark(RULE, pass, self.visible, DEEP)
        }

        /// The pass's first call over its `missing` cells, or, `called`, a later one.
        fn next(&self, marks: &Marks, pass: Pass, missing: &[(u32, u32)], called: bool) -> Next {
            let (region, visible) = (self.region, self.visible);
            marks.next(RULE, pass, missing, region, visible, DEEP, false, called)
        }

        /// Records a call of `area` units that took `ms`, no probe's step.
        fn record(&self, marks: &mut Marks, pass: Pass, area: f64, ms: f64) {
            self.call(marks, pass, area, ms, false);
        }

        fn call(&self, marks: &mut Marks, pass: Pass, area: f64, ms: f64, probe: bool) {
            let call = (
                (area * 512.0 * 512.0) as u64,
                Duration::from_secs_f64(ms / 1000.0),
            );
            marks.record(pass, call, None, probe, self.visible, DEEP);
        }

        /// The sizes in cells of a pass's calls until nothing misses, at most `most` of them,
        /// each recorded with `ms`; and whether any was a step of the probe.
        fn calls(&self, marks: &mut Marks, pass: Pass, most: usize, ms: f64) -> (Vec<usize>, bool) {
            let mut missing = self.cells.clone();
            let (mut sizes, mut probe) = (Vec::new(), false);
            while !missing.is_empty() && sizes.len() < most {
                let next = self.next(marks, pass, &missing, !sizes.is_empty());
                sizes.push(next.cells.len());
                probe |= next.probe;
                missing.retain(|cell| !next.cells.contains(cell));
                let area = cells_area(&next.cells, DEEP) as f64 / (512.0 * 512.0);
                self.call(marks, pass, area, ms, next.probe);
            }
            (sizes, probe)
        }
    }



    const SMALL: (u32, u32) = (998, 929);
    const LARGE: (u32, u32) = (3456, 2160);

    /// after a pan the first call holds a visible cell, though the block nearest the center
    /// among those that touch the window misses cells of the margin alone. Defect: the window waits
    /// for the second call to show anything sharp.
    #[test]
    fn a_block_with_a_visible_cell_goes_first() {
        // Cells of 256: columns 16 to 20, rows 16 to 23.
        let visible = Region {
            x: 4096,
            y: 4096,
            width: 1280,
            height: 2048,
        };
        let region = Region {
            width: 1536,
            height: 2304,
            ..visible
        };
        let margin = (16..=24).map(|row| (21, row));
        let uncovered = (16..=20).map(|column| (column, 23));
        let missing: Vec<_> = margin.chain(uncovered).collect();
        let seen = tile_cells(visible, RASTER).unwrap();
        for (rule, probe) in [(CallRule::Blocks(512), false), (RULE, true)] {
            let marks = Marks::default();
            let next = marks.next(
                rule,
                (1, 1, 300),
                &missing,
                region,
                visible,
                RASTER,
                false,
                false,
            );
            assert_eq!(next.probe, probe, "{rule:?}");
            assert!(
                next.cells.iter().any(|cell| seen.contains(cell)),
                "{rule:?}: {:?}",
                next.cells
            );
        }
    }

    /// a block, then the rest of 36 units in four strips. One strip is 9 units in
    /// 481 − 460 + 340 = 361 ms: ĉ = (361 − 41) / (9 − 1) = 40 ms, f̂ = 41 − 40 = 1 ms. Defects:
    /// the whole area with a strip's time, a third of the true ĉ, so the margin goes with the
    /// screen; single blocks by the low f̂ after the first strips, several times slower.
    #[test]
    fn a_strip_teaches_as_a_call_of_its_area() {
        let ms = Duration::from_millis;
        let pass = (1, 1, 300);
        let mut marks = Marks::default();
        let mut call = |area: u64, took: u64, strips| {
            marks.record(pass, (units(area), ms(took)), strips, false, WINDOW, RASTER);
        };
        call(1, 700, None);
        call(1, 41, None);
        let strips = Strips {
            count: 4,
            each: ms(340),
        };
        call(36, 481, Some((strips, ms(460))));
        let [made] = marks.estimates()[..] else {
            panic!("one estimate: {:?}", marks.estimates());
        };
        assert!((made.cell - 0.040).abs() < 1e-9, "ĉ {}", made.cell);
        assert!((made.fixed - 0.001).abs() < 1e-9, "f̂ {}", made.fixed);
        let blocks = choose(made.fixed, made.cell, WINDOW, RASTER);
        assert_eq!(blocks, CallMark::Blocks(256), "by the numbers alone");
        assert_eq!(mark(&marks, 1, 300), Some(CallMark::Whole), "k 1");
        assert_eq!(mark(&marks, 2, 300), Some(CallMark::Whole), "k 2");
    }

    /// on a page with a finished k 1 call a rough pass asks one block of 512, then
    /// the rest, and the two make its estimate: 1 unit in 30 ms, 11.25 in 235: ĉ 20 ms, f̂ 10 ms.
    /// Two blocks as before for an exact pass and for a page with no k 1 call; a block again for
    /// each need after one left. Defects, every picture right: a second block back, so the first
    /// zoom of a page fills the window later; an estimate from a block that prepared the page; a
    /// window waiting whole after pans; a carried octave's calls making numbers of its own.
    #[test]
    fn one_rough_block_goes_before_the_rest() {
        let place = Place::at(3000, SMALL);
        let all = place.cells.len();
        let known = |known: bool| {
            let mut marks = Marks::default();
            if known {
                place.record(&mut marks, (1, 1, 36), 3.0, 400.0);
            }
            marks
        };
        let sizes =
            |marks: &Marks, max_k: u8| place.calls(&mut marks.clone(), (1, max_k, 300), 9, 1.0).0;
        assert_eq!(sizes(&known(true), ROUGH_K), [4, all - 4], "rough, known");
        let two = [4, 4, all - 8];
        assert_eq!(sizes(&known(true), 1), two, "exact");
        assert_eq!(sizes(&known(false), ROUGH_K), two, "rough, not known");

        let pass = (1, ROUGH_K, 300);
        let mut marks = known(true);
        for left in 1..=3 {
            place.call(&mut marks, pass, 1.0, 30.0, true);
            let next = place.next(&marks, pass, &place.cells, false);
            assert_eq!(next.cells.len(), 4, "a block first after {left} left");
        }
        place.call(&mut marks, pass, 11.25, 235.0, true);
        let [made] = marks.estimates()[..] else {
            panic!("one estimate: {:?}", marks.estimates());
        };
        assert!((made.cell - 0.020).abs() < 1e-9, "ĉ {}", made.cell);
        assert!((made.fixed - 0.010).abs() < 1e-9, "f̂ {}", made.fixed);
        assert!(made.sound, "carried to other octaves");

        let mut marks = known(true);
        place.record(&mut marks, pass, 1.0, 30.0);
        place.record(&mut marks, pass, 11.25, 235.0);
        assert_eq!(
            marks.estimates(),
            [],
            "no probe's: a carried octave's calls"
        );
    }

    /// what calls other than the probe's teach, and what they may not.
    /// Areas in units of 512 × 512, times in ms.
    #[test]
    fn every_call_teaches() {
        let place = Place::at(3000, SMALL);
        // A heavy page of shadings, most of a call's cost the same whatever its size, at 4608 ppi
        // under fixed sizes: the first apart, 1953 at 0.25 against 1940 at 4.
        let pass = (1, 1, 4608);
        let mut marks = Marks::default();
        for (area, ms) in [(0.25, 2839.0), (0.25, 1953.0), (4.0, 1940.0), (3.0, 1999.0)] {
            place.record(&mut marks, pass, area, ms);
        }
        let whole = Some((CallMark::Whole, MarkBy::Own));
        assert_eq!(place.mark(&marks, pass), whole, "a flat page");
        let next = place.next(&marks, pass, &place.cells, false);
        assert_eq!(
            next.cells.len(),
            49,
            "the next call asks every missing cell"
        );

        // A light page: ĉ = (49 − 12) / 3 = 12.3, f̂ < 0; with the first call's 903 ms at 0.25
        // against 49 at 4 it would be flat.
        let pass = (1, 1, 300);
        let mut marks = Marks::default();
        for (area, ms) in [(0.25, 903.0), (1.0, 12.0), (4.0, 49.0)] {
            place.record(&mut marks, pass, area, ms);
        }
        let mark = place.mark(&marks, pass);
        assert_eq!(mark, Some((CallMark::Blocks(256), MarkBy::Own)), "light");

        // The same page at two ppis of the octave: 949 ms is the first call at 400.
        let mut marks = Marks::default();
        place.record(&mut marks, pass, 0.25, 3.0);
        place.record(&mut marks, pass, 1.0, 12.0);
        place.record(&mut marks, (1, 1, 400), 4.0, 949.0);
        assert_eq!(marks.estimates(), [], "no pair over two ppis");
        // 0.25 and 1, fourfold but 0.75 more; 2 and 3.5, 1.5 more but not twofold.
        for (small, large) in [(0.25, 1.0), (2.0, 3.5)] {
            let mut marks = Marks::default();
            for area in [small, small, large] {
                place.record(&mut marks, pass, area, 12.0);
            }
            assert_eq!(marks.estimates(), [], "no pair: {small} and {large}");
        }

        // Blocks of 512 at the raster's origin by the probe (f̂ 5, ĉ 50 ms, its base 10 units);
        // then at another ppi a dense cell beside four blank ones, a pair of base 3.
        let origin = Place::at(0, LARGE);
        let mut marks = Marks::default();
        for (area, ms) in [(1.0, 55.0), (1.0, 55.0), (11.0, 555.0)] {
            origin.call(&mut marks, pass, area, ms, true);
        }
        let blocks = Some((CallMark::Blocks(512), MarkBy::Own));
        assert_eq!(origin.mark(&marks, pass), blocks, "by blocks of 512");
        let stands = marks.estimates();
        for (area, ms) in [(1.0, 105.0), (1.0, 105.0), (4.0, 13.0)] {
            origin.record(&mut marks, (1, 1, 400), area, ms);
        }
        assert_eq!(marks.estimates(), stands, "the probe's estimate stands");
        // At a third ppi a flat pair of base 11 replaces it.
        for (area, ms) in [(1.0, 2000.0), (1.0, 2000.0), (12.0, 2010.0)] {
            origin.record(&mut marks, (1, 1, 450), area, ms);
        }
        assert_eq!(origin.mark(&marks, pass), whole, "a larger base replaces");
    }

    /// the next call of a pass at an octave with no estimate of its
    /// own, each cell one branch; (f̂, ĉ⁺) in ms at their ppi, the view at (3000, 3000).
    #[test]
    fn the_carry() {
        let small = Place::at(3000, SMALL);
        let large = Place::at(3000, LARGE);
        let measured = |estimates: &[(u32, f64, f64)]| {
            let mut marks = Marks::default();
            for &(ppi, fixed, cell) in estimates {
                marks.set_estimate((1, 1, ppi), fixed / 1000.0, cell / 1000.0);
            }
            marks
        };
        let quick = |ppi: u32| (1, 1, ppi);
        // One call for the need, no step of the probe.
        let one = |place: &Place, marks: &Marks, ppi: u32, what: &str| {
            let calls = place.calls(&mut marks.clone(), quick(ppi), 9, 1.0);
            assert_eq!(calls, (vec![place.cells.len()], false), "{what}");
        };
        // A block of 512 and all the rest, in one call.
        let two = |place: &Place, marks: &Marks, ppi: u32, what: &str| {
            let mut marks = marks.clone();
            let calls = place.calls(&mut marks, quick(ppi), 9, 1.0);
            assert_eq!(calls, (vec![4, place.cells.len() - 4], false), "{what}");
            marks
        };
        // Today's probe: a block of 512, another, then the rest.
        let probe = |place: &Place, marks: &Marks, ppi: u32, what: &str| {
            assert_eq!(place.mark(marks, quick(ppi)), None, "{what}");
            let (sizes, probe) = place.calls(&mut marks.clone(), quick(ppi), 2, 1.0);
            assert!(probe && sizes == [4, 4], "{what}: {sizes:?}");
        };

        // 227 → 4608, the numbers of a heavy page of shadings, most of a call's cost the same
        // whatever its size: later by at most 13.5 · 11.25 = 152 ms, at 3456 × 2160 by
        // 13.5 · 50 = 675, against 200.
        let marks = measured(&[(227, 80.8, 13.5)]);
        let carried = Some((CallMark::Whole, MarkBy::Carried));
        assert_eq!(small.mark(&marks, quick(4608)), carried);
        one(&small, &marks, 4608, "227 → 4608");
        let mut marks = two(&large, &marks, 4608, "227 → 4608, a large view");
        // The quick pass left no pair; the sharp pass is one call still, the bound not its own.
        assert_eq!(large.mark(&marks, (1, 4, 4608)), carried);
        let sharp = large.calls(&mut marks, (1, 4, 4608), 9, 1.0);
        assert_eq!(sharp, (vec![204], false), "the pass at 4");
        // The bound is each pass's, not the octave's: a block again at 5000.
        let next = large.next(&marks, quick(5000), &large.cells, false);
        assert_eq!(next.cells.len(), 4, "another ppi of the octave");

        // 4608 → 1152, s 16: f′ 122, c′ 313.6; 313.6 · 11.25 = 3.5 s.
        let deep = (4608, 1946.0, 19.6);
        two(&small, &measured(&[deep]), 1152, "4608 alone → 1152");
        // The nearest below first: 227's numbers, unscaled.
        let both = measured(&[(227, 80.8, 13.5), deep]);
        one(&small, &both, 1152, "227 and 4608 → 1152");
        // f′ 400 / 16 = 25 ms, under the floor.
        probe(&small, &measured(&[(4608, 400.0, 1.0)]), 1152, "f′ scaled");
        // The octave's own k 1 estimate, light, leaves nothing to carry to its pass at 4.
        let light = measured(&[(227, 80.8, 13.5), (4608, 0.0, 12.0)]);
        assert_eq!(small.mark(&light, (1, 4, 4608)), None, "own k 1, light");

        // 15 · 50 = 750 ms, within twice a block's 1965.
        let marks = measured(&[(4608, 1950.0, 15.0)]);
        one(&large, &marks, 9216, "4608 → 9216");

        // Blank paper and light pages, f′ under 50 ms.
        let marks = measured(&[(300, 10.0, 0.0)]);
        probe(&small, &marks, 1500, "blank paper");
        let marks = measured(&[(300, 121.0, 0.1), (600, -4.0, 13.0)]);
        probe(&small, &marks, 1500, "a late call, then a light octave");
        // `choose` says blocks of 256: not carried.
        let marks = measured(&[(300, 60.0, 1500.0)]);
        probe(&small, &marks, 1500, "blocks");

        // ĉ < 0 by noise: ĉ⁺ = 0.05 · 1940 / 11.25 = 8.6 ms; from 4608 c′ 138, 1.55 s late.
        let mut marks = Marks::default();
        for (area, ms) in [(0.25, 2839.0), (1.0, 1953.0), (12.25, 1940.0)] {
            small.record(&mut marks, quick(4608), area, ms);
        }
        two(&small, &marks, 1152, "a flat pair → 1152");

        // At the raster's origin one block of 1024 holds the view: `Whole`, not blocks.
        let marks = measured(&[(1152, 528.0, 6.8)]);
        let origin = Place::at(0, SMALL);
        one(&origin, &marks, 4608, "1152 → 4608 in one block");

        // A probe over two ppis, its second call the first at 400: `Whole` there, not elsewhere.
        let mut marks = Marks::default();
        for (ppi, area, ms) in [(300, 1.0, 12.0), (400, 1.0, 903.0), (400, 11.0, 135.0)] {
            small.call(&mut marks, quick(ppi), area, ms, true);
        }
        let own = Some((CallMark::Whole, MarkBy::Own));
        assert_eq!(small.mark(&marks, quick(300)), own, "its own octave");
        probe(&small, &marks, 1500, "a probe over two ppis");
        // An estimate of another page.
        let mut marks = Marks::default();
        marks.set_estimate((2, 1, 1152), 0.528, 0.0068);
        probe(&small, &marks, 4608, "another page");

        // The pass at 4 of this octave measured light: its blocks, and the quick pass probes.
        let mut marks = measured(&[(1152, 528.0, 6.8)]);
        marks.set_estimate((1, 4, 4608), 0.0, 0.05);
        let blocks = Some((CallMark::Blocks(256), MarkBy::Own));
        assert_eq!(small.mark(&marks, (1, 4, 4608)), blocks, "the pass at 4");
        let next = small.next(&marks, (1, 4, 4608), &small.cells, false);
        assert_eq!((next.cells.len(), next.probe), (1, false));
        probe(&small, &marks, 4608, "the pass at 4 voids the carry");
    }

    /// the calls in cells of a k 1 pass with nothing held at (3000,
    /// 3000), by the numbers of the records, f̂ and ĉ or ĉ⁺ in
    /// ms: one call, or a block of 512 and then the rest as before the rule. Then a pan's first
    /// block, one that shows something.
    #[test]
    fn one_call_or_a_block_first() {
        let large = Place::at(3000, LARGE);
        // The sheet, its estimate (ppi, f̂, ĉ), what the mark rests on, the pass's ppi and place,
        // its calls.
        let check =
            |sheet, (at, fixed, cell): (u32, f64, f64), by, ppi, place: &Place, calls: &[usize]| {
                let mut marks = Marks::default();
                marks.set_estimate((1, 1, at), fixed / 1000.0, cell / 1000.0);
                let mark = place.mark(&marks, (1, 1, ppi));
                assert_eq!(mark, Some((CallMark::Whole, by)), "{sheet}");
                let made = place.calls(&mut marks, (1, 1, ppi), 9, 1.0);
                assert_eq!(made, (calls.to_vec(), false), "{sheet}");
            };
        let (carried, own) = (MarkBy::Carried, MarkBy::Own);
        // A page of small text and hairlines: 6 · 50 = 300 ms, a block in 72.
        let numbers = (227, 66.0, 6.0);
        check(
            "small text and hairlines",
            numbers,
            carried,
            4608,
            &large,
            &[4, 200],
        );
        // Screen first: 4.8 · 36.5 = 175 ms against 100; then the margin's strips.
        let calls = [4, 146, 17, 17, 10, 10];
        check("screen-first", (4608, 4.3, 4.8), own, 4608, &large, &calls);
        // A heavy page of shadings, most of a call's cost the same whatever its size:
        // 9.7 · 50 = 485 ms, within twice a block's 395.
        check("shadings", (4608, 385.0, 9.7), own, 4608, &large, &[204]);
        // 2.4 · 50 = 120 ms against 100, a block in 70.
        let numbers = (1152, 67.4, 2.4);
        check("synthetic", numbers, own, 1152, &large, &[4, 200]);

        // The page of small text and hairlines, a pan by (400, 200): the last visible row is held,
        // and the block nearest the center misses cells of the margin alone.
        let view = |x, y| {
            let (width, height) = LARGE;
            Place::of(Region {
                x,
                y,
                width,
                height,
            })
        };
        let (held, view) = (view(3064, 3320), view(3464, 3520));
        let mut missing = view.cells.clone();
        missing.retain(|cell| !held.cells.contains(cell));
        let mut marks = Marks::default();
        marks.set_estimate((1, 1, 227), 0.066, 0.006);
        let first = view.next(&marks, (1, 1, 4608), &missing, false).cells;
        assert!(first.len() < missing.len(), "a block first");
        let screen = tile_cells(view.visible, DEEP).unwrap();
        assert!(first.iter().any(|cell| screen.contains(cell)), "{first:?}");
    }

    /// the choice, ĉ = 1 s, the visible region at the origin of a 20000 × 20000
    /// raster unless named.
    #[test]
    fn the_choice() {
        let window = |width, height| Region {
            x: 0,
            y: 0,
            width,
            height,
        };
        let big = window(3456, 2160);
        // 3456 × 2160: n = 126, 35, 12 blocks; A = 31.5, 35, 48 units of 512²; A_W = 31.5.
        assert_eq!(choose(0.0, 1.0, big, RASTER), CallMark::Blocks(256), "f̂ 0");
        // 0.03: T_256 = 3.78 + 31.5 = 35.28 ≤ 1.25 × T_W (31.53) = 39.41.
        assert_eq!(
            choose(0.03, 1.0, big, RASTER),
            CallMark::Blocks(256),
            "f̂ 0.03"
        );
        // 0.1: T_256 = 44.1 > 1.25 × 31.6 = 39.5; T_512 = 38.5.
        assert_eq!(
            choose(0.1, 1.0, big, RASTER),
            CallMark::Blocks(512),
            "f̂ 0.1"
        );
        // 0.3: T_512 = 45.5, T_1024 = 51.6, both > 1.25 × 31.8 = 39.75.
        assert_eq!(choose(0.3, 1.0, big, RASTER), CallMark::Whole, "f̂ 0.3");
        // 1600 × 1000: n = 28, 8, 2; A = 7, 8, 8; A_W = 7. 0.5: T_W 7.5, T_1024 9 ≤ 9.375,
        // T_512 12. 2: T_1024 12 > 1.25 × 9 = 11.25.
        let small = window(1600, 1000);
        assert_eq!(
            choose(0.5, 1.0, small, RASTER),
            CallMark::Blocks(1024),
            "f̂ 0.5"
        );
        assert_eq!(choose(2.0, 1.0, small, RASTER), CallMark::Whole, "f̂ 2");
        // f̂ −0.2 counts as 0; ĉ 0 is one call.
        assert_eq!(
            choose(-0.2, 1.0, big, RASTER),
            CallMark::Blocks(256),
            "f̂ < 0"
        );
        assert_eq!(choose(0.0, 0.0, big, RASTER), CallMark::Whole, "ĉ 0");
        // At (100, 100) on a raster of 3500 × 2200: 126, 35, 12 blocks still meet it, but
        // each side's area is the raster's, 3500 × 2200 = 29.37 units, and so is A_W. f̂ 0.3:
        // T_W = 29.67, T_1024 = 3.6 + 29.37 = 32.97 ≤ 37.09, T_512 = 39.87, T_256 = 67.17.
        // Unclipped, T_1024 = 51.6 > 1.25 × 31.8: one call.
        let inside = Region {
            x: 100,
            y: 100,
            width: 3456,
            height: 2160,
        };
        assert_eq!(
            choose(0.3, 1.0, inside, (3500, 2200)),
            CallMark::Blocks(1024),
            "the areas clipped to the raster"
        );
    }
}
