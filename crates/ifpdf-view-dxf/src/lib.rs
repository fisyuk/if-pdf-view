//! Drawings in DXF: a DXF, ASCII or binary, read by the published DXF reference alone
//! into the paths of its lines with their layers, colors and line types,
//! and the built-in extension `view.dxf`, which opens such a drawing as a document.
//!
//!
//! An extension of its own reads a drawing by [`read_dxf`] and takes its paths, at a unit and a
//! scale, by [`DxfDrawing::paths`]. So does a program that is no extension, without the feature
//! `guest`: the crate is the reader alone then, and nothing of View's interface comes with it.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod aside;
mod dos;
#[cfg(feature = "guest")]
mod guest;
mod hatches;
mod letters;
mod line_types;
mod names;
#[cfg(feature = "guest")]
mod page;
mod pairs;
mod read;
mod texts;
#[cfg(feature = "guest")]
mod unit;

use std::cell::Cell;
use std::fmt;

use ifpdf_view_shapes::flatten::Budget;
use ifpdf_view_shapes::model::{
    FLATNESS_MM, MAX_SEGMENTS, POINTS_PER_MM, Path, Point, Segment, ShapeError, coordinate_ok,
};

use line_types::LineType;

#[cfg(feature = "guest")]
pub use guest::guest;
pub use names::{name_of, readable};

/// Reads a DXF, ASCII or binary: a drawing is the same in both forms.
pub fn read_dxf(bytes: &[u8]) -> Result<DxfDrawing, DxfError> {
    read::read(bytes)
}

/// Why a DXF could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DxfError {
    /// Not a DXF: no section at its start.
    NotDxf,
    /// Broken at this line of the file (1-based): a code or a number that is not one, a value
    /// missing at the end, no end of file.
    Broken { line: usize },
    /// A binary DXF, broken at this byte of the file (from 0), the first of a pair that cannot be read:
    /// one cut by the file's end, a code of no type, a number that is not one; or the file's length,
    /// where a pair is missing there.
    BrokenAt { byte: usize },
    /// More entities or segments than the bounds take, inserts expanded; or the name of a layer, a
    /// line type or a block, or an entity's type, over the format's 255 characters, counted as
    /// [`readable`] gives it: an escape is the one character it stands for.
    TooLarge,
    /// Ended by a stop of View's own extension; [`read_dxf`], which has none, never gives it.
    Stopped,
}

impl fmt::Display for DxfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DxfError::NotDxf => write!(f, "not a DXF file"),
            DxfError::Broken { line } => write!(f, "the DXF file is broken at line {line}"),
            DxfError::BrokenAt { byte } => write!(f, "the DXF file is broken at byte {byte}"),
            DxfError::TooLarge => write!(f, "the DXF drawing is too large"),
            DxfError::Stopped => write!(f, "the reading of the DXF was stopped"),
        }
    }
}

impl std::error::Error for DxfError {}

/// What ends a reading or a making of paths from outside; without the feature `guest` nothing does.
#[derive(Clone)]
pub(crate) struct Stopped(Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>);

impl Stopped {
    pub(crate) fn never() -> Stopped {
        Stopped(None)
    }

    pub(crate) fn is_set(&self) -> bool {
        self.0.as_ref().is_some_and(|look| look())
    }
}

#[cfg(feature = "guest")]
impl From<ifpdf_view_extension::Stopped> for Stopped {
    fn from(stopped: ifpdf_view_extension::Stopped) -> Stopped {
        Stopped(Some(std::sync::Arc::new(move || stopped.is_set())))
    }
}

/// The stop is looked at once in so many passes.
const PASSES_A_LOOK: u32 = 1024;

/// The passes of the loops of one reading, or of one making of paths, and the stop that ends them. A
/// stop once seen is remembered, so whoever was handed a part of a curve learns of it.
pub(crate) struct Passes {
    stopped: Stopped,
    count: Cell<u32>,
    ended: Cell<bool>,
}

impl Passes {
    pub(crate) fn new(stopped: &Stopped) -> Passes {
        Passes {
            stopped: stopped.clone(),
            count: Cell::new(0),
            ended: Cell::new(false),
        }
    }

    /// One pass more: whether to go on.
    pub(crate) fn go_on(&self) -> bool {
        let count = self.count.get().wrapping_add(1);
        self.count.set(count);
        if count.is_multiple_of(PASSES_A_LOOK) && self.stopped.is_set() {
            self.ended.set(true);
        }
        !self.ended()
    }

    /// One pass more of a reading: [`Passes::go_on`], a stop as the reading's error.
    pub(crate) fn going(&self) -> Result<(), DxfError> {
        match self.go_on() {
            true => Ok(()),
            false => Err(DxfError::Stopped),
        }
    }

    /// Whether a stop was seen, without a look.
    pub(crate) fn ended(&self) -> bool {
        self.ended.get()
    }
}

/// A DXF drawing as read: its lines in drawing units, by group.
#[derive(Debug, Clone, PartialEq)]
pub struct DxfDrawing {
    /// `$ACADVER` as written.
    pub version: Option<String>,
    /// `$DWGCODEPAGE` as written, where its page is known: the names that are not UTF-8 were read by
    /// it, and [`name_of`] with it gives them again from their bytes.
    pub code_page: Option<String>,
    /// `$INSUNITS` 1 to 24; none when absent, 0 or another value.
    pub unit: Option<DxfUnit>,
    /// The groups of the lines read, in the order of first use.
    pub groups: Vec<LineGroup>,
    /// The LAYER table in its order, then the layers used and not in it.
    pub layers: Vec<DxfLayer>,
    /// What was not drawn, and why.
    pub notes: Vec<DxfNote>,
    /// A name of a layer, a block or a line type was read byte by byte ([`DxfLayer::name`]).
    by_byte: bool,
    /// The LTYPE table, and the names of the types lines have that are not in it or cannot be read.
    line_types: Vec<LineType>,
    unread: Vec<String>,
    /// `$LTSCALE`, 1 where it is absent or cannot be a scale.
    type_scale: f64,
    paths: Vec<DxfPath>,
    /// What is shown beside the lines, for the page alone.
    aside: aside::Aside,
}

/// A layer of the drawing.
#[derive(Debug, Clone, PartialEq)]
pub struct DxfLayer {
    /// UTF-8 where the file's bytes are valid UTF-8, else read in the code page of `$DWGCODEPAGE`.
    /// Where the drawing names none, or one not known, or the name does not decode in it whole, each
    /// byte is the character of the same number, 80 to 9F too, so that the name can be turned back
    /// into its bytes. The escapes stay as written; [`readable`] decodes them.
    pub name: String,
    /// Its color negative, or frozen (flag 1).
    pub off: bool,
}

/// The lines of one layer, color and line type, by the block and by the layer resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct LineGroup {
    /// The layer's name, and `line_type` the line type's, as [`DxfLayer::name`] has it.
    pub layer: String,
    /// The number of group code 62, 1 to 255; none: by block outside a block, or a layer with none.
    /// A true color (group code 420) changes nothing here.
    pub color: Option<u8>,
    pub line_type: String,
    /// Entities read, those of zero length too.
    pub count: usize,
    /// Their length, drawing units.
    pub length: f64,
}

/// The unit of `$INSUNITS` 1 to 24.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DxfUnit {
    Inches,
    Feet,
    Miles,
    Millimeters,
    Centimeters,
    Meters,
    Kilometers,
    Microinches,
    Mils,
    Yards,
    Angstroms,
    Nanometers,
    Microns,
    Decimeters,
    Decameters,
    Hectometers,
    Gigameters,
    AstronomicalUnits,
    LightYears,
    Parsecs,
    SurveyFeet,
    SurveyInches,
    SurveyYards,
    SurveyMiles,
}

/// The units by their `$INSUNITS` code, 1 to 24.
const UNITS: [DxfUnit; 24] = [
    DxfUnit::Inches,
    DxfUnit::Feet,
    DxfUnit::Miles,
    DxfUnit::Millimeters,
    DxfUnit::Centimeters,
    DxfUnit::Meters,
    DxfUnit::Kilometers,
    DxfUnit::Microinches,
    DxfUnit::Mils,
    DxfUnit::Yards,
    DxfUnit::Angstroms,
    DxfUnit::Nanometers,
    DxfUnit::Microns,
    DxfUnit::Decimeters,
    DxfUnit::Decameters,
    DxfUnit::Hectometers,
    DxfUnit::Gigameters,
    DxfUnit::AstronomicalUnits,
    DxfUnit::LightYears,
    DxfUnit::Parsecs,
    DxfUnit::SurveyFeet,
    DxfUnit::SurveyInches,
    DxfUnit::SurveyYards,
    DxfUnit::SurveyMiles,
];

impl DxfUnit {
    /// The unit of an `$INSUNITS` code; none for 0 or a code out of the table.
    pub fn from_code(code: i64) -> Option<DxfUnit> {
        let i = usize::try_from(code.checked_sub(1)?).ok()?;
        UNITS.get(i).copied()
    }

    /// Its `$INSUNITS` code.
    pub fn code(self) -> u8 {
        let i = UNITS.iter().position(|&u| u == self).unwrap_or(0);
        u8::try_from(i + 1).unwrap_or(0)
    }

    /// Millimeters in one unit.
    pub fn millimeters(self) -> f64 {
        const SURVEY_FOOT: f64 = 1_200_000.0 / 3_937.0;
        match self {
            DxfUnit::Inches => 25.4,
            DxfUnit::Feet => 304.8,
            DxfUnit::Miles => 1_609_344.0,
            DxfUnit::Millimeters => 1.0,
            DxfUnit::Centimeters => 10.0,
            DxfUnit::Meters => 1_000.0,
            DxfUnit::Kilometers => 1.0e6,
            DxfUnit::Microinches => 2.54e-5,
            DxfUnit::Mils => 0.0254,
            DxfUnit::Yards => 914.4,
            DxfUnit::Angstroms => 1.0e-7,
            DxfUnit::Nanometers => 1.0e-6,
            DxfUnit::Microns => 1.0e-3,
            DxfUnit::Decimeters => 100.0,
            DxfUnit::Decameters => 1.0e4,
            DxfUnit::Hectometers => 1.0e5,
            DxfUnit::Gigameters => 1.0e12,
            DxfUnit::AstronomicalUnits => 1.495_978_707e14,
            DxfUnit::LightYears => 9.460_730_472_580_8e18,
            // 648 000/π astronomical units.
            DxfUnit::Parsecs => 648_000.0 / std::f64::consts::PI * 1.495_978_707e14,
            DxfUnit::SurveyFeet => SURVEY_FOOT,
            DxfUnit::SurveyInches => SURVEY_FOOT / 12.0,
            DxfUnit::SurveyYards => SURVEY_FOOT * 3.0,
            DxfUnit::SurveyMiles => SURVEY_FOOT * 5_280.0,
        }
    }
}

/// What the reader did not draw, or drew with a change.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum DxfNote {
    /// Entities of a type not read (TEXT, HATCH…), inserts expanded.
    Skipped { entity: String, count: usize },
    /// Lines and polyline steps whose ends are equal, dropped.
    ZeroLength(usize),
    /// Entities not in the drawing's plane, skipped.
    OffPlane(usize),
    /// Entities of paper space (group code 67 = 1: a border, a title block), not part of the
    /// drawing, skipped; inserts expanded.
    PaperSpace(usize),
    /// Splines given by fit points alone, skipped.
    FitPointsOnly(usize),
    /// Splines whose degree, knots or weights do not hold together, skipped.
    BadSpline(usize),
    /// A block that references another file, not read.
    ExternalBlock(String),
    /// An insert of a block the file does not hold.
    MissingBlock(String),
    /// A block inserted inside itself, or deeper than 16 inserts.
    BlockCycle(String),
}

/// A path of the drawing, drawing units, model space.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DxfPath {
    pub(crate) group: usize,
    pub(crate) shown: Shown,
    pub(crate) dashed: Dashed,
    pub(crate) start: Point,
    pub(crate) steps: Vec<Step>,
    pub(crate) closed: bool,
}

/// What the page shows a path by: its group's layer and color, but for an entity on layer 0 inside a
/// block, which is on the layer the block is inserted on and by layer has that one's color, and but
/// for a true color, which the groups do not know.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Shown {
    /// The layer's place in [`DxfDrawing::layers`]; within the reader, its name's.
    pub(crate) layer: usize,
    pub(crate) color: Option<Color>,
}

/// What the page dashes a path by: its type goes by the page's rules, as the color of [`Shown`], not
/// by the group's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Dashed {
    pub(crate) by: By,
    /// Group code 48, 1 where it is absent or cannot be a scale.
    pub(crate) scale: f64,
    /// The pattern begins anew at each corner: a polyline without flag 128.
    pub(crate) corners: bool,
}

/// The line type of a path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum By {
    Solid,
    /// The place in [`DxfDrawing::line_types`].
    Type(usize),
    /// Solid, for the type could not be read: the place in [`DxfDrawing::unread`].
    Unread(usize),
}

/// A color as the drawing has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Color {
    /// A number of group code 62, 1 to 255.
    Number(u8),
    /// A true color, group code 420: red, green, blue.
    Rgb([u8; 3]),
}

/// One step of a path, from where the last one ended.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Step {
    Line(Point),
    Arc(Arc),
    Spline(Box<Spline>),
}

/// An arc of an ellipse: the points c + u cos t + v sin t for t from `t0` over `sweep`
/// (radians, positive), ending at `end`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Arc {
    pub(crate) c: Point,
    pub(crate) u: Point,
    pub(crate) v: Point,
    pub(crate) t0: f64,
    pub(crate) sweep: f64,
    pub(crate) end: Point,
}

/// A NURBS curve: its degree, knots and control points with their weights.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Spline {
    pub(crate) degree: usize,
    pub(crate) knots: Vec<f64>,
    /// x, y, weight.
    pub(crate) ctrl: Vec<[f64; 3]>,
}

impl Step {
    /// The step on the other side of `map`.
    pub(crate) fn mapped(&self, map: &read::Map) -> Step {
        match self {
            Step::Line(p) => Step::Line(map.apply(*p)),
            Step::Arc(arc) => Step::Arc(Arc {
                c: map.apply(arc.c),
                u: map.vec(arc.u),
                v: map.vec(arc.v),
                end: map.apply(arc.end),
                ..*arc
            }),
            Step::Spline(spline) => {
                let mut spline = spline.clone();
                for [x, y, _] in &mut spline.ctrl {
                    let p = map.apply(Point { x: *x, y: *y });
                    (*x, *y) = (p.x, p.y);
                }
                Step::Spline(spline)
            }
        }
    }
}

impl Arc {
    pub(crate) fn at(&self, t: f64) -> Point {
        let (s, c) = t.sin_cos();
        Point {
            x: self.c.x + self.u.x * c + self.v.x * s,
            y: self.c.y + self.u.y * c + self.v.y * s,
        }
    }

    fn tangent(&self, t: f64) -> Point {
        let (s, c) = t.sin_cos();
        Point {
            x: -self.u.x * s + self.v.x * c,
            y: -self.u.y * s + self.v.y * c,
        }
    }

    /// The largest radius of the ellipse (the larger singular value of `[u v]`).
    fn radius(&self) -> f64 {
        let (uu, vv) = (
            self.u.x * self.u.x + self.u.y * self.u.y,
            self.v.x * self.v.x + self.v.y * self.v.y,
        );
        let uv = self.u.x * self.v.x + self.u.y * self.v.y;
        let half = (uu + vv) / 2.0;
        let d = ((uu - vv) / 2.0).hypot(uv);
        (half + d).sqrt()
    }

    /// Its length by Simpson's rule, 16 intervals per quarter turn.
    pub(crate) fn length(&self) -> f64 {
        let quarters = (self.sweep / std::f64::consts::FRAC_PI_2)
            .ceil()
            .clamp(1.0, 4.0);
        let n = 16 * quarters as usize;
        let h = self.sweep / n as f64;
        let speed = |t: f64| {
            let d = self.tangent(t);
            d.x.hypot(d.y)
        };
        let mut sum = speed(self.t0) + speed(self.t0 + self.sweep);
        for i in 1..n {
            let w = if i % 2 == 1 { 4.0 } else { 2.0 };
            sum += w * speed(self.t0 + h * i as f64);
        }
        sum * h / 3.0
    }
}

impl Spline {
    /// The spans of the knot vector that hold curve: `(span, from, to)`.
    pub(crate) fn spans(&self) -> impl Iterator<Item = (usize, f64, f64)> + '_ {
        let n = self.ctrl.len();
        (self.degree..n).filter_map(move |k| {
            let a = *self.knots.get(k)?;
            let b = *self.knots.get(k + 1)?;
            (a < b).then_some((k, a, b))
        })
    }

    /// The point at `t` of span `k`, by de Boor's algorithm on the weighted points.
    pub(crate) fn at(&self, k: usize, t: f64) -> Point {
        let p = self.degree;
        // The degree is at most 25: no allocation per point.
        let mut d = [[0.0, 0.0, 1.0]; 26];
        for (j, slot) in d.iter_mut().enumerate().take(p + 1) {
            let [x, y, w] = self
                .ctrl
                .get((j + k).wrapping_sub(p))
                .copied()
                .unwrap_or([0.0, 0.0, 1.0]);
            *slot = [x * w, y * w, w];
        }
        for r in 1..=p {
            for j in (r..=p).rev() {
                let i = (j + k).wrapping_sub(p);
                let lo = self.knots.get(i).copied().unwrap_or(0.0);
                let hi = self.knots.get(i + p + 1 - r).copied().unwrap_or(0.0);
                let a = if hi > lo { (t - lo) / (hi - lo) } else { 0.0 };
                let (Some(&prev), Some(cur)) = (d.get(j - 1), d.get(j)) else {
                    continue;
                };
                let next = [
                    (1.0 - a) * prev[0] + a * cur[0],
                    (1.0 - a) * prev[1] + a * cur[1],
                    (1.0 - a) * prev[2] + a * cur[2],
                ];
                if let Some(slot) = d.get_mut(j) {
                    *slot = next;
                }
            }
        }
        let [x, y, w] = d.get(p).copied().unwrap_or([0.0, 0.0, 1.0]);
        Point { x: x / w, y: y / w }
    }

    pub(crate) fn first(&self) -> Option<Point> {
        let (k, a, _) = self.spans().next()?;
        Some(self.at(k, a))
    }

    pub(crate) fn last(&self) -> Option<Point> {
        let (k, _, b) = self.spans().last()?;
        Some(self.at(k, b))
    }

    /// The polyline of the curve within `tol` (the units of `map`'s output), its first point
    /// left out, each point counted against `budget` before it is made; a point that is not
    /// finite stops it at once (`Coordinate`). `out` says whether to go on: where it does not, the
    /// polyline is a part of the curve.
    pub(crate) fn flatten(
        &self,
        tol: f64,
        map: &dyn Fn(Point) -> Point,
        budget: &mut Budget,
        out: &mut dyn FnMut(Point) -> bool,
    ) -> Result<(), ShapeError> {
        const DEPTH: u32 = 24;
        let first = self.degree == 1;
        for (k, a, b) in self.spans() {
            let start = if first { 1 } else { 4 };
            let mut stack: Vec<(f64, f64, u32)> = Vec::new();
            for i in (0..start).rev() {
                let s = f64::from(i) / f64::from(start);
                let e = f64::from(i + 1) / f64::from(start);
                stack.push((a + (b - a) * s, a + (b - a) * e, 0));
            }
            while let Some((s, e, depth)) = stack.pop() {
                let ps = finite(map(self.at(k, s)))?;
                let pe = finite(map(self.at(k, e)))?;
                let mut flat = first || depth >= DEPTH;
                if !flat {
                    flat = true;
                    for f in [0.25, 0.5, 0.75] {
                        let q = finite(map(self.at(k, s + (e - s) * f)))?;
                        if ifpdf_view_shapes::geom::nearest_on_segment(q, ps, pe).1 > tol {
                            flat = false;
                            break;
                        }
                    }
                }
                if flat {
                    budget.take(1)?;
                    if !out(pe) {
                        return Ok(());
                    }
                } else {
                    let m = (s + e) / 2.0;
                    stack.push((m, e, depth + 1));
                    stack.push((s, m, depth + 1));
                }
            }
        }
        Ok(())
    }

    /// Its length within a ten-thousandth of its control points' extent, its pieces counted
    /// against `budget`, one for all the lengths of a reading (`TooLarge` beyond it). Where `passes` has
    /// ended, it is the length of a part.
    pub(crate) fn length(&self, budget: &mut Budget, passes: &Passes) -> Result<f64, ShapeError> {
        let b = ifpdf_view_shapes::geom::Bbox::of_points(
            self.ctrl
                .iter()
                .map(|c| Point { x: c[0], y: c[1] })
                .collect::<Vec<_>>()
                .iter(),
        );
        let tol = ((b.x1 - b.x0).hypot(b.y1 - b.y0) * 1.0e-4).max(f64::MIN_POSITIVE);
        let mut prev = self.first();
        let mut total = 0.0;
        self.flatten(tol, &|p| p, budget, &mut |p| {
            if let Some(q) = prev {
                total += ifpdf_view_shapes::geom::dist(p, q);
            }
            prev = Some(p);
            passes.go_on()
        })?;
        Ok(total)
    }
}

/// A point that is finite, else `Coordinate`.
fn finite(p: Point) -> Result<Point, ShapeError> {
    if p.x.is_finite() && p.y.is_finite() {
        Ok(p)
    } else {
        Err(ShapeError::Coordinate)
    }
}

/// Arcs become cubic pieces within this distance of their curve, mm.
const ARC_MM: f64 = 0.001;

/// The cubic pieces of an arc, each within `tol` of it at the size `f`: at most a quarter turn,
/// fewer degrees where the radius needs it. The error of the cubic with handles 4/3·tan(θ/4) of
/// a piece of θ on a unit circle is below 1.172·θ⁶/27 648 for θ up to a quarter turn; an
/// ellipse's error is at most its largest radius times that.
fn arc_pieces(arc: &Arc, f: f64, tol: f64) -> Result<usize, ShapeError> {
    let r = arc.radius() * f;
    let theta = if r > 0.0 {
        (tol * 27_648.0 / (1.172 * r))
            .powf(1.0 / 6.0)
            .min(std::f64::consts::FRAC_PI_2)
    } else {
        std::f64::consts::FRAC_PI_2
    };
    let n = (arc.sweep / theta).ceil();
    if !n.is_finite() || n > MAX_SEGMENTS as f64 {
        return Err(ShapeError::TooLarge {
            segments: MAX_SEGMENTS.saturating_add(1),
        });
    }
    Ok((n as usize).max(1))
}

impl DxfDrawing {
    /// The group of each path [`DxfDrawing::paths`] makes, in its order: one path per entity drawn.
    pub fn line_groups(&self) -> Vec<usize> {
        self.drawn().map(|p| p.group).collect()
    }

    /// The path each one of [`DxfDrawing::paths`] is made of, in its order.
    pub(crate) fn drawn(&self) -> impl Iterator<Item = &DxfPath> + '_ {
        (self.paths.iter()).filter(|path| path.group < self.groups.len())
    }

    /// The paths of the drawing's lines, points, y up: a point is the drawing's value × the unit's
    /// mm × `scale` (finite, within 10⁻⁶ to 10⁶) × [`POINTS_PER_MM`]; arcs as cubic pieces within
    /// 0.001 mm, splines as polylines within 0.01 mm, at this size. One path per entity drawn, in
    /// the drawing's order; its layer, color and line type are its group's.
    pub fn paths(&self, unit: DxfUnit, scale: f64) -> Result<Vec<Path>, ShapeError> {
        let paths = self.paths_until(unit, scale, &Stopped::never())?;
        Ok(paths.unwrap_or_default())
    }

    /// [`DxfDrawing::paths`], or none where `stopped` ended them.
    pub(crate) fn paths_until(
        &self,
        unit: DxfUnit,
        scale: f64,
        stopped: &Stopped,
    ) -> Result<Option<Vec<Path>>, ShapeError> {
        let s = scale;
        if !(s.is_finite() && (1.0e-6..=1.0e6).contains(&s)) {
            return Err(ShapeError::Coordinate);
        }
        let f = unit.millimeters() * s * POINTS_PER_MM;
        let passes = Passes::new(stopped);
        let mut budget = Budget::new(MAX_SEGMENTS);
        let mut out = Vec::with_capacity(self.paths.len().min(MAX_SEGMENTS));
        for path in &self.paths {
            if path.group >= self.groups.len() {
                continue;
            }
            match self.path(path, f, &mut budget, &passes)? {
                Some(path) => out.push(path),
                None => return Ok(None),
            }
        }
        Ok(Some(out))
    }

    /// One path, a drawing unit `f` points long; none where `passes` ended it.
    fn path(
        &self,
        path: &DxfPath,
        f: f64,
        budget: &mut Budget,
        passes: &Passes,
    ) -> Result<Option<Path>, ShapeError> {
        let map = |p: Point| Point {
            x: p.x * f,
            y: p.y * f,
        };
        let pt = |p: Point| {
            let q = map(p);
            if coordinate_ok(q) {
                Ok(q)
            } else {
                Err(ShapeError::Coordinate)
            }
        };
        let arc_tol = ARC_MM * POINTS_PER_MM;
        let spline_tol = FLATNESS_MM * POINTS_PER_MM;
        let mut segs = vec![Segment::MoveTo(pt(path.start)?)];
        budget.take(1)?;
        for step in &path.steps {
            if !passes.go_on() {
                return Ok(None);
            }
            match step {
                Step::Line(p) => {
                    budget.take(1)?;
                    segs.push(Segment::LineTo(pt(*p)?));
                }
                Step::Arc(arc) => {
                    // The arc's own points are checked, not its circle's: a nearly straight
                    // arc's center lies far out of range.
                    let mut p0 = pt(arc.at(arc.t0))?;
                    pt(arc.end)?;
                    let n = arc_pieces(arc, f, arc_tol)?;
                    budget.take(n)?;
                    let h = arc.sweep / n as f64;
                    let k = 4.0 / 3.0 * (h / 4.0).tan();
                    for i in 0..n {
                        let ta = arc.t0 + h * i as f64;
                        let tb = ta + h;
                        let p3 = if i + 1 == n {
                            pt(arc.end)?
                        } else {
                            pt(arc.at(tb))?
                        };
                        let (da, db) = (map(arc.tangent(ta)), map(arc.tangent(tb)));
                        let p1 = Point {
                            x: p0.x + k * da.x,
                            y: p0.y + k * da.y,
                        };
                        let p2 = Point {
                            x: p3.x - k * db.x,
                            y: p3.y - k * db.y,
                        };
                        segs.push(Segment::CurveTo(pt_ok(p1)?, pt_ok(p2)?, p3));
                        p0 = p3;
                    }
                }
                Step::Spline(sp) => {
                    for c in &sp.ctrl {
                        pt(Point { x: c[0], y: c[1] })?;
                    }
                    let mut err = None;
                    sp.flatten(spline_tol, &map, budget, &mut |p| {
                        if coordinate_ok(p) {
                            segs.push(Segment::LineTo(p));
                        } else {
                            err = Some(ShapeError::Coordinate);
                        }
                        passes.go_on()
                    })?;
                    if passes.ended() {
                        return Ok(None);
                    }
                    if let Some(e) = err {
                        return Err(e);
                    }
                }
            }
        }
        if path.closed {
            segs.push(Segment::Close);
        }
        Ok(Some(Path(segs)))
    }
}

fn pt_ok(p: Point) -> Result<Point, ShapeError> {
    if coordinate_ok(p) {
        Ok(p)
    } else {
        Err(ShapeError::Coordinate)
    }
}
