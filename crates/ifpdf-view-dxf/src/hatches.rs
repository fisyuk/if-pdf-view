//! The hatches of a drawing: what the file tells of one, and
//! the lines, the solid or the outline the page has of it.

#[cfg(feature = "guest")]
use std::cmp::Ordering::{Equal, Less};
#[cfg(feature = "guest")]
use std::collections::BTreeMap;
use std::f64::consts::TAU;

#[cfg(feature = "guest")]
use ifpdf_view_shapes::flatten::{Budget, walk};
#[cfg(feature = "guest")]
use ifpdf_view_shapes::geom::{Bbox, add, dot, sub, unit};
use ifpdf_view_shapes::geom::{cross, dist, len, perp, scale};
use ifpdf_view_shapes::model::Point;
#[cfg(feature = "guest")]
use ifpdf_view_shapes::model::{Path, Segment, ShapeError};

#[cfg(feature = "guest")]
use crate::page::widen;

use crate::pairs::Pair;
#[cfg(feature = "guest")]
use crate::read::SOLID;
use crate::read::{Map, ROUNDED_TURN, bulged, spline, sweep};
use crate::{Arc, Shown, Spline, Step};
#[cfg(feature = "guest")]
use crate::{DxfDrawing, DxfPath, Passes};

/// The most numbers of loops and patterns kept of a file.
pub(crate) const NUMBERS: usize = 1_000_000;
/// The step of a family along its own line is all but the whole of it: the lines lie on each other.
const ALONG: f64 = 1.0e-9;
/// Two ways of reading the angles close the loops alike within this part of the curves' size.
const ALIKE: f64 = 1.0e-9;

/// A hatch where it stands: its definition is shared by the inserts of its block.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hatch {
    /// The number of the dimension it is a part of.
    pub(crate) of: Option<usize>,
    pub(crate) shown: Shown,
    /// From its own plane to drawing units.
    pub(crate) map: Map,
    /// Its place in [`crate::aside::Aside::definitions`].
    pub(crate) definition: usize,
}

/// What the file tells of a hatch, in the hatch's own plane.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Definition {
    pub(crate) loops: Vec<Loop>,
    pub(crate) style: Style,
    pub(crate) filling: Filling,
    pub(crate) ext: [f64; 3],
}

/// A closed line of the boundary.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Loop {
    pub(crate) start: Point,
    pub(crate) steps: Vec<Step>,
}

/// Which places within the loops are hatched (group code 75).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Style {
    /// Those with an odd number of loops round them.
    Odd,
    /// Those with one.
    Outermost,
    /// Those with any.
    All,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Filling {
    Solid,
    Lines(Vec<Family>),
    /// A gradient, whose colors the reference does not place, or a pattern by its name alone.
    Untold,
}

/// Parallel lines without end, evenly apart.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Family {
    /// The direction of its lines, of length 1.
    pub(crate) way: Point,
    /// The origin of one line, and the step from it to that of the next.
    pub(crate) base: Point,
    pub(crate) step: Point,
    /// None: its lines are whole.
    pub(crate) dashes: Option<Dashes>,
}

/// How the lines of a family are dashed: the same marks in every period, from the origin of a line
/// on and back.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Dashes {
    pub(crate) period: f64,
    /// The start and the length of each dash, 0 for a dot; the first may start before the origin.
    pub(crate) marks: Vec<(f64, f64)>,
}

/// The reading of one hatch. The same group codes come again with other meanings, so they are taken by
/// their place in it.
#[derive(Default)]
pub(crate) struct Reading {
    place: Place,
    solid: bool,
    gradient: bool,
    style: i64,
    loops: Vec<Raw>,
    edge: Option<Open>,
    families: Vec<Told>,
    /// The numbers kept of it, and the most of them.
    kept: usize,
    most: usize,
    damaged: bool,
}

#[derive(Default, PartialEq)]
enum Place {
    /// Before the loops: a point here is the elevation.
    #[default]
    Head,
    Loops,
    Families,
    /// After the families: a point here is a seed.
    Tail,
}

/// A loop as written.
enum Raw {
    Corners(Vec<Corner>),
    Edges(Vec<Edge>),
}

struct Corner {
    x: f64,
    y: Option<f64>,
    bulge: f64,
}

enum Edge {
    Line(Point, Point),
    Turn(Turn),
    Spline(Box<Spline>),
}

/// An arc of a circle or of an ellipse, its angles as written, in degrees.
struct Turn {
    center: Point,
    /// The end of the major axis from the center, and the minor one as a part of it.
    major: Point,
    ratio: f64,
    from: f64,
    to: f64,
    counterclockwise: bool,
}

/// How the angles are counted, which the reference leaves open.
#[derive(Clone, Copy, PartialEq)]
struct Counting {
    /// Those of a clockwise edge clockwise too.
    clockwise: bool,
    /// Those of an ellipse about its center, not of its parameter.
    about_center: bool,
}

/// An edge being read.
#[derive(Default)]
struct Open {
    kind: i64,
    /// 10, 20, 11, 21, 40, 50, 51.
    values: [Option<f64>; 7],
    counterclockwise: Option<bool>,
    degree: i64,
    knots: Vec<f64>,
    points: Vec<Corner>,
    weights: Vec<f64>,
    fit: bool,
}

/// A family being read: 53, 43, 44, 45, 46, and each 49.
#[derive(Default)]
struct Told {
    values: [Option<f64>; 5],
    lengths: Vec<f64>,
}

/// What came of a reading.
pub(crate) struct Read {
    /// None: damaged, or over the numbers of the file.
    pub(crate) definition: Option<Definition>,
    /// The numbers of the file that are left; none: they are at an end, for every later hatch too.
    pub(crate) left: Option<usize>,
}

impl Reading {
    /// The reading of a hatch that may keep `most` numbers.
    pub(crate) fn new(most: usize) -> Reading {
        Reading {
            most,
            ..Reading::default()
        }
    }

    /// Takes one pair of the entity, in the order of the file.
    pub(crate) fn take(&mut self, pair: &Pair) {
        if self.damaged || self.kept > self.most {
            return;
        }
        let code = pair.code;
        match (&self.place, code) {
            (_, 450) => self.gradient = self.whole(pair) == Some(1),
            (Place::Tail, _) => {}
            (_, 75) => self.style = self.whole(pair).unwrap_or_default(),
            (Place::Head, 91) => self.place = Place::Loops,
            // Before 91 it is the size of a picture any entity may have.
            (Place::Loops | Place::Families, 92) => {
                self.close();
                self.place = Place::Loops;
                self.kept += 1;
                let polyline = self.whole(pair).unwrap_or_default() & 2 != 0;
                self.loops.push(match polyline {
                    true => Raw::Corners(Vec::new()),
                    false => Raw::Edges(Vec::new()),
                });
            }
            (_, 53) => {
                self.close();
                self.place = Place::Families;
                self.families.push(Told::default());
                self.family(pair, 0);
            }
            (_, 98) => {
                self.close();
                self.place = Place::Tail;
            }
            (Place::Head, 70) => self.solid = self.whole(pair) == Some(1),
            (Place::Loops, _) => self.of_loop(pair),
            (Place::Families, 43..=46) => {
                self.family(pair, usize::try_from(code - 42).unwrap_or_default());
            }
            (Place::Families, 49) => {
                if let (Some(length), Some(family)) = (self.number(pair), self.families.last_mut())
                {
                    family.lengths.push(length);
                }
            }
            _ => {}
        }
    }

    /// A number to keep; one that does not read damages the hatch.
    fn number(&mut self, pair: &Pair) -> Option<f64> {
        self.kept += 1;
        let value = pair.num().ok();
        self.damaged |= value.is_none();
        value
    }

    fn whole(&mut self, pair: &Pair) -> Option<i64> {
        let value = pair.int().ok();
        self.damaged |= value.is_none();
        value
    }

    fn family(&mut self, pair: &Pair, at: usize) {
        let value = self.number(pair);
        let family = self.families.last_mut();
        if let Some(to) = family.and_then(|family| family.values.get_mut(at)) {
            *to = value;
        }
    }

    /// A pair within a loop: of a polyline its corners, else its edges.
    fn of_loop(&mut self, pair: &Pair) {
        if let Some(Raw::Corners(_)) = self.loops.last() {
            if !matches!(pair.code, 10 | 20 | 42) {
                return;
            }
            let value = self.number(pair);
            if let (Some(value), Some(Raw::Corners(corners))) = (value, self.loops.last_mut()) {
                put(corners, pair.code, value);
            }
            return;
        }
        if pair.code == 72 {
            self.close();
            let kind = self.whole(pair).unwrap_or_default();
            self.damaged |= !(1..=4).contains(&kind);
            self.kept += 1;
            self.edge = Some(Open {
                kind,
                ..Open::default()
            });
            return;
        }
        let Some(kind) = self.edge.as_ref().map(|edge| edge.kind) else {
            return;
        };
        let place = match (kind, pair.code) {
            (1..=3, 10) => 0,
            (1..=3, 20) => 1,
            (1 | 3, 11) => 2,
            (1 | 3, 21) => 3,
            (2 | 3, 40) => 4,
            (2 | 3, 50) => 5,
            (2 | 3, 51) => 6,
            (2 | 3, 73) => {
                let value = self.whole(pair);
                if let Some(edge) = &mut self.edge {
                    edge.counterclockwise = value.map(|value| value != 0);
                }
                return;
            }
            (4, 94) => {
                let value = self.whole(pair);
                if let Some(edge) = &mut self.edge {
                    edge.degree = value.unwrap_or_default();
                }
                return;
            }
            (4, 10 | 20 | 40 | 42) => {
                if let (Some(value), Some(edge)) = (self.number(pair), &mut self.edge) {
                    match pair.code {
                        40 => edge.knots.push(value),
                        42 => edge.weights.push(value),
                        code => put(&mut edge.points, code, value),
                    }
                }
                return;
            }
            (4, 11) => {
                if let Some(edge) = &mut self.edge {
                    edge.fit = true;
                }
                return;
            }
            _ => return,
        };
        let value = self.number(pair);
        if let Some(to) = (self.edge.as_mut()).and_then(|edge| edge.values.get_mut(place)) {
            *to = value;
        }
    }

    /// The edge being read is whole.
    fn close(&mut self) {
        let Some(open) = self.edge.take() else {
            return;
        };
        match (open.edge(), self.loops.last_mut()) {
            (Some(edge), Some(Raw::Edges(edges))) => edges.push(edge),
            _ => self.damaged = true,
        }
    }

    /// The hatch read, with its extrusion.
    pub(crate) fn end(mut self, ext: [f64; 3]) -> Read {
        self.close();
        if self.kept > self.most {
            return Read {
                definition: None,
                left: None,
            };
        }
        let left = Some(self.most - self.kept);
        let definition = (!self.damaged).then(|| self.definition(ext)).flatten();
        Read { definition, left }
    }

    fn definition(self, ext: [f64; 3]) -> Option<Definition> {
        let counting = counting(&self.loops);
        let mut loops = Vec::with_capacity(self.loops.len());
        for raw in self.loops {
            loops.extend(match raw {
                Raw::Corners(corners) => round_corners(&corners)?,
                Raw::Edges(edges) => Some(round_edges(edges, counting)?),
            });
        }
        if loops.is_empty() {
            return None;
        }
        let filling = match (self.gradient, self.solid) {
            (true, _) => Filling::Untold,
            (false, true) => Filling::Solid,
            (false, false) if self.families.is_empty() => Filling::Untold,
            (false, false) => {
                let families = self.families.iter().map(Told::family);
                Filling::Lines(families.collect::<Option<_>>()?)
            }
        };
        let style = match self.style {
            1 => Style::Outermost,
            2 => Style::All,
            _ => Style::Odd,
        };
        Some(Definition {
            loops,
            style,
            filling,
            ext,
        })
    }
}

/// Puts a value of group code 10, 20 or 42 among the corners: each 10 begins one.
fn put(corners: &mut Vec<Corner>, code: i32, value: f64) {
    match (code, corners.last_mut()) {
        (10, _) => corners.push(Corner {
            x: value,
            y: None,
            bulge: 0.0,
        }),
        (20, Some(last)) => last.y = Some(value),
        (42, Some(last)) => last.bulge = value,
        _ => {}
    }
}

/// The points of the corners; none: one lacks its half.
fn points(corners: &[Corner]) -> Option<Vec<Point>> {
    (corners.iter())
        .map(|corner| {
            Some(Point {
                x: corner.x,
                y: corner.y?,
            })
        })
        .collect()
}

impl Open {
    /// The edge; none: a number is missing, or its spline does not hold together.
    fn edge(self) -> Option<Edge> {
        let [x0, y0, x1, y1, size, from, to] = self.values;
        let first = || Some(Point { x: x0?, y: y0? });
        let second = || Some(Point { x: x1?, y: y1? });
        Some(match self.kind {
            1 => Edge::Line(first()?, second()?),
            4 => {
                let points = points(&self.points)?;
                let found = spline(self.degree, self.knots, points, self.weights, self.fit);
                Edge::Spline(Box::new(found.ok()?))
            }
            kind => {
                let (major, ratio) = match kind {
                    2 => (Point { x: size?, y: 0.0 }, 1.0),
                    _ => (second()?, size?),
                };
                Edge::Turn(Turn {
                    center: first()?,
                    major,
                    ratio,
                    from: from?,
                    to: to?,
                    counterclockwise: self.counterclockwise?,
                })
            }
        })
    }
}

impl Edge {
    fn step(self, counting: Counting) -> Option<(Point, Step)> {
        Some(match self {
            Edge::Line(start, end) => (start, Step::Line(end)),
            Edge::Turn(turn) => {
                let arc = turn.arc(counting);
                (arc.at(arc.t0), Step::Arc(arc))
            }
            Edge::Spline(spline) => (spline.first()?, Step::Spline(spline)),
        })
    }

    /// Where it begins and ends.
    fn ends(&self, counting: Counting) -> Option<[Point; 2]> {
        Some(match self {
            Edge::Line(start, end) => [*start, *end],
            Edge::Turn(turn) => {
                let arc = turn.arc(counting);
                [arc.at(arc.t0), arc.end]
            }
            Edge::Spline(spline) => [spline.first()?, spline.last()?],
        })
    }
}

impl Turn {
    /// The arc in the direction it runs: clockwise by a minor axis on the other side.
    fn arc(&self, counting: Counting) -> Arc {
        let side = if self.counterclockwise { 1.0 } else { -1.0 };
        let sign = match self.counterclockwise || counting.clockwise {
            true => 1.0,
            false => -1.0,
        };
        // A whole turn stays one, so the angles are reduced first: 360 is 0.
        let angle = |degrees: f64| {
            let angle = (sign * degrees).rem_euclid(360.0).to_radians();
            match counting.about_center && self.ratio != 0.0 {
                true => (angle.sin() / self.ratio.abs()).atan2(angle.cos()),
                false => angle,
            }
        };
        let (t0, t1) = (angle(self.from), angle(self.to));
        let mut swept = sweep(t0, t1, TAU);
        if swept < ROUNDED_TURN && (self.to - self.from).abs() > 180.0 {
            swept = TAU;
        }
        let mut arc = Arc {
            c: self.center,
            u: self.major,
            v: scale(perp(self.major), side * self.ratio),
            t0,
            sweep: swept,
            end: self.center,
        };
        arc.end = arc.at(t0 + swept);
        arc
    }
}

/// How the angles of a hatch are counted: of the four ways the one that brings the ends of the edges
/// nearest to each other, of equal ones the first.
fn counting(loops: &[Raw]) -> Counting {
    let ways = [(false, false), (false, true), (true, false), (true, true)];
    let ways = ways.map(|(clockwise, about_center)| Counting {
        clockwise,
        about_center,
    });
    let edges = || {
        loops.iter().filter_map(|raw| match raw {
            Raw::Edges(edges) => Some(edges),
            Raw::Corners(_) => None,
        })
    };
    let size: f64 = (edges().flatten())
        .map(|edge| match edge {
            Edge::Turn(turn) => len(turn.major),
            Edge::Line(..) | Edge::Spline(_) => 0.0,
        })
        .sum();
    let apart = |counting: Counting| -> f64 {
        let mut sum = 0.0;
        for edges in edges() {
            let mut before = edges.last().and_then(|edge| edge.ends(counting));
            for edge in edges {
                let ends = edge.ends(counting);
                if let (Some([_, end]), Some([start, _])) = (before, ends) {
                    sum += dist(end, start);
                }
                before = ends;
            }
        }
        sum
    };
    let [first, others @ ..] = ways;
    let mut best = (apart(first), first);
    // With no curve all four are one.
    for way in others.into_iter().filter(|_| size > 0.0) {
        let sum = apart(way);
        if sum + size * ALIKE < best.0 {
            best = (sum, way);
        }
    }
    best.1
}

/// The loop of a polyline, closed whatever it says. The outer none: it has no corner, or one lacks its
/// half; the inner: all of them are one point.
fn round_corners(corners: &[Corner]) -> Option<Option<Loop>> {
    let points = points(corners)?;
    let start = *points.first()?;
    let next = points.iter().cycle().skip(1);
    let steps: Vec<Step> = (corners.iter().zip(&points).zip(next))
        .filter_map(|((corner, a), b)| bulged(*a, *b, corner.bulge))
        .collect();
    Some((!steps.is_empty()).then_some(Loop { start, steps }))
}

/// The loop of the edges in their order, each begun where it says, with a straight side where the last
/// one ended elsewhere: so no gap, and no edge written backward, opens the loop.
fn round_edges(edges: Vec<Edge>, counting: Counting) -> Option<Loop> {
    let mut found: Option<(Loop, Point)> = None;
    let apart = |a: Point, b: Point| dist(a, b) > ALIKE * (len(a) + len(b));
    for edge in edges {
        let [begin, end] = edge.ends(counting)?;
        let (_, step) = edge.step(counting)?;
        let (own, at) = found.get_or_insert_with(|| {
            let steps = Vec::new();
            (
                Loop {
                    start: begin,
                    steps,
                },
                begin,
            )
        });
        if apart(*at, begin) {
            own.steps.push(Step::Line(begin));
        }
        own.steps.push(step);
        *at = end;
    }
    let (mut own, at) = found?;
    if apart(at, own.start) {
        own.steps.push(Step::Line(own.start));
    }
    Some(own)
}

impl Told {
    /// The family; none: a number is missing, its step runs along its line, or its period is no number.
    fn family(&self) -> Option<Family> {
        let [angle, x, y, dx, dy] = self.values;
        let (sin, cos) = angle?.rem_euclid(360.0).to_radians().sin_cos();
        let way = Point { x: cos, y: sin };
        let step = Point { x: dx?, y: dy? };
        if cross(way, step).abs() <= ALONG * len(step) {
            return None;
        }
        let period: f64 = self.lengths.iter().map(|length| length.abs()).sum();
        if !period.is_finite() {
            return None;
        }
        let whole = !self.lengths.iter().any(|length| *length < 0.0);
        Some(Family {
            way,
            base: Point { x: x?, y: y? },
            step,
            dashes: (!whole).then(|| Dashes {
                period,
                marks: marks(&self.lengths, period),
            }),
        })
    }
}

/// The dashes and dots of lengths, below 0 a gap, neighbors with no gap between them as one: the first
/// begins before the origin where the last runs up to it.
fn marks(lengths: &[f64], period: f64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut at = 0.0;
    let mut gap = true;
    for length in lengths {
        if *length >= 0.0 {
            match out.last_mut().filter(|_| !gap) {
                Some((_, last)) => *last += length,
                None => out.push((at, *length)),
            }
        }
        gap = *length < 0.0;
        at += length.abs();
    }
    let begins = lengths.first().is_some_and(|length| *length >= 0.0);
    if !gap && begins && out.len() > 1 {
        let last = out.pop();
        if let (Some((start, length)), Some(first)) = (last, out.first_mut()) {
            *first = (start - period, length + first.1);
        }
    }
    out
}

/// How much the hatches of a drawing take at the most: their own, so that they cost it no text.
#[cfg(feature = "guest")]
#[derive(Debug, Clone, Copy)]
pub(crate) struct Most {
    /// The pieces of the loops, each insert anew, the beginning and the close of a loop among them.
    pub(crate) pieces: usize,
    /// The lines and dashes of one hatch, and of all.
    pub(crate) own: usize,
    pub(crate) all: usize,
    /// A chord against a family or a point, a crossing, two loops of a solid that the reader or the
    /// drawer compares.
    pub(crate) work: usize,
}

#[cfg(feature = "guest")]
pub(crate) const MOST: Most = Most {
    pieces: 1_000_000,
    own: 100_000,
    all: 100_000,
    work: 20_000_000,
};

/// The most crossings held of one family.
#[cfg(feature = "guest")]
const CROSSINGS: f64 = 400_000.0;
/// The most pieces of one path of lines or of an outline.
#[cfg(feature = "guest")]
const PIECES: usize = 1_000;
/// The length of a dot, points.
#[cfg(feature = "guest")]
const DOT: f64 = 0.01;
/// Lengths under this are none, points: a number of the page has four decimals.
#[cfg(feature = "guest")]
const LEAST: f64 = 1.0e-4;
/// The part of its area the lines of a hatch cover at the most.
#[cfg(feature = "guest")]
const COVERED: f64 = 1.0 / 3.0;
/// From here on not every whole number is an `f64`.
#[cfg(feature = "guest")]
const WHOLE: f64 = (1u64 << 52) as f64;

/// A hatch on the page, points.
#[cfg(feature = "guest")]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hatched {
    pub(crate) shown: Shown,
    /// The box round its loops.
    pub(crate) around: Bbox,
    pub(crate) parts: Vec<Part>,
    /// Why it is shown by its outline alone; none: it is not, or the drawing asks for it.
    pub(crate) hollow: Option<Hollow>,
}

/// Why a hatch is shown by its outline alone.
#[cfg(feature = "guest")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hollow {
    /// The file does not hold its pattern, or its colors.
    Untold,
    /// Past a bound.
    Many,
}

#[cfg(feature = "guest")]
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Part {
    /// Of the boundary, where there is no more to show.
    Outline(Path),
    Solid(Path),
    /// Of the lines of the pattern, a piece each a move and a line.
    Lines(Rank, Path),
}

/// What the drawer goes by at a line of a pattern.
#[cfg(feature = "guest")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Rank {
    /// The pieces are dashes and dots.
    pub(crate) dashes: bool,
    /// The widest line, ten-thousandths of a point, at which these still leave two thirds of the area
    /// free with all that is shown before them; none: they are always shown.
    pub(crate) widest: Option<u32>,
}

/// Why a hatch is not made as the file has it.
#[cfg(feature = "guest")]
enum Cut {
    Stopped,
    /// Too many lines for one hatch.
    Own,
    /// Too many for the drawing.
    All,
    /// Too much work for the drawing.
    Work,
    /// The map leaves nothing between its lines.
    Damaged,
}

#[cfg(feature = "guest")]
impl From<ShapeError> for Cut {
    fn from(_: ShapeError) -> Cut {
        Cut::Work
    }
}

/// A family on the page.
#[cfg(feature = "guest")]
struct Lines<'a> {
    way: Point,
    base: Point,
    /// How far one line is from the next, and how far its origin runs along it.
    apart: f64,
    along: f64,
    /// The period and the marks, and what a length along a line is to be multiplied by.
    dashes: Option<&'a Dashes>,
    grown: f64,
}

/// Where a line of a family crosses a loop.
#[cfg(feature = "guest")]
struct Crossing {
    line: i64,
    at: f64,
    of: usize,
}

/// A part of a line within the area.
#[cfg(feature = "guest")]
struct Stretch {
    line: i64,
    from: f64,
    to: f64,
}

#[cfg(feature = "guest")]
impl Style {
    /// Whether a place with so many loops round it is hatched.
    fn holds(self, round: usize) -> bool {
        match self {
            Style::Odd => round % 2 == 1,
            Style::Outermost => round == 1,
            Style::All => round > 0,
        }
    }
}

/// The making of the hatches of one drawing.
#[cfg(feature = "guest")]
struct Making<'a> {
    most: Most,
    passes: &'a Passes,
    work: Budget,
    lines: f64,
    /// No later hatch gets its lines; none gets more than its outline.
    unlined: bool,
    idle: bool,
}

#[cfg(feature = "guest")]
impl DxfDrawing {
    /// The hatches in points, a drawing unit `f` points long, but for those of a dimension that is
    /// `gone`, and the number of those left out; none where `passes` ended it.
    pub(crate) fn hatched(
        &self,
        f: f64,
        gone: impl Fn(usize) -> bool,
        most: Most,
        passes: &Passes,
    ) -> Option<(Vec<Hatched>, usize)> {
        let mut making = Making {
            most,
            passes,
            work: Budget::new(most.work),
            lines: 0.0,
            unlined: false,
            idle: false,
        };
        let up = Map {
            a: f,
            d: f,
            ..Map::ID
        };
        let mut pieces = Budget::new(most.pieces);
        let mut ended = false;
        let mut out = Vec::new();
        let mut left_out = 0;
        for hatch in &self.aside.hatches {
            if !passes.go_on() {
                return None;
            }
            if hatch.of.is_some_and(&gone) {
                continue;
            }
            let definition = self.aside.definitions.get(hatch.definition);
            let Some(definition) = definition.filter(|_| !ended) else {
                left_out += 1;
                continue;
            };
            let loops = match self.loops(definition, hatch, f, &mut pieces, passes) {
                Ok(loops) => loops?,
                Err(error) => {
                    ended = matches!(error, ShapeError::TooLarge { .. });
                    left_out += 1;
                    continue;
                }
            };
            let mut around = Bbox::of_points([]);
            for path in &loops {
                widen(&mut around, path);
            }
            let made = match &definition.filling {
                _ if self.aside.hollow => Err(None),
                Filling::Untold => Err(Some(Hollow::Untold)),
                _ if making.idle => Err(Some(Hollow::Many)),
                Filling::Solid => Ok(making.solid(definition.style, &loops)),
                Filling::Lines(_) if making.unlined => Err(Some(Hollow::Many)),
                Filling::Lines(families) => {
                    let map = up.after(&hatch.map);
                    Ok(making.pattern(families, definition.style, &loops, &map))
                }
            };
            let (parts, hollow) = match made {
                Ok(Ok(parts)) => (parts, None),
                Ok(Err(Cut::Stopped)) => return None,
                Ok(Err(Cut::Damaged)) => {
                    left_out += 1;
                    continue;
                }
                Ok(Err(cut)) => {
                    making.unlined |= matches!(cut, Cut::All);
                    making.idle |= matches!(cut, Cut::Work);
                    (outline(&loops), Some(Hollow::Many))
                }
                Err(hollow) => (outline(&loops), hollow),
            };
            out.push(Hatched {
                shown: hatch.shown,
                around,
                parts,
                hollow,
            });
        }
        Some((out, left_out))
    }

    /// The loops of a hatch in points, each a closed path; none where `passes` ended them.
    fn loops(
        &self,
        definition: &Definition,
        hatch: &Hatch,
        f: f64,
        pieces: &mut Budget,
        passes: &Passes,
    ) -> Result<Option<Vec<Path>>, ShapeError> {
        let mut out = Vec::with_capacity(definition.loops.len());
        for own in &definition.loops {
            // The close, and the points of a spline, which every insert goes through anew.
            pieces.take(1)?;
            for step in &own.steps {
                if let Step::Spline(spline) = step {
                    pieces.take(spline.ctrl.len())?;
                }
            }
            let path = DxfPath {
                group: 0,
                shown: hatch.shown,
                dashed: SOLID,
                start: hatch.map.apply(own.start),
                steps: own
                    .steps
                    .iter()
                    .map(|step| step.mapped(&hatch.map))
                    .collect(),
                closed: true,
            };
            match self.path(&path, f, pieces, passes) {
                Ok(Some(path)) => out.push(path),
                Ok(None) => return Ok(None),
                Err(error) => {
                    // One out of range ends at its first step, but all of them were gone through.
                    pieces.take(own.steps.len())?;
                    return Err(error);
                }
            }
        }
        Ok(Some(out))
    }
}

/// The boundary in paths of no more than [`PIECES`], cut between the loops, a longer loop between its
/// pieces.
#[cfg(feature = "guest")]
fn outline(loops: &[Path]) -> Vec<Part> {
    let mut out = Vec::new();
    let mut now: Vec<Segment> = Vec::new();
    for Path(own) in loops {
        if now.len() + own.len() > PIECES && !now.is_empty() {
            out.push(Part::Outline(Path(std::mem::take(&mut now))));
        }
        if own.len() <= PIECES {
            now.extend(own);
            continue;
        }
        let Some(&Segment::MoveTo(start)) = own.first() else {
            continue;
        };
        let mut at = start;
        for segment in own {
            if now.len() == PIECES {
                out.push(Part::Outline(Path(std::mem::take(&mut now))));
                now.push(Segment::MoveTo(at));
            }
            let segment = match *segment {
                Segment::Close => Segment::LineTo(start),
                segment => segment,
            };
            if let Segment::MoveTo(p) | Segment::LineTo(p) | Segment::CurveTo(_, _, p) = segment {
                at = p;
            }
            now.push(segment);
        }
        out.push(Part::Outline(Path(std::mem::take(&mut now))));
    }
    if !now.is_empty() {
        out.push(Part::Outline(Path(now)));
    }
    out
}

/// The middle of the first piece of a loop.
#[cfg(feature = "guest")]
fn first_middle(path: &Path) -> Option<Point> {
    let mut segments = path.0.iter();
    let Some(&Segment::MoveTo(a)) = segments.next() else {
        return None;
    };
    Some(match *segments.next()? {
        Segment::MoveTo(b) | Segment::LineTo(b) => scale(add(a, b), 0.5),
        Segment::CurveTo(b, c, d) => {
            let middle = |[a, b, c, d]: [f64; 4]| (a + 3.0 * (b + c) + d) / 8.0;
            Point {
                x: middle([a.x, b.x, c.x, d.x]),
                y: middle([a.y, b.y, c.y, d.y]),
            }
        }
        Segment::Close => a,
    })
}

/// How many pairs so many loops make.
#[cfg(feature = "guest")]
fn pairs(count: usize) -> usize {
    count.saturating_mul(count.saturating_sub(1)) / 2
}

/// By how much one side of a solid has to be the longer here to be so for the drawer too, points: the
/// engine joins the rings of a fill to within 0.01, and a number of the page has four decimals.
#[cfg(feature = "guest")]
const LONGER: f64 = 0.1;

/// What a solid is charged for the drawer of a page of lines, which asks whether one of its loops lies
/// in another (`rounds` in `crates/ifpdf-view-drawing/src/fills.rs`): along the longer side of all, for
/// each loop, those that begin no later and end no sooner than it begins. Loops one in the other make
/// [`pairs`], loops side by side next to none. The drawer counts so along both sides and takes the
/// cheaper, so of loops that neither cross nor touch it asks no more than this. Loops that cross the
/// engine cuts into many more rings than there were loops, and those are not charged. The boxes of the
/// drawer hold the control points of the curves or a part of them: where the box round the curves,
/// `boxes`, and the one round their control points do not both say which side is longer, the greater
/// number counts.
#[cfg(feature = "guest")]
fn asked_by_the_drawer(loops: &[Path], boxes: &[Bbox]) -> usize {
    let held: Vec<Bbox> = (loops.iter())
        .map(|path| {
            let mut points = Vec::with_capacity(path.0.len());
            for segment in &path.0 {
                match *segment {
                    Segment::MoveTo(p) | Segment::LineTo(p) => points.push(p),
                    Segment::CurveTo(p1, p2, p3) => points.extend([p1, p2, p3]),
                    Segment::Close => {}
                }
            }
            Bbox::of_points(&points)
        })
        .collect();
    let sides = |boxes: &[Bbox]| {
        let corners = |b: &Bbox| [Point { x: b.x0, y: b.y0 }, Point { x: b.x1, y: b.y1 }];
        let whole = Bbox::of_points(&boxes.iter().flat_map(corners).collect::<Vec<_>>());
        [whole.x1 - whole.x0, whole.y1 - whole.y0]
    };
    let ([least_x, least_y], [most_x, most_y]) = (sides(boxes), sides(&held));
    let along = |sides: fn(&Bbox) -> (f64, f64)| -> usize {
        let (mut from, mut to): (Vec<f64>, Vec<f64>) = held.iter().map(sides).unzip();
        from.sort_by(f64::total_cmp);
        to.sort_by(f64::total_cmp);
        (from.iter())
            .map(|at| {
                let begun = from.partition_point(|other| other <= at);
                let ended = to.partition_point(|other| other < at);
                begun.saturating_sub(ended + 1)
            })
            .sum()
    };
    let (x, y) = (|| along(|b| (b.x0, b.x1)), || along(|b| (b.y0, b.y1)));
    if least_x > most_y + LONGER {
        x()
    } else if least_y > most_x + LONGER {
        y()
    } else {
        x().max(y())
    }
}

#[cfg(feature = "guest")]
impl Making<'_> {
    fn going(&self) -> Result<(), Cut> {
        match self.passes.go_on() {
            true => Ok(()),
            false => Err(Cut::Stopped),
        }
    }

    /// The path of a solid: of its loops those the style lets bound it, by how many lie round each.
    fn solid(&mut self, style: Style, loops: &[Path]) -> Result<Vec<Part>, Cut> {
        let boxes: Vec<Bbox> = (loops.iter())
            .map(|path| {
                let mut around = Bbox::of_points([]);
                widen(&mut around, path);
                around
            })
            .collect();
        // Of the odd style no loop is compared here, but the drawer looks how many are round each.
        let all = (pairs(loops.len()), boxes.as_slice());
        let (most_round, (work, compared)) = match style {
            Style::Odd => (usize::MAX, (asked_by_the_drawer(loops, &boxes), &[][..])),
            Style::Outermost => (1, all),
            Style::All => (0, all),
        };
        self.work.take(work)?;
        let mut out = Vec::new();
        for (i, own) in loops.iter().enumerate() {
            let mut round = 0;
            let middle = first_middle(own).unwrap_or(Point { x: 0.0, y: 0.0 });
            for (j, (path, b)) in loops.iter().zip(compared).enumerate() {
                self.going()?;
                let near =
                    b.x0 <= middle.x && middle.x <= b.x1 && b.y0 <= middle.y && middle.y <= b.y1;
                if i != j && near && self.lies_in(middle, path)? {
                    round += 1;
                    if round > most_round {
                        break;
                    }
                }
            }
            if round <= most_round {
                out.extend(&own.0);
            }
        }
        // Of loops one on the other each lies in the other.
        Ok(match out.is_empty() {
            true => outline(loops),
            false => vec![Part::Solid(Path(out))],
        })
    }

    /// Whether a point lies within a loop, by the even-odd rule.
    fn lies_in(&mut self, point: Point, path: &Path) -> Result<bool, Cut> {
        let mut inside = false;
        let passes = self.passes;
        walk(path, &mut self.work, &mut |a, b| {
            passes.go_on();
            if (a.y <= point.y) != (b.y <= point.y) {
                let x = a.x + (b.x - a.x) * (point.y - a.y) / (b.y - a.y);
                inside ^= x > point.x;
            }
        })?;
        match passes.ended() {
            true => Err(Cut::Stopped),
            false => Ok(inside),
        }
    }

    /// The lines of a pattern in the area. All are counted before one is made.
    fn pattern(
        &mut self,
        families: &[Family],
        style: Style,
        loops: &[Path],
        map: &Map,
    ) -> Result<Vec<Part>, Cut> {
        let mut found: Vec<(Lines, Vec<Stretch>)> = Vec::new();
        let mut count = 0.0;
        let mut inside = vec![false; loops.len()];
        for family in families {
            let lines = Lines::of(family, map).ok_or(Cut::Damaged)?;
            let crossings = self.crossings(&lines, loops)?;
            let mut stretches: Vec<Stretch> = Vec::new();
            let (mut round, mut from) = (0_usize, None);
            for Crossing { line, at, of } in crossings {
                self.going()?;
                let was = style.holds(round);
                if let Some(inside) = inside.get_mut(of) {
                    *inside = !*inside;
                    round = if *inside { round + 1 } else { round - 1 };
                }
                match (was, style.holds(round)) {
                    (false, true) => from = Some(at),
                    (true, false) => {
                        let Some(from) = from.take().filter(|from| at - from > LEAST) else {
                            continue;
                        };
                        match stretches.last_mut() {
                            // Two loops touch here: the line goes on.
                            Some(last) if last.line == line && from - last.to < LEAST => {
                                last.to = at
                            }
                            _ => stretches.push(Stretch { line, from, to: at }),
                        }
                    }
                    _ => {}
                }
            }
            for stretch in &stretches {
                self.going()?;
                count += lines.count(stretch);
            }
            // Whatever is no number is too many.
            if !matches!(
                count.partial_cmp(&(self.most.own as f64)),
                Some(Less | Equal)
            ) {
                return Err(Cut::Own);
            }
            found.push((lines, stretches));
        }
        if self.lines + count > self.most.all as f64 {
            return Err(Cut::All);
        }
        self.lines += count;

        let measure = Measure::of(found.iter().map(|(lines, _)| lines));
        let mut ranks: BTreeMap<Rank, Vec<[Point; 2]>> = BTreeMap::new();
        for (lines, stretches) in &found {
            // One in the middle of the area, always shown, so that a small area is not empty.
            let middle = stretches.get(stretches.len() / 2).map_or(0, |s| s.line);
            for stretch in stretches {
                let rank = Rank {
                    dashes: lines.dashes.is_some(),
                    widest: match stretch.line - middle {
                        0 => None,
                        away => measure.widest(away.trailing_zeros()),
                    },
                };
                let pieces = ranks.entry(rank).or_default();
                lines.pieces(stretch, self.passes, pieces);
                self.going()?;
            }
        }
        let mut out = Vec::new();
        for (rank, mut pieces) in ranks {
            gather(&mut pieces, &mut |pieces| {
                let segments = pieces.iter();
                let segments =
                    segments.flat_map(|[a, b]| [Segment::MoveTo(*a), Segment::LineTo(*b)]);
                out.push(Part::Lines(rank, Path(segments.collect())));
            });
        }
        Ok(out)
    }

    /// Where the lines of a family cross the loops, line by line and in order along each. A chord
    /// crosses those from its lower end up to but not its higher, so a corner two chords share is
    /// counted once, and every loop crosses every line an even number of times.
    fn crossings(&mut self, lines: &Lines, loops: &[Path]) -> Result<Vec<Crossing>, Cut> {
        let mut out: Vec<Crossing> = Vec::new();
        let passes = self.passes;
        for (of, path) in loops.iter().enumerate() {
            let before = out.len();
            let mut over = false;
            walk(path, &mut self.work, &mut |a, b| {
                if over || !passes.go_on() {
                    return;
                }
                let ([va, sa], [vb, sb]) = (lines.place(a), lines.place(b));
                let (low, high) = (va.min(vb).ceil(), va.max(vb).ceil());
                let held = out.len() as f64 + (high - low);
                over = !(low.abs() < WHOLE && high.abs() < WHOLE && held <= CROSSINGS);
                if over {
                    return;
                }
                for line in low as i64..high as i64 {
                    let at = sa + (sb - sa) * ((line as f64 - va) / (vb - va));
                    out.push(Crossing { line, at, of });
                    passes.go_on();
                }
            })?;
            if passes.ended() {
                return Err(Cut::Stopped);
            }
            // Those of a loop that goes over were made too.
            self.work.take(out.len() - before)?;
            if over {
                return Err(Cut::Own);
            }
        }
        out.sort_by(|a, b| a.line.cmp(&b.line).then(a.at.total_cmp(&b.at)));
        Ok(out)
    }
}

#[cfg(feature = "guest")]
impl Lines<'_> {
    /// The family on the other side of `map`; none: its lines fall together there.
    fn of<'a>(family: &'a Family, map: &Map) -> Option<Lines<'a>> {
        let way = map.vec(family.way);
        let (grown, way) = (len(way), unit(way)?);
        let step = map.vec(family.step);
        let apart = cross(way, step);
        (apart.is_finite() && apart.abs() > ALONG * len(step)).then_some(Lines {
            way,
            base: map.apply(family.base),
            apart,
            along: dot(way, step),
            dashes: family.dashes.as_ref(),
            grown,
        })
    }

    /// The line a point lies on, whole for one of the family, and where on it, from the base on.
    fn place(&self, p: Point) -> [f64; 2] {
        let from = sub(p, self.base);
        [cross(self.way, from) / self.apart, dot(self.way, from)]
    }

    /// The lines and dashes of a stretch at the most; without end where it is so far from the base
    /// that its periods cannot be told apart.
    fn count(&self, stretch: &Stretch) -> f64 {
        self.dashes.map_or(1.0, |dashes| {
            let [from, to] = [stretch.from, stretch.to].map(|at| at / (dashes.period * self.grown));
            match from.abs() < WHOLE && to.abs() < WHOLE {
                true => (to - from + 2.0) * dashes.marks.len() as f64,
                false => f64::INFINITY,
            }
        })
    }

    fn pieces(&self, stretch: &Stretch, passes: &Passes, out: &mut Vec<[Point; 2]>) {
        let line = stretch.line as f64;
        // Where a line stands beside the base, for its own origin may lie far off.
        let foot = add(self.base, scale(perp(self.way), self.apart * line));
        let mut put = |from: f64, to: f64| {
            out.push([from, to].map(|at| add(foot, scale(self.way, at))));
        };
        let Some(dashes) = self.dashes else {
            put(stretch.from, stretch.to);
            return;
        };
        let period = dashes.period * self.grown;
        // Within one period, so that each turn is a whole number of its own.
        let begin = (self.along * line).rem_euclid(period);
        let mut turn = ((stretch.from - begin) / period - 1.0).ceil();
        let last = ((stretch.to - begin) / period + 1.0).floor();
        while turn <= last {
            for (start, length) in &dashes.marks {
                if !passes.go_on() {
                    return;
                }
                let start = begin + turn * period + start * self.grown;
                if *length == 0.0 {
                    if (stretch.from..=stretch.to).contains(&start) {
                        put(start, start + DOT);
                    }
                    continue;
                }
                let from = start.max(stretch.from);
                let to = (start + length * self.grown).min(stretch.to);
                if to - from > LEAST {
                    put(from, to);
                }
            }
            turn += 1.0;
        }
    }
}

/// How much of its area a hatch covers, by the width of its lines: never more than all its lines
/// whole, nor than its dashes with a round end each.
#[cfg(feature = "guest")]
struct Measure {
    /// In a unit of area the length of its lines, that of their dashes, and the number of these.
    lines: f64,
    dashes: f64,
    ends: f64,
}

#[cfg(feature = "guest")]
impl Measure {
    fn of<'a, 'b: 'a>(families: impl Iterator<Item = &'a Lines<'b>>) -> Measure {
        let mut out = Measure {
            lines: 0.0,
            dashes: 0.0,
            ends: 0.0,
        };
        for family in families {
            let dense = 1.0 / family.apart.abs();
            out.lines += dense;
            let (part, ends) = family.dashes.map_or((1.0, 0.0), |dashes| {
                let long: f64 = dashes.marks.iter().map(|(_, length)| length).sum();
                let count = dashes.marks.len() as f64;
                (long / dashes.period, count / (dashes.period * family.grown))
            });
            out.dashes += dense * part;
            out.ends += dense * ends;
        }
        out
    }

    /// The widest line at which every 2^`rank`-th line of the hatch covers [`COVERED`] of its area,
    /// rounded down to three digits, as [`Rank::widest`] has it.
    fn widest(&self, rank: u32) -> Option<u32> {
        const POINT: f64 = 10_000.0;
        let most = COVERED * f64::from(rank).exp2();
        let root = (self.dashes * self.dashes + 4.0 * self.ends * most).sqrt();
        let width = (most / self.lines).max(2.0 * most / (self.dashes + root));
        if width > 1_000.0 {
            return None;
        }
        let width = (width * POINT).floor() as u32;
        let mut digit = 1;
        while width / digit >= 1_000 {
            digit *= 10;
        }
        // Under a hundredth of a point no line is.
        Some(if width < 100 {
            0
        } else {
            width / digit * digit
        })
    }
}

/// Hands the pieces on in bunches of no more than [`PIECES`], each of one place: halved along the
/// longer side of the box round their middles until they are few enough.
#[cfg(feature = "guest")]
fn gather(pieces: &mut [[Point; 2]], out: &mut impl FnMut(&[[Point; 2]])) {
    if pieces.len() <= PIECES {
        if !pieces.is_empty() {
            out(pieces);
        }
        return;
    }
    let middle = |[a, b]: &[Point; 2]| add(*a, *b);
    let b = Bbox::of_points(&pieces.iter().map(middle).collect::<Vec<_>>());
    match b.x1 - b.x0 > b.y1 - b.y0 {
        true => pieces.sort_by(|a, b| middle(a).x.total_cmp(&middle(b).x)),
        false => pieces.sort_by(|a, b| middle(a).y.total_cmp(&middle(b).y)),
    }
    let half = pieces.len() / 2;
    let (one, other) = pieces.split_at_mut(half);
    gather(one, out);
    gather(other, out);
}

#[cfg(all(test, feature = "guest"))]
pub(crate) mod tests {
    use super::*;
    use crate::read_dxf;

    /// The drawing of these entities, their pairs written `code value` between commas.
    fn drawn(entities: &str) -> DxfDrawing {
        let text = format!("0 SECTION,2 ENTITIES,{entities},0 ENDSEC,0 EOF");
        let pairs = text.split(',').map(|pair| {
            let (code, value) = pair.split_once(' ').expect("a code and its value");
            format!("{code}\n{value}\n")
        });
        read_dxf(pairs.collect::<String>().as_bytes()).expect("a drawing")
    }

    /// The start of each loop, then of each curve its middle, and the end of each step.
    fn drawn_through(definition: &Definition) -> Vec<Vec<[f64; 2]>> {
        let pair = |p: Point| [p.x, p.y];
        let through = |own: &Loop| {
            let steps = own.steps.iter().flat_map(|step| match step {
                Step::Line(end) => vec![*end],
                Step::Arc(arc) => vec![arc.at(arc.t0 + arc.sweep / 2.0), arc.end],
                Step::Spline(spline) => {
                    let (span, from, to) = spline.spans().next().expect("a span");
                    let end = spline.last().expect("an end");
                    vec![spline.at(span, (from + to) / 2.0), end]
                }
            });
            let steps: Vec<Point> = steps.collect();
            ([own.start].into_iter().chain(steps)).map(pair).collect()
        };
        definition.loops.iter().map(through).collect()
    }

    /// A hatch is read by the place of its codes, for the same ones are an elevation, corners, centers,
    /// ends and seeds. Its curves run the way the ends of their neighbors say, whichever way the angles
    /// of the clockwise ones are counted; an edge written backward has a straight side to it. Spoiled in
    /// one place it is left out, and the drawing opens.
    #[test]
    fn a_hatch_is_read_in_order() {
        let sources = "97 2,330 1F,330 2A";
        let polyline = format!(
            "92 7,72 1,73 1,93 4,10 0,20 0,10 10,20 0,42 1,10 10,20 10,10 0,20 10,{sources}"
        );
        // A side with an arc counterclockwise and one with a clockwise.
        let arcs = |[from, to]: [f64; 2]| {
            format!(
                "92 1,93 4,72 1,10 0,20 20,11 10,21 20,72 2,10 10,20 25,40 5,50 270,51 90,73 1,\
                 72 1,10 10,20 30,11 0,21 30,72 2,10 0,20 25,40 5,50 {from},51 {to},73 0,{sources}"
            )
        };
        // From the parameter of 30 degrees clockwise to that of 210; its ends by the ellipse itself.
        let (cos, sin) = (30_f64.to_radians().cos(), 30_f64.to_radians().sin());
        let half = |[from, to]: [f64; 2]| {
            format!(
                "92 1,93 2,72 3,10 30,20 0,11 10,21 0,40 0.5,50 {from},51 {to},73 0,\
                 72 1,10 {},20 {},11 {},21 {},{sources}",
                30.0 - 10.0 * cos,
                -5.0 * sin,
                30.0 + 10.0 * cos,
                5.0 * sin
            )
        };
        // A quarter of a circle, then the side back to its center, which begins at the center.
        let spline = "92 1,93 3,72 4,94 2,73 1,74 0,95 6,96 3,40 0,40 0,40 0,40 1,40 1,40 1,\
                      10 0,20 40,42 1,10 10,20 40,42 0.7071067811865476,10 10,20 50,42 1,\
                      72 1,10 0,20 50,11 10,21 50,72 1,10 0,20 50,11 0,21 40";
        let hatch = |arc: [f64; 2], ellipse: [f64; 2]| {
            format!(
                "0 HATCH,92 4,310 00000000,8 0,10 3,20 4,30 5,210 0,220 0,230 1,2 BRICK,70 0,71 1,91 4,\
                 {polyline},{},{},{spline},{sources},75 0,76 1,47 0.1,98 2,10 500,20 600,10 700,20 800",
                arcs(arc),
                half(ellipse)
            )
        };
        let around = (0.5 * sin).atan2(cos).to_degrees();
        let deep = 50.0 - 10.0 * std::f64::consts::FRAC_1_SQRT_2;
        let expected: [Vec<[f64; 2]>; 4] = [
            vec![
                [0.0, 0.0],
                [10.0, 0.0],
                [15.0, 5.0],
                [10.0, 10.0],
                [0.0, 10.0],
                [0.0, 0.0],
            ],
            vec![
                [0.0, 20.0],
                [10.0, 20.0],
                [15.0, 25.0],
                [10.0, 30.0],
                [0.0, 30.0],
                [5.0, 25.0],
                [0.0, 20.0],
            ],
            vec![
                [30.0 + 10.0 * cos, 2.5],
                [35.0, -5.0 * cos],
                [30.0 - 10.0 * cos, -2.5],
                [30.0 + 10.0 * cos, 2.5],
            ],
            vec![
                [0.0, 40.0],
                [50.0 - deep, deep],
                [10.0, 50.0],
                [0.0, 50.0],
                [10.0, 50.0],
                [0.0, 50.0],
                [0.0, 40.0],
            ],
        ];
        let sound = hatch([90.0, 270.0], [30.0, 210.0]);
        for (counted, text) in [
            ("as written", &sound),
            (
                "about the center",
                &hatch([90.0, 270.0], [around, around + 180.0]),
            ),
            ("clockwise", &hatch([270.0, 90.0], [330.0, 150.0])),
            (
                "clockwise about the center",
                &hatch([270.0, 90.0], [360.0 - around, 180.0 - around]),
            ),
        ] {
            let drawing = drawn(text);
            assert_eq!(drawing.aside.left_out, 0, "{counted}");
            let [definition] = drawing.aside.definitions.as_slice() else {
                panic!("{counted}: one hatch");
            };
            let found = drawn_through(definition);
            let near = found.len() == expected.len()
                && found.iter().zip(&expected).all(|(found, expected)| {
                    found.len() == expected.len()
                        && (found.iter().flatten().zip(expected.iter().flatten()))
                            .all(|(a, b)| (a - b).abs() < 1.0e-9)
                });
            assert!(near, "{counted}: {found:?}");
        }

        for (name, whole, spoiled) in [
            ("a corner", "10 10,20 10,", "10 10,20 inf,"),
            ("no edges", "91 4,", "91 5,92 1,93 0,"),
            ("the kind", "72 3,10 30", "72 5,10 30"),
            (
                "fit points alone",
                "10 0,20 40,42 1,10 10,20 40,42 0.7071067811865476,10 10,20 50,42 1,",
                "97 2,11 0,21 40,11 10,21 50,",
            ),
            (
                "along its line",
                "98 2,",
                "78 1,53 45,43 0,44 0,45 1,46 1,79 0,98 2,",
            ),
        ] {
            assert_eq!(sound.matches(whole).count(), 1, "{name}");
            let drawing = drawn(&sound.replace(whole, spoiled));
            let aside = &drawing.aside;
            let kept = (aside.hatches.len(), aside.definitions.len());
            assert_eq!((aside.left_out, kept), (1, (0, 0)), "{name}");
        }
    }

    /// The entity of a hatch over these squares, each from its lower left corner with its side: `head`
    /// before them, `more` after them.
    pub(crate) fn squares(head: &str, squares: &[[f64; 3]], more: &str) -> String {
        let loops = squares.iter().map(|[x, y, side]| {
            let (right, top) = (x + side, y + side);
            format!(
                "92 2,72 0,73 1,93 4,10 {x},20 {y},10 {right},20 {y},10 {right},20 {top},10 {x},20 {top},97 0,"
            )
        });
        let loops: String = loops.collect();
        format!("0 HATCH,{head},91 {},{loops}{more},98 0,", squares.len())
    }

    const HEAD: &str = "8 0,10 0,20 0,70 0";

    /// The pieces of the pattern of the only hatch of a drawing, a point a unit, in order.
    fn pieces(entity: &str) -> Vec<[f64; 4]> {
        let passes = Passes::new(&crate::Stopped::never());
        let drawing = drawn(entity.trim_end_matches(','));
        let (hatches, left_out) = drawing
            .hatched(1.0, |_| false, MOST, &passes)
            .expect("no stop");
        assert_eq!((hatches.len(), left_out), (1, 0));
        let mut out = Vec::new();
        for part in &hatches[0].parts {
            let Part::Lines(_, Path(segments)) = part else {
                panic!("{part:?}");
            };
            for piece in segments.chunks(2) {
                let [Segment::MoveTo(a), Segment::LineTo(b)] = piece else {
                    panic!("{piece:?}");
                };
                out.push([a.x, a.y, b.x, b.y]);
            }
        }
        sorted(out)
    }

    /// By the line, then along it: rounded, for a place is reached by more than one way.
    fn sorted(mut pieces: Vec<[f64; 4]>) -> Vec<[f64; 4]> {
        let key = |[x, y, ..]: &[f64; 4]| [y - x, x + y].map(|n| (n * 1.0e6).round() as i64);
        pieces.sort_by_key(key);
        pieces
    }

    fn assert_near(found: &[[f64; 4]], expected: &[[f64; 4]], of: &str) {
        let same = found.len() == expected.len()
            && (found.iter().flatten().zip(expected.iter().flatten()))
                .all(|(a, b)| (a - b).abs() < 1.0e-6);
        assert!(same, "{of}:\n{found:?}\n{expected:?}");
    }

    /// The lines of a pattern end at the loops, islands are empty or hatched as the style has it, and a
    /// line through a corner stays in the area. Dashes, gaps and dots begin at the origin of their own
    /// line, wherever the area lies; the turn and the scale told beside them are in them already.
    #[test]
    fn the_lines_of_a_pattern_fill_its_area() {
        // Every corner lies on a line: at 0 degrees 2 apart, at 45 the lines of a whole x - y.
        let nested = [[0.0, 0.0, 10.0], [2.0, 2.0, 6.0], [4.0, 4.0, 2.0]];
        // The parts of the lines in each square at 45 degrees, by x.
        let slanted = |[x, y, side]: [f64; 3], c: f64| {
            let (from, to) = (x.max(y + c), (x + side).min(y + side + c));
            (from < to).then_some([from, to])
        };
        let (mut flat, mut slant) = (vec![Vec::new(); 3], vec![Vec::new(); 3]);
        for y in [0.0, 2.0, 4.0, 6.0, 8.0] {
            let sides = [[0.0, 2.0], [8.0, 10.0]];
            let ring = if y == 0.0 || y == 8.0 {
                vec![[0.0, 10.0]]
            } else {
                sides.to_vec()
            };
            let island = if y == 4.0 {
                vec![[4.0, 6.0]]
            } else {
                Vec::new()
            };
            let row = |parts: Vec<[f64; 2]>| parts.into_iter().map(move |[a, b]| [a, y, b, y]);
            flat[0].extend(row(ring.clone()).chain(row(island)));
            flat[1].extend(row(ring));
            flat[2].extend(row(vec![[0.0, 10.0]]));
        }
        for c in (-8..=8).step_by(2).map(f64::from) {
            let [outer, middle, inner] = nested.map(|square| slanted(square, c));
            let [from, to] = outer.expect("a line of the outer square");
            let ring = match middle {
                None => vec![[from, to]],
                Some([a, b]) => vec![[from, a], [b, to]],
            };
            let row =
                |parts: Vec<[f64; 2]>| parts.into_iter().map(move |[a, b]| [a, a - c, b, b - c]);
            slant[0].extend(row(ring.clone()).chain(row(Vec::from_iter(inner))));
            slant[1].extend(row(ring));
            slant[2].extend(row(vec![[from, to]]));
        }
        for (style, (flat, slant)) in flat.into_iter().zip(slant).enumerate() {
            let hatch = |family: &str| {
                squares(
                    HEAD,
                    &nested,
                    &format!("75 {style},76 1,78 1,{family},79 0"),
                )
            };
            let found = pieces(&hatch("53 0,43 0,44 0,45 0,46 2"));
            assert_near(&found, &sorted(flat), &format!("style {style} at 0"));
            let found = pieces(&hatch("53 45,43 0,44 0,45 -1,46 1"));
            assert_near(&found, &sorted(slant), &format!("style {style} at 45"));
        }

        // Its lines begin at -7, -5 and -3.
        let dashed = squares(
            HEAD,
            &nested[..1],
            "75 0,76 1,52 30,41 2,77 0,78 1,53 0,43 -7,44 1,45 2,46 3,79 4,49 3,49 -1,49 0,49 -1",
        );
        let expected = [
            (
                1.0,
                vec![
                    [0.0, 1.0],
                    [2.0, 2.01],
                    [3.0, 6.0],
                    [7.0, 7.01],
                    [8.0, 10.0],
                ],
            ),
            (4.0, vec![[0.0, 3.0], [4.0, 4.01], [5.0, 8.0], [9.0, 9.01]]),
            (7.0, vec![[1.0, 1.01], [2.0, 5.0], [6.0, 6.01], [7.0, 10.0]]),
        ];
        let expected = (expected.into_iter())
            .flat_map(|(y, row)| row.into_iter().map(move |[a, b]| [a, y, b, y]))
            .collect();
        assert_near(&pieces(&dashed), &sorted(expected), "dashes");
    }
}
