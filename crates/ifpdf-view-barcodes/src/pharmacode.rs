//! Pharmacode, one track: 2 to 16 bars of
//! one or two widths with no start or end, read on one line in its own direction alone, for the
//! other direction is the second reading of the same code ([`reversed`]). The widths, gaps and
//! weights are those of the maker's guide; the margins are ours.

use std::ops::RangeInclusive;

use crate::find::{EDGE, SURE};
use crate::{Bits, Code, look};

/// The values a code of 2 to 16 bars may have (PG, 4.1, 4.3, 4.9.2).
const VALUES: RangeInclusive<u32> = 3..=131_070;
/// Bars a code has (PG, 4.9.2: one bar "should never be used").
pub(crate) const BARS: RangeInclusive<usize> = 2..=16;
/// Millimeters: a thin bar, a thick bar and a gap, from the miniature's least to the standard's
/// most (PG, 1.2, 1.3).
pub(crate) const THIN: [f64; 2] = [0.3, 0.7];
pub(crate) const THICK: [f64; 2] = [0.9, 2.5];
pub(crate) const GAP: [f64; 2] = [0.55, 2.5];
/// The least thick bar over the most thin one: PG's 1.3 over 0.7.
const SPLIT: f64 = 1.8;
/// Bars all alike are thin under this width, thick from it, in millimeters.
const ALIKE: f64 = 0.8;
/// The widest bar of one kind over its narrowest.
const KIND: f64 = 1.2;
/// The widest gap over the narrowest: PG's gap before a supplementary code is 1.5 times the
/// others.
const GAPS: f64 = 1.6;
/// The light run before the first bar and after the last: millimeters, and widest gaps.
///
const MARGIN: f64 = 3.0;
const MARGIN_GAPS: f64 = 2.0;
/// The free zone PG asks on labels, in millimeters: with less
/// light than this a row of bars may go on beyond a code ([`Reading::beyond`]).
const FREE: f64 = 6.0;
/// Millimeters within which a bar of such a row ends with the code's own, up or down.
const LEVEL: f64 = 1.0;
/// Pixels within which it stands at one distance from the code on its lines.
pub(crate) const STEADY: i32 = 2;

/// A Pharmacode read on one line, in the line's own direction.
pub(crate) struct Reading {
    /// Its value from its first bar along the line, the highest position.
    pub text: String,
    /// From its first bar to the end of its last, as the edges count; at a side where it is cut,
    /// the end of the stretch.
    pub from: i32,
    pub to: i32,
    /// The thin bars' mean width as counted, or a third of the thick ones' where there is none; in
    /// pixels.
    pub module: f64,
    /// All bars alike, one of them within the paint's pixels of `ALIKE`.
    pub doubt: bool,
    /// A short run before or after it reaches a cut end of the stretch: a larger area may read it
    /// whole, and a shorter value would be read here.
    pub cut: bool,
    /// Before and after it, where the row of bars goes on: the pixels from its end to the near edge
    /// of each of the next two bars.
    pub beyond: [Option<[i32; 2]>; 2],
}

/// How the pixels of a line count: the engine paints every pixel
/// a shape touches, so a run of ink measures up to 2 pixels more than drawn and a light run as
/// much less.
#[derive(Clone, Copy)]
pub(crate) struct Paint {
    /// Pixels a millimeter.
    pub mm: f64,
    /// Pixels taken out of a run of ink and given to a light run; and the pixels within which a
    /// bound holds, each width allowed that much either way. One on a plate; a pixel and a half in
    /// the upright drawing of a turned candidate, whose stepped edges add more.
    pub gain: f64,
}

impl Paint {
    /// On a plate.
    pub(crate) fn plate(mm: f64) -> Paint {
        Paint { mm, gain: 1.0 }
    }




    pub(crate) fn upright(mm: f64) -> Paint {
        Paint { mm, gain: 1.5 }
    }
}

/// The runs of a stretch in the direction read.
struct Line<'a> {
    edges: &'a [i32],
    first_bar: usize,
    ink: bool,
    cut: [bool; 2],
    paint: Paint,
}

/// Where a code's light run stands at one side: the run, or the cut end of the stretch.
#[derive(Clone, Copy)]
enum Side {
    Margin(usize),
    Cut,
}

/// The Pharmacodes of a stretch in its own direction: `edges` its edges in that direction,
/// `first_bar` its first run that is a bar, `ink` whether the bars are the ink (not left open in
/// it), `cut` whether its first and its last end are cut (`Field::cut_ends`).
pub(crate) fn read(
    edges: &[i32],
    first_bar: usize,
    ink: bool,
    cut: [bool; 2],
    paint: Paint,
    out: &mut Vec<Reading>,
) {
    let line = Line {
        edges,
        first_bar,
        ink,
        cut,
        paint,
    };
    let runs = line.runs();
    if runs < 3 {
        return;
    }
    for at in 0..runs - 1 {
        if !line.is_bar(at) && line.wide(at) {
            line.walk(at + 1, Side::Margin(at), out);
        }
    }
    // A short run, or a bar, at a cut first end.
    if cut[0] {
        if !line.is_bar(0) && !line.wide(0) {
            line.walk(1, Side::Cut, out);
        } else if line.is_bar(0) && !line.wide(1) {
            line.walk(2, Side::Cut, out);
        }
    }
}

impl Line<'_> {
    fn runs(&self) -> usize {
        self.edges.len().saturating_sub(1)
    }

    fn is_bar(&self, at: usize) -> bool {
        at % 2 == self.first_bar % 2
    }

    /// The run's width as counted, in millimeters.
    fn width(&self, at: usize) -> f64 {
        self.counted(at) / self.paint.mm
    }

    /// The run's width as counted, in pixels: a run of ink less the gain, a light one with it.
    fn counted(&self, at: usize) -> f64 {
        let pixels = match (self.edges.get(at), self.edges.get(at + 1)) {
            (Some(from), Some(to)) => f64::from(to - from),
            _ => 0.0,
        };
        let gain = if self.is_bar(at) == self.ink {
            -self.paint.gain
        } else {
            self.paint.gain
        };
        pixels + gain
    }

    /// Millimeters each width is allowed either way.
    fn allowed(&self) -> f64 {
        self.paint.gain / self.paint.mm
    }

    /// Whether a light run is as wide as a margin's millimeters.
    fn wide(&self, at: usize) -> bool {
        self.width(at) + self.allowed() >= MARGIN
    }

    /// Whether a light run is a margin beside gaps of which `widest` is the widest.
    fn margin(&self, at: usize, widest: f64) -> bool {
        let allowed = self.allowed();
        self.wide(at) && self.width(at) + allowed >= MARGIN_GAPS * (widest - allowed)
    }

    /// Whether a light run is under [`FREE`], by a pixel at least.
    fn short(&self, at: usize) -> bool {
        self.width(at) + self.allowed() < FREE
    }

    /// Where the row of bars goes on beyond the margin `at`, after the code or before it: two bars
    /// more, with short light runs before each. `end`: the code's own edge there. A bar counts from
    /// the width on at which the first look reads a sound code by its narrow ones, so a neighbor too
    /// thin for that look, which the second may read, is none. A row that the edge of what is read
    /// cuts says nothing: a sound code cut there is not read either.
    fn beyond(&self, at: usize, after: bool, end: i32) -> Option<[i32; 2]> {
        let on = |by: usize| {
            let run = if after {
                at.checked_add(by)
            } else {
                at.checked_sub(by)
            };
            run.filter(|run| *run < self.runs())
        };
        let bar = |run: usize| {
            (THIN[0]..=look::RUN).contains(&self.width(run)) && self.counted(run) > SURE
        };
        let (one, light, two) = (on(1)?, on(2)?, on(3)?);
        if !(self.short(at) && self.short(light) && bar(one) && bar(two)) {
            return None;
        }
        let row = (4..)
            .map_while(on)
            .take_while(|run| self.is_bar(*run) || self.short(*run));
        let last = row.last().unwrap_or(two);
        let ends = if after {
            last + 1 == self.runs()
        } else {
            last == 0
        };
        let cut = self
            .cut
            .get(usize::from(after))
            .copied()
            .unwrap_or_default();
        if ends && cut && (self.is_bar(last) || self.width(last) < EDGE) {
            return None;
        }
        let near = |run: usize| {
            let edge = self.edges.get(if after { run } else { run + 1 })?;
            Some((edge - end).abs())
        };
        Some([near(one)?, near(two)?])
    }

    /// The widest gap between the bars, in millimeters.
    fn widest(&self, bars: &[usize]) -> f64 {
        (bars.iter().skip(1))
            .map(|bar| self.width(bar - 1))
            .fold(0.0, f64::max)
    }

    /// The bars from `first` on, until a light run ends them.
    fn walk(&self, first: usize, left: Side, out: &mut Vec<Reading>) {
        let runs = self.runs();
        let most = THICK[1];
        let mut bars: Vec<usize> = Vec::new();
        let mut at = first;
        while at < runs {
            if at + 1 == runs {
                // A bar the end of the stretch cuts.
                if self.cut[1] {
                    self.finish(&bars, left, Side::Cut, out);
                }
                return;
            }
            if self.width(at) - self.allowed() > most || bars.len() == *BARS.end() {
                return;
            }
            bars.push(at);
            let next = at + 1;
            // A run as wide as a margin is no gap where a pixel is under a quarter of a
            // millimeter, `MARGIN` less a pixel over `GAP`'s most and a pixel.
            let margin = self.margin(next, self.widest(&bars));
            if margin {
                self.finish(&bars, left, Side::Margin(next), out);
            }
            if next + 1 == runs {
                if self.cut[1] && !margin {
                    self.finish(&bars, left, Side::Cut, out);
                }
                return;
            }
            if self.width(next) - self.allowed() > GAP[1] {
                return;
            }
            at = next + 1;
        }
    }

    /// The code of `bars` between its two sides, where its widths and gaps are a Pharmacode's.
    fn finish(&self, bars: &[usize], left: Side, right: Side, out: &mut Vec<Reading>) {
        let widest = self.widest(bars);
        let left = match left {
            Side::Margin(at) if self.margin(at, widest) => left,
            // A short run at a cut first end.
            Side::Margin(0) if self.cut[0] => Side::Cut,
            Side::Margin(_) => return,
            Side::Cut => Side::Cut,
        };
        let cut = matches!(left, Side::Cut) || matches!(right, Side::Cut);
        if !BARS.contains(&bars.len()) {
            return;
        }
        let widths: Vec<f64> = bars.iter().map(|bar| self.width(*bar)).collect();
        let Some((thick, doubt)) = kinds(&widths, self.allowed()) else {
            return;
        };
        let gaps: Vec<f64> = (bars.iter().skip(1))
            .map(|bar| self.width(bar - 1))
            .collect();
        // The gaps' ratio holds on the widths as counted, with no pixel allowed: a Pharmacode's
        // gaps are equal by the code's own rule, so the ratio is its geometry.
        //
        //
        if !inside(&gaps, GAP, self.allowed()) || !even(&gaps, GAPS, 0.0) {
            return;
        }
        let (Some(first), Some(last)) = (bars.first(), bars.last()) else {
            return;
        };
        let end = |side: Side, whole: usize| match side {
            Side::Cut => None,
            Side::Margin(_) => self.edges.get(whole).copied(),
        };
        let (from, to) = (
            end(left, *first).or(self.edges.first().copied()),
            end(right, last + 1).or(self.edges.last().copied()),
        );
        let (Some(from), Some(to)) = (from, to) else {
            return;
        };
        // The module in pixels, by the thin bars or a third of the thick ones.
        let mean = |thick_ones: bool| {
            let chosen: Vec<f64> = (widths.iter().zip(&thick))
                .filter(|(_, thick)| **thick == thick_ones)
                .map(|(width, _)| width * self.paint.mm)
                .collect();
            (!chosen.is_empty()).then(|| chosen.iter().sum::<f64>() / chosen.len() as f64)
        };
        let module = mean(false).or_else(|| mean(true).map(|thick| thick / 3.0));
        let beyond = |side: Side, after: bool, end: i32| match side {
            Side::Margin(at) => self.beyond(at, after, end),
            Side::Cut => None,
        };
        out.push(Reading {
            text: value_of(thick).to_string(),
            from,
            to,
            module: module.unwrap_or_default(),
            doubt,
            cut,
            beyond: [beyond(left, false, from), beyond(right, true, to)],
        });
    }
}

/// Which bars of these widths in millimeters are thick, and whether the reading is in doubt; `None`
/// where they are no Pharmacode's. Each bound holds where it holds for widths each within
/// `allowed` of these.
fn kinds(widths: &[f64], allowed: f64) -> Option<(Vec<bool>, bool)> {
    let mut sorted = widths.to_vec();
    sorted.sort_by(f64::total_cmp);
    // Both widths: the largest ratio between two neighbors splits thin from thick.
    let ratio = |at: &usize| match (sorted.get(*at), sorted.get(at + 1)) {
        (Some(thin), Some(thick)) => thick / thin.max(f64::MIN_POSITIVE),
        _ => 0.0,
    };
    let split = (0..sorted.len().saturating_sub(1))
        .max_by(|one, other| ratio(one).total_cmp(&ratio(other)));
    if let Some(at) = split {
        let (thin, thick) = sorted.split_at(at + 1);
        if let (Some(most), Some(least)) = (thin.last(), thick.first()) {
            let apart = most - allowed <= 0.0 || (least + allowed) / (most - allowed) >= SPLIT;
            if apart && within(thin, THIN, KIND, allowed) && within(thick, THICK, KIND, allowed) {
                return Some((widths.iter().map(|width| width > most).collect(), false));
            }
        }
    }
    // All alike: thin under `ALIKE`, thick from it.
    let mean = sorted.iter().sum::<f64>() / sorted.len().max(1) as f64;
    let thick = mean >= ALIKE;
    if !within(&sorted, if thick { THICK } else { THIN }, KIND, allowed) {
        return None;
    }
    let doubt = sorted.iter().any(|width| (width - ALIKE).abs() <= allowed);
    Some((vec![thick; widths.len()], doubt))
}

/// Whether bars of `widths` with `gaps` between them, in millimeters, are a Pharmacode's by their
/// count, their widths and split, and the gaps: each bound within `allowed`, the gaps' ratio on the
/// gaps as given. For the hulls of a turned candidate's bars.
pub(crate) fn passes(widths: &[f64], gaps: &[f64], allowed: f64) -> bool {
    BARS.contains(&widths.len())
        && kinds(widths, allowed).is_some()
        && inside(gaps, GAP, allowed)
        && even(gaps, GAPS, 0.0)
}



pub(crate) fn margin(widest: f64) -> f64 {
    MARGIN.max(MARGIN_GAPS * widest)
}

/// A line of a Pharmacode beside which the row of bars goes on.
#[derive(Clone, Copy)]
pub(crate) struct Beyond {
    pub line: u32,
    /// The code's own edge at that side.
    pub end: i32,
    /// [`Reading::beyond`].
    pub bars: [i32; 2],
}

/// Whether a Pharmacode is a part of a longer row of bars:
/// of its `lines`, nine of ten go on at the side of which `rows` tells, `after` it or before,
/// both bars at one distance, and the nearest bar ends with its own, up or down. Bars run on from
/// line to line, the cells of a matrix code and letters do not; a rule of a table runs on past both
/// ends. `ends`: its first and its last pixel line; `slope`: how far it moves along the lines from
/// one to the next; `bar`: whether the pixel at a place along a line, and the line, has its color.
pub(crate) fn goes_on(
    rows: &[Beyond],
    lines: u32,
    after: bool,
    ends: [f64; 2],
    slope: f64,
    mm: f64,
    bar: &dyn Fn(f64, f64) -> bool,
) -> bool {
    let middle = [0, 1].map(|which: usize| {
        let mut all: Vec<i32> = (rows.iter())
            .filter_map(|row| row.bars.get(which).copied())
            .collect();
        all.sort_unstable();
        all.get(all.len() / 2).copied().unwrap_or_default()
    });
    let steady: Vec<&Beyond> = (rows.iter())
        .filter(|row| {
            (row.bars.iter().zip(middle)).all(|(at, middle)| (at - middle).abs() <= STEADY)
        })
        .collect();
    if 10 * steady.len() < 9 * lines as usize {
        return false;
    }
    let Some(row) = steady.get(steady.len() / 2) else {
        return false;
    };
    // Half the least bar inside its near edge.
    let [near, _] = row.bars;
    let inside = f64::from(near) + THIN[0] * mm / 2.0;
    let along = f64::from(row.end) + if after { inside } else { -inside };
    let on = |line: f64| bar(along + slope * (line - f64::from(row.line)), line);
    let [first, last] = ends;
    let level = LEVEL * mm;
    // From the line on, out to beyond the code's end: where the bar ends.
    let ends_at = |end: f64, way: f64| {
        let mut line = f64::from(row.line);
        while on(line) && (line - end) * way <= level {
            line += way;
        }
        (line - end).abs() <= level
    };
    ends_at(first, -1.0) || ends_at(last, 1.0)
}

/// Pixels a turned code's corners and painted steps may stand off, beyond the bars' ends and
/// inside the sides of a run looked at (rule (C)); on a plate, a pixel's rounding.
const OFF_TURNED: [f64; 2] = [2.0, 2.0];
const OFF_PLATE: [f64; 2] = [0.5, 1.0];
/// Pixels a bar may widen by, walked along, before it runs into ink.
const WIDEN_TURNED: f64 = 3.0;
const WIDEN_PLATE: f64 = 2.0;
/// The step of the pixels looked at, in pixels.
const LOOK: f64 = 0.5;









pub(crate) fn clear(code: &Code, bits: &Bits, plates: &[Bits], turned: bool) -> bool {
    let [c0, c1, _, c3] = code.corners;
    let (length, height) = (
        (c3[0] - c0[0]).hypot(c3[1] - c0[1]),
        (c1[0] - c0[0]).hypot(c1[1] - c0[1]),
    );
    if length < 1.0 || height < 1.0 {
        return true;
    }
    let along = [(c3[0] - c0[0]) / length, (c3[1] - c0[1]) / length];
    let up = [(c1[0] - c0[0]) / height, (c1[1] - c0[1]) / height];
    // A straight reading at a slant: its sides along and up meet at other than a right angle, so a
    // bar's end, square to the bar, runs across that much of a width.
    let skew = (along[0] * up[0] + along[1] * up[1]).abs();
    let ([beyond, inset], widen) = if turned {
        (OFF_TURNED, WIDEN_TURNED)
    } else {
        (OFF_PLATE, WIDEN_PLATE)
    };
    let point = |u: f64, w: f64| {
        [
            c0[0] + u * along[0] + w * up[0],
            c0[1] + u * along[1] + w * up[1],
        ]
    };
    let pixel = |of: &Bits, [x, y]: [f64; 2]| of.get(x.floor() as i64, y.floor() as i64);
    let color = !code.light;
    let own = |u: f64, w: f64| pixel(bits, point(u, w)) == Some(color);
    let ink = |u: f64, w: f64| {
        let at = point(u, w);
        plates.iter().any(|plate| pixel(plate, at) == Some(true))
    };
    // The bars along the middle of the height, from and to in pixels along the code.
    let middle = height / 2.0;
    let mut bars: Vec<[f64; 2]> = Vec::new();
    let mut from = None;
    let mut u = -1.0;
    while u <= length + 1.0 {
        match (own(u, middle), from) {
            (true, None) => from = Some(u),
            (false, Some(start)) => {
                bars.push([start, u]);
                from = None;
            }
            _ => {}
        }
        u += LOOK;
    }
    bars.extend(from.map(|start| [start, u]));
    let widest = bars.iter().map(|[a, b]| b - a).fold(0.0, f64::max);
    // Whether no pixel of `[u0, u1]` by `[w0, w1]` is `found`.
    let none = |[u0, u1]: [f64; 2], [w0, w1]: [f64; 2], found: &dyn Fn(f64, f64) -> bool| {
        let mut w = w0;
        while w <= w1 {
            let mut u = u0;
            while u <= u1 {
                if found(u, w) {
                    return false;
                }
                u += LOOK;
            }
            w += LOOK;
        }
        true
    };
    // The bars' color, and on the plates ink where the bars are ink.
    let marked = |u: f64, w: f64| own(u, w) || (color && ink(u, w));
    // The farthest a bar may run from the middle: a straight reading at a slant sees the code
    // shorter than its bars.
    let reach = middle + skew * length + widest + 2.0 * beyond;
    for (at, &[a, b]) in bars.iter().enumerate() {
        let (center, width) = ((a + b) / 2.0, b - a);
        let side = [a + inset, b - inset];
        // Where a wider bar is looked for: within the half of a gap beside it.
        let before = at.checked_sub(1).and_then(|one| bars.get(one));
        let left = a - before.map_or(widen, |[_, end]| widen.min((a - end) / 2.0));
        let right = b + bars
            .get(at + 1)
            .map_or(widen, |[start, _]| widen.min((start - b) / 2.0));
        for way in [1.0, -1.0] {
            // Walked from the middle to its own end, its width kept.
            let mut w = middle;
            loop {
                w += way * LOOK;
                if !own(center, w) {
                    break;
                }
                if own(left, w) || own(right, w) || (w - middle).abs() > reach {
                    return false;
                }
            }
            let end = w + way * (beyond + width * skew);
            let far = end + way * widest;
            if !none(side, [end.min(far), end.max(far)], &marked) {
                return false;
            }
        }
        // A code left open: its bars are free of the page's inks.
        if !color && !none(side, [beyond, height - beyond], &ink) {
            return false;
        }
    }
    // The gaps over the code's height.
    (bars.iter().zip(bars.iter().skip(1)))
        .all(|([_, b], [a, _])| none([b + inset, a - inset], [beyond, height - beyond], &marked))
}

/// Whether widths in millimeters lie within `bounds` and the widest within `ratio` times the
/// narrowest, each within `allowed` of its own.
fn within(widths: &[f64], bounds: [f64; 2], ratio: f64, allowed: f64) -> bool {
    inside(widths, bounds, allowed) && even(widths, ratio, allowed)
}

/// The narrowest and the widest of widths.
fn span(widths: &[f64]) -> [f64; 2] {
    let low = widths.iter().copied().fold(f64::INFINITY, f64::min);
    let high = widths.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    [low, high]
}

/// Whether widths in millimeters lie within `[least, most]`, each within `allowed` of its own.
fn inside(widths: &[f64], [least, most]: [f64; 2], allowed: f64) -> bool {
    let [low, high] = span(widths);
    low + allowed >= least && high - allowed <= most
}

/// Whether the widest of widths lies within `ratio` times the narrowest, each within `allowed` of
/// its own.
fn even(widths: &[f64], ratio: f64, allowed: f64) -> bool {
    let [low, high] = span(widths);
    high - allowed <= ratio * (low + allowed)
}

/// The bars of a Pharmacode of `text` from its first bar, the highest position, thick as true (PG,
/// 4.3): the elements it was decoded by, for its measure.
///
pub fn bars(text: &str) -> Option<Vec<bool>> {
    let value: u32 = text.parse().ok().filter(|value| VALUES.contains(value))?;
    let mut thick = Vec::new();
    let mut left = value;
    while left > 0 {
        let even = left.is_multiple_of(2);
        thick.push(even);
        left = (left - if even { 2 } else { 1 }) / 2;
    }
    thick.reverse();
    Some(thick)
}

/// A Pharmacode's reading from its other end; `None` where `text` is not a value of 3 to 131 070.
pub fn reversed(text: &str) -> Option<String> {
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let value: u32 = text.parse().ok().filter(|value| VALUES.contains(value))?;
    // Its bars from the lowest position up (PG, 4.3): an odd rest a thin bar, an even one thick.
    let mut thick = Vec::new();
    let mut left = value;
    while left > 0 {
        let even = left.is_multiple_of(2);
        thick.push(even);
        left = (left - if even { 2 } else { 1 }) / 2;
    }
    // Read from the other end, the lowest position is the highest.
    Some(value_of(thick).to_string())
}

/// The value of bars from the highest position down, each thick or thin: a thin bar at position n
/// adds 2^n, a thick one 2 × 2^n (PG, 4.3).
fn value_of(thick: impl IntoIterator<Item = bool>) -> u32 {
    (thick.into_iter()).fold(0, |value, thick| 2 * value + if thick { 2 } else { 1 })
}
