//! Where a matrix code may stand at an angle:
//! the components of a plate, dark and light, each judged as it closes by its
//! rectangle along the direction of the edges within it. A Pharmacode's bars give rows of their
//! own: a standard one gives no zone.
//!
//! The components are of eight neighbors, labeled by the runs of the rows with a union of their
//! labels, a row at a time with only the open ones kept (Rosenfeld and Pfaltz, "Sequential
//! operations in digital picture processing", 1966; the runs as in Haralick and Shapiro, "Computer
//! and Robot Vision", 1992, 2.3). Their extent is taken over the convex hull of their runs' ends
//! (Andrew, "Another efficient algorithm for convex hulls in two dimensions", 1979). The direction
//! of the edges is the gradient of Scharr's kernel (Scharr, "Optimale Operatoren in der digitalen
//! Bildverarbeitung", 2000) summed at four times its angle, the double angle of Granlund and
//! Knutsson ("Signal Processing for Computer Vision", 1995) doubled again, as a quarter turn
//! leaves a square as it was.

use std::cmp::Ordering;

use crate::bits::SIDE;
use crate::find::Field;
use crate::pharmacode;
use crate::upright::Window;
use crate::{Code, Cut, Turned, around, slant, square, within, zones};


const LEAST: f64 = 18.0;
/// The largest side, in millimeters: our bound on the cost of drawing it upright.
const MOST: f64 = 100.0;
/// The sides of a Data Matrix, the longer over the shorter: the square and the rectangles of ECC
/// 200 (ISO/IEC 16022, table 7); a QR code is a square.
const RATIOS: [f64; 7] = [
    1.0,
    18.0 / 8.0,
    32.0 / 8.0,
    26.0 / 12.0,
    36.0 / 12.0,
    36.0 / 16.0,
    48.0 / 16.0,
];
/// How far from such a ratio the sides may be, a part of it.
const RATIO: f64 = 0.1;
/// The part of the rectangle in the component's color, its finders' too.
const INK: [f64; 2] = [0.3, 0.8];

const MOST_FOUND: usize = 2000;
/// The points a component keeps before they are cut to their hull.
const POINTS: usize = 4096;
/// Rows between two looks at the stop flag.
const PATIENCE: u32 = 64;
/// Degrees each way within which the edges' angle is refined to the one at which the hull's sides
/// are shortest, and its step:
/// 33 extents of the hull a component judged.
const REFINE: f64 = 4.0;
const REFINE_STEP: f64 = 0.25;
/// A bar's least long side, in millimeters: PG's least height of the bars.
///
const BAR_LONG: f64 = 3.0;
/// The least long side of a bar over its short one.
const BAR_RATIO: f64 = 1.2;
/// The least part of a bar's rectangle in its color: a turned bar's stepped edges leave some of its
/// hull's rectangle light.
const BAR_INK: f64 = 0.75;
/// Degrees within which the bars of a row lie, and the part of the long side, and a pixel, within
/// which their long sides lie of each other and their middles of one line across them.
const ROW_TURN: f64 = 1.0;
const ROW_PART: f64 = 0.1;

/// What the components of an area give.
#[derive(Default)]
pub(crate) struct Found {
    pub turned: Vec<Turned>,
    /// A component the edge of the area or a tile not drawn cuts that may be a code.
    pub cut: Vec<Cut>,
    /// The rows of bars that may be a Pharmacode.
    pub rows: Vec<Row>,
}

/// A row of 2 to 16 bars, a linear candidate at their angle, grown along it by the margins a
/// Pharmacode asks.
pub(crate) struct Row {
    pub turned: Turned,
    /// Its bars' widths and gaps, on their hulls, are a Pharmacode's (`pharmacode::passes`): where
    /// its area cannot be drawn, it is named cut.
    pub pharmacode: bool,
}

/// A closed component that may be a bar of a Pharmacode.
struct Bar {
    dark: bool,
    /// Degrees clockwise of the direction across it, 0 to 180.
    turn: f64,
    /// Its hull's points, its middle, and its sides as its hull measures them, in pixels.
    hull: Vec<[f64; 2]>,
    middle: [f64; 2],
    short: f64,
    long: f64,
}

/// A component while it is open.
struct Part {
    dark: bool,
    /// `[x0, y0, x1, y1]`, the last ones out.
    bbox: [i32; 4],
    /// The corners of its runs' pixels, cut now and then to their hull.
    points: Vec<[i32; 2]>,
    /// Larger than any candidate: its points are no longer kept.
    big: bool,
    /// The edge of the area or a tile not drawn cuts it.
    cut: bool,
}

impl Part {
    fn add(&mut self, run: &Run, y: i32, most: i32) {
        let [x0, y0, x1, y1] = &mut self.bbox;
        *x0 = (*x0).min(run.from);
        *y0 = (*y0).min(y);
        *x1 = (*x1).max(run.to);
        *y1 = (*y1).max(y + 1);
        self.cut |= run.cut;
        self.grown(most);
        if !self.big {
            let (from, to) = (run.from, run.to);
            self.points
                .extend([[from, y], [to, y], [from, y + 1], [to, y + 1]]);
            if self.points.len() > POINTS {
                self.points = hull(std::mem::take(&mut self.points));
            }
        }
    }

    fn take(&mut self, other: Part, most: i32) {
        let ([x0, y0, x1, y1], [u0, v0, u1, v1]) = (&mut self.bbox, other.bbox);
        *x0 = (*x0).min(u0);
        *y0 = (*y0).min(v0);
        *x1 = (*x1).max(u1);
        *y1 = (*y1).max(v1);
        self.cut |= other.cut;
        self.big |= other.big;
        self.grown(most);
        if !self.big {
            self.points.extend(other.points);
            if self.points.len() > POINTS {
                self.points = hull(std::mem::take(&mut self.points));
            }
        }
    }

    fn grown(&mut self, most: i32) {
        let [x0, y0, x1, y1] = self.bbox;
        if !self.big && (x1 - x0 > most || y1 - y0 > most) {
            self.big = true;
            self.points = Vec::new();
        }
    }
}

/// A run of a row of one color.
struct Run {
    from: i32,
    to: i32,
    dark: bool,
    cut: bool,
    label: usize,
}

/// The labels of the parts: a slot each, those joined pointing at the one they joined.
#[derive(Default)]
struct Labels {
    parts: Vec<Option<Part>>,
    parent: Vec<usize>,
    free: Vec<usize>,
}

impl Labels {
    fn new_part(&mut self, part: Part) -> usize {
        match self.free.pop() {
            Some(label) => {
                if let Some(slot) = self.parts.get_mut(label) {
                    *slot = Some(part);
                }
                if let Some(parent) = self.parent.get_mut(label) {
                    *parent = label;
                }
                label
            }
            None => {
                self.parts.push(Some(part));
                self.parent.push(self.parent.len());
                self.parent.len() - 1
            }
        }
    }

    fn root(&mut self, mut label: usize) -> usize {
        while let Some(&up) = self.parent.get(label) {
            if up == label {
                break;
            }
            let above = self.parent.get(up).copied().unwrap_or(up);
            if let Some(parent) = self.parent.get_mut(label) {
                *parent = above;
            }
            label = up;
        }
        label
    }

    /// Joins two roots; the one that stays.
    fn join(&mut self, one: usize, other: usize, most: i32, gone: &mut Vec<usize>) -> usize {
        if one == other {
            return one;
        }
        let size = |labels: &Self, label: usize| {
            (labels.parts.get(label))
                .and_then(Option::as_ref)
                .map_or(0, |part| part.points.len())
        };
        let (keep, lose) = if size(self, one) >= size(self, other) {
            (one, other)
        } else {
            (other, one)
        };
        let lost = self.parts.get_mut(lose).and_then(Option::take);
        if let (Some(lost), Some(Some(kept))) = (lost, self.parts.get_mut(keep)) {
            kept.take(lost, most);
        }
        if let Some(parent) = self.parent.get_mut(lose) {
            *parent = keep;
        }
        gone.push(lose);
        keep
    }
}

/// The matrix candidates of the area, of both colors, those whose middle a code of `known` holds
/// left out; a straight reading at a slant holds none. `None`: stopped.
pub(crate) fn candidates(
    field: &Field<'_>,
    known: &[Code],
    stop: &dyn Fn() -> bool,
) -> Option<Found> {
    let [x0, y0, x1, y1] = field.area;
    let bits = field.bits;
    let mut out = Found::default();
    if x0 >= x1 || y0 >= y1 {
        return Some(out);
    }
    let most = (MOST * field.mm * std::f64::consts::SQRT_2).ceil() as i32;
    let holders: Vec<&Code> = known
        .iter()
        .filter(|code| slant(&code.corners) <= zones::STRAIGHT)
        .collect();
    // Matrix candidates and bars, of each color.
    let mut counts = [[0usize; 2]; 2];
    let mut bars = Vec::new();
    let mut labels = Labels::default();
    let mut previous: Vec<Run> = Vec::new();
    let mut gone = Vec::new();
    let (open_top, open_bottom) = (y0 > 0, y1 < bits.height());
    for y in y0..y1 {
        if (y - y0).is_multiple_of(PATIENCE) && stop() {
            return None;
        }
        // The rows by a tile not drawn are cut too.
        let missing = |row: u32, from: i32, to: i32| {
            let rect = [
                f64::from(from),
                f64::from(row),
                f64::from(to),
                f64::from(row + 1),
            ];
            !bits.drawn(rect)
        };
        let row = y as i32;
        let mut runs: Vec<Run> = Vec::new();
        for stretch in bits.line(false, y, x0, x1) {
            let [first, last] = field.cut_ends(false, &stretch.edges);
            let count = stretch.edges.len().saturating_sub(1);
            for (index, pair) in stretch.edges.windows(2).enumerate() {
                let (from, to) = (pair.first().copied(), pair.get(1).copied());
                let (Some(from), Some(to)) = (from, to) else {
                    continue;
                };
                let mut cut = (index == 0 && first.is_some())
                    || (index + 1 == count && last.is_some())
                    || (y == y0 && open_top)
                    || (y + 1 == y1 && open_bottom);
                if y % SIDE == 0 && y > 0 {
                    cut |= missing(y - 1, from, to);
                }
                if (y + 1) % SIDE == 0 && y + 1 < bits.height() {
                    cut |= missing(y + 1, from, to);
                }
                runs.push(Run {
                    from,
                    to,
                    dark: stretch.dark ^ (index % 2 == 1),
                    cut,
                    label: 0,
                });
            }
        }
        // Each run joined to the runs of the row above it touches, corners too.
        let mut at = 0;
        for run in &mut runs {
            while previous.get(at).is_some_and(|above| above.to < run.from) {
                at += 1;
            }
            let mut label = None;
            let mut next = at;
            while let Some(above) = previous.get(next) {
                if above.from > run.to {
                    break;
                }
                if above.dark == run.dark {
                    let root = labels.root(above.label);
                    label = Some(match label {
                        None => root,
                        Some(one) => labels.join(one, root, most, &mut gone),
                    });
                }
                next += 1;
            }
            let label = label.unwrap_or_else(|| {
                labels.new_part(Part {
                    dark: run.dark,
                    bbox: [run.from, row, run.to, row + 1],
                    points: Vec::new(),
                    big: false,
                    cut: false,
                })
            });
            if let Some(Some(part)) = labels.parts.get_mut(label) {
                part.add(run, row, most);
            }
            run.label = label;
        }
        let mut open: Vec<usize> = runs
            .iter_mut()
            .map(|run| {
                run.label = labels.root(run.label);
                run.label
            })
            .collect();
        open.sort_unstable();
        let mut closed: Vec<usize> = previous
            .iter()
            .map(|above| labels.root(above.label))
            .filter(|label| open.binary_search(label).is_err())
            .collect();
        closed.sort_unstable();
        closed.dedup();
        for label in closed {
            if let Some(part) = labels.parts.get_mut(label).and_then(Option::take) {
                judge(field, &holders, part, &mut counts, (&mut out, &mut bars));
            }
            labels.free.push(label);
        }
        labels.free.append(&mut gone);
        previous = runs;
    }
    let mut last: Vec<usize> = previous.iter().map(|run| run.label).collect();
    last.sort_unstable();
    last.dedup();
    for label in last {
        if let Some(part) = labels.parts.get_mut(label).and_then(Option::take) {
            judge(field, &holders, part, &mut counts, (&mut out, &mut bars));
        }
    }
    out.rows = rows(field, &bars);
    Some(out)
}

/// Whether a component closed may be a matrix code, by its rectangle along the edges' direction,
/// its sides, their ratio and its ink; and whether it may be a bar of a Pharmacode, which `bars`
/// takes. `counts`: the matrix candidates and the
/// bars so far, of each color.
fn judge(
    field: &Field<'_>,
    holders: &[&Code],
    part: Part,
    counts: &mut [[usize; 2]; 2],
    (out, bars): (&mut Found, &mut Vec<Bar>),
) {
    let [x0, y0, x1, y1] = part.bbox;
    if part.big {
        return;
    }
    let color = usize::from(part.dark);
    let [matrix_counts, bar_counts] = counts;
    let room = |counts: &[usize; 2]| counts.get(color).is_some_and(|count| *count < MOST_FOUND);
    let (wide, high) = (f64::from(x1 - x0), f64::from(y1 - y0));
    let matrix = wide.min(high) >= LEAST && room(matrix_counts);
    // A bar the area's edge or a tile not drawn cuts is no bar: bars alone are no code.
    let bar = !part.cut && wide.hypot(high) >= BAR_LONG * field.mm - 1.0 && room(bar_counts);
    if !matrix && !bar {
        return;
    }
    let points: Vec<[f64; 2]> = (hull(part.points).into_iter())
        .map(|[x, y]| [f64::from(x), f64::from(y)])
        .collect();
    // The sides and their ratio at the refined angle; the candidate at the edges' angle, at which
    // the rest of a QR code, its finders components of their own, is read: its hull,
    // three corners short, has shorter sides a few degrees off.
    let turn = direction(field, part.bbox);
    let (refined, (low, high)) = shortest(turn, &points);

    let folded = refined.rem_euclid(90.0);
    if folded <= zones::STRAIGHT || folded >= 90.0 - zones::STRAIGHT {
        return;
    }
    if bar
        && let Some(one) = as_bar(field, holders, part.dark, refined, (low, high), &points)
        && let Some(count) = bar_counts.get_mut(color)
    {
        *count += 1;
        bars.push(one);
    }
    if !matrix {
        return;
    }
    let Some(count) = matrix_counts.get_mut(color) else {
        return;
    };
    let (across, down) = crate::upright::ways(refined);
    let sides = [high[0] - low[0], high[1] - low[1]];
    let (short, long) = (sides[0].min(sides[1]), sides[0].max(sides[1]));
    if short < LEAST || long > MOST * field.mm {
        return;
    }
    let ratio = long / short;
    let square_enough = RATIOS
        .iter()
        .any(|ratio_of| (ratio - ratio_of).abs() <= RATIO * ratio_of);
    if !square_enough && !part.cut {
        return;
    }
    let corners = square([low[0], low[1], high[0], high[1]])
        .map(|[u, v]| [u * across[0] + v * down[0], u * across[1] + v * down[1]]);
    let ink = ink(field, &corners, part.dark) / (sides[0] * sides[1]);
    if !(INK[0]..=INK[1]).contains(&ink) {
        return;
    }
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let middle = [
        middle[0] * across[0] + middle[1] * down[0],
        middle[0] * across[1] + middle[1] * down[1],
    ];
    if holders.iter().any(|code| code.holds(middle)) {
        return;
    }
    // Along the edges' angle.
    let (across, down) = crate::upright::ways(turn);
    let (low, high) = crate::upright::extents(points.iter().copied(), [across, down]);
    let corners = square([low[0], low[1], high[0], high[1]])
        .map(|[u, v]| [u * across[0] + v * down[0], u * across[1] + v * down[1]]);
    if part.cut {
        out.cut.push(Cut {
            rect: around(&corners),
            told: false,
        });
        return;
    }
    *count += 1;
    out.turned.push(Turned {
        corners,
        turn,
        matrix: true,
    });
}

/// The pixels a hull over the pixels' corners of a bar at `turn` degrees measures more than drawn,
/// at most, on each side across it: a pixel's reach across, `|cos| + |sin|`.
///
fn reach(turn: f64) -> f64 {
    let (sin, cos) = turn.to_radians().sin_cos();
    sin.abs() + cos.abs()
}

/// The component as a bar of a Pharmacode, its rectangle `(low, high)` along `refined` degrees:
/// its short side 0.3 to 2.5 mm, its long side 3 mm and 1.2 times the short one or more, three
/// quarters of it in its color, and its middle in no straight code read. Each bound holds within
/// a pixel's reach and a pixel, its sides counted as their measure less the reach.
fn as_bar(
    field: &Field<'_>,
    holders: &[&Code],
    dark: bool,
    refined: f64,
    (low, high): ([f64; 2], [f64; 2]),
    points: &[[f64; 2]],
) -> Option<Bar> {
    let mm = field.mm;
    let sides = [high[0] - low[0], high[1] - low[1]];
    let (short, long) = (sides[0].min(sides[1]), sides[0].max(sides[1]));
    let turn = if sides[0] <= sides[1] {
        refined
    } else {
        refined + 90.0
    };
    let p = reach(turn);
    let allowed = p + 1.0;
    let (narrow, wide) = (short - p, long - p);
    let across = [pharmacode::THIN[0], pharmacode::THICK[1]].map(|bound| bound * mm);
    if narrow + allowed < across[0] || narrow - allowed > across[1] {
        return None;
    }
    if wide + allowed < BAR_LONG * mm || wide + allowed < BAR_RATIO * (narrow - allowed) {
        return None;
    }
    let (along, down) = crate::upright::ways(refined);
    let on_plate = |[u, v]: [f64; 2]| [u * along[0] + v * down[0], u * along[1] + v * down[1]];
    let corners = square([low[0], low[1], high[0], high[1]]).map(on_plate);
    if ink(field, &corners, dark) < BAR_INK * sides[0] * sides[1] {
        return None;
    }
    let middle = on_plate([(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0]);
    if holders.iter().any(|code| code.holds(middle)) {
        return None;
    }
    Some(Bar {
        dark,
        turn: turn.rem_euclid(180.0),
        hull: points.to_vec(),
        middle,
        short,
        long,
    })
}

/// Degrees from one direction across bars to another, both 0 to 180: from -90 to 90.
fn apart(one: f64, other: f64) -> f64 {
    (other - one + 90.0).rem_euclid(180.0) - 90.0
}

/// The rows of `bars`: bars of one color whose angles lie within `ROW_TURN`, their long sides
/// within `ROW_PART` and a pixel of each other, their middles within `ROW_PART` of the long side and
/// a pixel of one line across them, the gaps between neighbors within a Pharmacode's (each bound
/// within a pixel's reach and a pixel, a gap counted as its measure and the reach). 2 to 16 bars
/// make a row; more make none.
fn rows(field: &Field<'_>, bars: &[Bar]) -> Vec<Row> {
    let mut out = Vec::new();
    let mm = field.mm;
    let most = *pharmacode::BARS.end();
    for dark in [false, true] {
        let bars: Vec<&Bar> = bars.iter().filter(|bar| bar.dark == dark).collect();
        // Each bar's next: the nearest after it along its direction across that may stand beside
        // it in a row, no farther than a gap: a light run wider ends the row, and a letter before a
        // code's margin takes none of its bars. A gap too narrow is the row's, which it fails.
        let next: Vec<Option<usize>> = (bars.iter())
            .map(|bar| {
                let (across, _) = crate::upright::ways(bar.turn);
                (bars.iter().enumerate())
                    .filter(|(_, other)| beside(bar, other, mm))
                    .map(|(at, other)| (at, gap(bar, other, across)))
                    .filter(|(_, gap)| *gap > 0.0 && gap_in(*gap, bar.turn, mm).is_le())
                    .min_by(|one, other| one.1.total_cmp(&other.1))
                    .map(|(at, _)| at)
            })
            .collect();
        let mut taken = vec![false; bars.len()];
        for at in next.iter().flatten() {
            if let Some(taken) = taken.get_mut(*at) {
                *taken = true;
            }
        }
        for (first, _) in taken.iter().enumerate().filter(|(_, taken)| !**taken) {
            let mut chain = vec![first];
            while let Some(&Some(after)) = chain.last().and_then(|at| next.get(*at))
                && chain.len() <= most
            {
                chain.push(after);
            }
            let row: Vec<&Bar> = chain
                .iter()
                .filter_map(|at| bars.get(*at).copied())
                .collect();
            if (2..=most).contains(&row.len())
                && let Some(row) = row_of(&row, mm)
            {
                out.push(row);
            }
        }
    }
    out
}

/// Whether `other` may stand beside `bar` in a row: their angles, long sides and middles; its gap
/// apart.
fn beside(bar: &Bar, other: &Bar, mm: f64) -> bool {
    let (across, down) = crate::upright::ways(bar.turn);
    let to = [
        other.middle[0] - bar.middle[0],
        other.middle[1] - bar.middle[1],
    ];
    let (u, v) = (
        to[0] * across[0] + to[1] * across[1],
        to[0] * down[0] + to[1] * down[1],
    );
    let long = bar.long.max(other.long);
    let reach = reach(bar.turn);
    apart(bar.turn, other.turn).abs() <= ROW_TURN
        && (bar.long - other.long).abs() <= ROW_PART * long + 1.0
        && v.abs() <= 2.0 * (ROW_PART * long + 1.0)
        && u > 0.0
        && u <= (pharmacode::THICK[1] + pharmacode::GAP[1]) * mm + 2.0 * (reach + 1.0)
}

/// A gap between two hulls at `turn` degrees, `measured` pixels, against a Pharmacode's gaps:
/// counted as its measure and a pixel's reach, each bound within the reach and a pixel. `Less`
/// under them, `Greater` over them.
fn gap_in(measured: f64, turn: f64, mm: f64) -> Ordering {
    let p = reach(turn);
    let (gap, allowed) = (measured + p, p + 1.0);
    let [least, most] = pharmacode::GAP.map(|bound| bound * mm);
    if gap + allowed < least {
        Ordering::Less
    } else if gap - allowed > most {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// The gap from `bar` to `other` along `across` as their hulls measure it, in pixels.
fn gap(bar: &Bar, other: &Bar, across: [f64; 2]) -> f64 {
    let along = |point: &[f64; 2]| point[0] * across[0] + point[1] * across[1];
    let end = bar.hull.iter().map(along).fold(f64::NEG_INFINITY, f64::max);
    let start = other.hull.iter().map(along).fold(f64::INFINITY, f64::min);
    start - end
}

/// The candidate of a row of bars in order along it, where they lie as a row asks: the rectangle
/// around them along their mean angle, grown along it by a Pharmacode's margins.
fn row_of(row: &[&Bar], mm: f64) -> Option<Row> {
    let first = row.first()?;
    let offsets: Vec<f64> = row.iter().map(|bar| apart(first.turn, bar.turn)).collect();
    let [least, most] = [f64::min, f64::max].map(|pick| offsets.iter().copied().reduce(pick));
    let (least, most) = (least?, most?);
    if most - least > ROW_TURN {
        return None;
    }
    let turn = (first.turn + (least + most) / 2.0).rem_euclid(180.0);
    let (across, down) = crate::upright::ways(turn);
    let p = reach(turn);
    let allowed = p + 1.0;
    let longs = row.iter().map(|bar| bar.long);
    let (short, long) = (
        longs.clone().fold(f64::INFINITY, f64::min),
        longs.fold(0.0, f64::max),
    );
    let lines = row
        .iter()
        .map(|bar| bar.middle[0] * down[0] + bar.middle[1] * down[1]);
    let (low, high) = (
        lines.clone().fold(f64::INFINITY, f64::min),
        lines.fold(f64::NEG_INFINITY, f64::max),
    );
    if long - short > ROW_PART * long + 1.0 || high - low > 2.0 * (ROW_PART * long + 1.0) {
        return None;
    }
    let measured: Vec<f64> = (row.windows(2))
        .filter_map(|pair| match pair {
            [one, other] => Some(gap(one, other, across)),
            _ => None,
        })
        .collect();
    if !measured.iter().all(|gap| gap_in(*gap, turn, mm).is_eq()) {
        return None;
    }
    let gaps: Vec<f64> = measured.iter().map(|gap| (gap + p) / mm).collect();
    let widths: Vec<f64> = row
        .iter()
        .map(|bar| (bar.short - reach(bar.turn)) / mm)
        .collect();
    let widest = gaps.iter().copied().fold(0.0, f64::max);
    let grow = pharmacode::margin(widest) * mm;
    let points = row.iter().flat_map(|bar| bar.hull.iter().copied());
    let (low, high) = crate::upright::extents(points, [across, down]);
    let corners = square([low[0] - grow, low[1], high[0] + grow, high[1]])
        .map(|[u, v]| [u * across[0] + v * down[0], u * across[1] + v * down[1]]);
    Some(Row {
        turned: Turned {
            corners,
            turn,
            matrix: false,
        },
        pharmacode: pharmacode::passes(&widths, &gaps, allowed / mm),
    })
}

/// The angle within `REFINE` of `turn`, by `REFINE_STEP`, at which the hull's sides are shortest,
/// their sum; on a tie the nearer one. With the hull's extents along it.
fn shortest(turn: f64, hull: &[[f64; 2]]) -> (f64, ([f64; 2], [f64; 2])) {
    let at = |turn: f64| {
        let (across, down) = crate::upright::ways(turn);
        crate::upright::extents(hull.iter().copied(), [across, down])
    };
    let length = |(low, high): &([f64; 2], [f64; 2])| high[0] - low[0] + high[1] - low[1];
    let steps = (REFINE / REFINE_STEP).round() as i32;
    let mut best = (turn, at(turn));
    for step in (1..=steps).flat_map(|step| [step, -step]) {
        let refined = turn + f64::from(step) * REFINE_STEP;
        let extents = at(refined);
        if length(&extents) < length(&best.1) {
            best = (refined, extents);
        }
    }
    best
}

/// The pixels of this color whose middles lie within the corners.
fn ink(field: &Field<'_>, corners: &[[f64; 2]; 4], dark: bool) -> f64 {
    let [x0, y0, x1, y1] = around(corners);
    let bits = field.bits;
    let (left, top) = (x0.floor().max(0.0) as i64, y0.floor().max(0.0) as i64);
    let right = (x1.ceil() as i64).min(i64::from(bits.width()));
    let bottom = (y1.ceil() as i64).min(i64::from(bits.height()));
    let mut count = 0u64;
    for y in top..bottom {
        for x in left..right {
            let middle = [x as f64 + 0.5, y as f64 + 0.5];
            if bits.get(x, y) == Some(dark) && within(corners, 0.0, middle) {
                count += 1;
            }
        }
    }
    count as f64
}

/// The direction of the edges within the rectangle `[x0, y0, x1, y1]`, in degrees from 0 to 90,
/// folded to a quarter turn.
pub(crate) fn direction(field: &Field<'_>, [x0, y0, x1, y1]: [i32; 4]) -> f64 {
    let (wide, high) = ((x1 - x0 + 2) as usize, (y1 - y0 + 2) as usize);
    // The pixels with one more around, dark as 1, the area read aside; through a window, for the
    // tests' debug build.
    let bits = field.bits;
    let page = Field {
        bits,
        area: [0, 0, bits.width(), bits.height()],
        mm: field.mm,
    };
    let window = Window::new(&page, [x0 - 1, y0 - 1, x1 + 1, y1 + 1].map(f64::from));
    let mut grid = vec![0i32; wide * high];
    for (index, pixel) in grid.iter_mut().enumerate() {
        let (x, y) = (
            (index % wide) as i32 + x0 - 1,
            (index / wide) as i32 + y0 - 1,
        );
        *pixel = i32::from(window.at(i64::from(x), i64::from(y)) == 1);
    }
    let rows: Vec<&[i32]> = grid.chunks_exact(wide).collect();
    let (mut real, mut imaginary) = (0.0, 0.0);
    for three in rows.windows(3) {
        let [up, row, down] = three else {
            continue;
        };
        let around = up.windows(3).zip(row.windows(3)).zip(down.windows(3));
        for ((up, row), down) in around {
            let ([ul, uc, ur], [rl, _, rr], [dl, dc, dr]) = (up, row, down) else {
                continue;
            };
            let gx = 3 * (ur - ul) + 10 * (rr - rl) + 3 * (dr - dl);
            let gy = 3 * (dl - ul) + 10 * (dc - uc) + 3 * (dr - ur);
            if gx == 0 && gy == 0 {
                continue;
            }
            let (gx, gy) = (f64::from(gx), f64::from(gy));
            // The gradient at twice its angle, then at four times, weighed by its square.
            let (a, b) = (gx * gx - gy * gy, 2.0 * gx * gy);
            let weight = gx * gx + gy * gy;
            real += (a * a - b * b) / weight;
            imaginary += 2.0 * a * b / weight;
        }
    }
    (imaginary.atan2(real).to_degrees() / 4.0).rem_euclid(90.0)
}

/// The convex hull of the points, by Andrew's monotone chain.
fn hull(points: Vec<[i32; 2]>) -> Vec<[i32; 2]> {
    // Sorted by x, then y, as one number each: the tests' debug build calls a comparison of two
    // arrays element by element.
    let mut keys: Vec<i64> = (points.iter())
        .map(|&[x, y]| (i64::from(x) << 32) + i64::from(y))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let points: Vec<[i32; 2]> = (keys.into_iter())
        .map(|key| [(key >> 32) as i32, (key & 0xffff_ffff) as i32])
        .collect();
    if points.len() < 3 {
        return points;
    }
    let cross = |o: [i32; 2], a: [i32; 2], b: [i32; 2]| {
        i64::from(a[0] - o[0]) * i64::from(b[1] - o[1])
            - i64::from(a[1] - o[1]) * i64::from(b[0] - o[0])
    };
    let mut chain: Vec<[i32; 2]> = Vec::with_capacity(points.len() * 2);
    for pass in 0..2 {
        let start = chain.len();
        let ordered: Box<dyn Iterator<Item = &[i32; 2]>> = if pass == 0 {
            Box::new(points.iter())
        } else {
            Box::new(points.iter().rev())
        };
        for &point in ordered {
            while chain.len() >= start + 2 {
                let (Some(&o), Some(&a)) = (chain.get(chain.len() - 2), chain.last()) else {
                    break;
                };
                if cross(o, a, point) > 0 {
                    break;
                }
                chain.pop();
            }
            chain.push(point);
        }
        chain.pop();
    }
    chain
}
