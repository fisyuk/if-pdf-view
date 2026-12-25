//! The plain types under the plane graph (points, paths, rings), and the bounds of the input.
//!

use std::fmt;

use crate::flatten::{self, Budget};
use crate::geom;

/// Points in a millimeter: a point is 1/72 inch, an inch 25.4 mm.
pub const POINTS_PER_MM: f64 = 72.0 / 25.4;

/// Points within this distance are one point, and a point this near a segment splits it, mm.
///
/// Callers outside View use it.
pub const SNAP_MM: f64 = 0.05;
/// Curves are flattened to chords within this distance of the curve, mm.
pub const FLATNESS_MM: f64 = 0.01;
/// The largest coordinate taken, points (3.5 km): beyond it the input is broken.
pub(crate) const MAX_COORDINATE: f64 = 1.0e7;
/// The most segments the lines taken together may have after flattening.
pub const MAX_SEGMENTS: usize = 1_000_000;
/// The most edges after splitting the lines at their crossings.
pub(crate) const MAX_EDGES: usize = 4_000_000;
/// The most points a caller should take in closed rings of its own, all together; nothing in
/// this package checks it.
///
/// Callers outside View use it.
pub const MAX_RING_POINTS: usize = 1_000_000;
/// The work a search over pairs may do (principle 8), in pairs of boxes, points and lines
/// examined: this many for each item searched (a segment, an edge)...
///
/// Callers outside View use it.
pub const WORK_PER_ITEM: usize = 1024;
/// ...and at least this many: pairs piled up where the input packs thousands of boxes over one
/// another (stacked lines, nested rings) are refused by [`ShapeError::TooLarge`] before they
/// are all examined.
///
/// Callers outside View use it.
pub const WORK_FLOOR: usize = 1 << 22;

/// Millimeters in points.
///
/// Callers outside View use it.
pub fn pt(mm: f64) -> f64 {
    mm * POINTS_PER_MM
}

/// A point of the flat space, points, y up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// One step of a path, as in a PDF content stream.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    MoveTo(Point),
    LineTo(Point),
    /// A cubic Bézier curve: two control points, then the end.
    CurveTo(Point, Point, Point),
    /// Back to the start of the subpath.
    Close,
}

/// A path as a PDF draws one: straight lines and cubic curves, several subpaths.
#[derive(Debug, Clone, PartialEq)]
pub struct Path(pub Vec<Segment>);

impl Path {
    /// The path as polylines, one per subpath, curves flattened within 0.01 mm; a closed
    /// subpath ends at its first point. Each piece is counted before it is made.
    ///
    /// Callers outside View use it.
    pub fn polylines(&self) -> Result<Vec<Vec<Point>>, ShapeError> {
        let mut out: Vec<Vec<Point>> = Vec::new();
        let mut budget = Budget::new(MAX_SEGMENTS);
        let mut cur: Vec<Point> = Vec::new();
        let mut start: Option<Point> = None;
        for seg in &self.0 {
            match *seg {
                Segment::MoveTo(p) => {
                    if cur.len() > 1 {
                        out.push(std::mem::take(&mut cur));
                    }
                    cur = vec![p];
                    start = Some(p);
                }
                Segment::LineTo(p) => {
                    budget.take(1)?;
                    if cur.is_empty() {
                        start = Some(p);
                    }
                    cur.push(p);
                }
                Segment::CurveTo(a, b, p) => match cur.last().copied() {
                    Some(p0) => {
                        let one = Path(vec![Segment::MoveTo(p0), Segment::CurveTo(a, b, p)]);
                        flatten::walk(&one, &mut budget, &mut |_, q| cur.push(q))?;
                    }
                    None => {
                        start = Some(p);
                        cur.push(p);
                    }
                },
                Segment::Close => {
                    if let Some(s) = start
                        && !cur.is_empty()
                    {
                        budget.take(1)?;
                        cur.push(s);
                        if cur.len() > 1 {
                            out.push(std::mem::take(&mut cur));
                        }
                        cur = vec![s];
                    }
                }
            }
        }
        if cur.len() > 1 {
            out.push(cur);
        }
        Ok(out)
    }
}

/// A closed ring, its first point not repeated at its end.
#[derive(Debug, Clone, PartialEq)]
pub struct Polygon(pub Vec<Point>);

impl Polygon {
    /// The area inside the ring, square points, whichever way it turns.
    ///
    /// Callers outside View use it.
    pub fn area(&self) -> f64 {
        geom::signed_area(&self.0).abs()
    }
}

/// Why shapes are refused.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ShapeError {
    /// A coordinate that is not finite or lies beyond ±10⁷ points.
    Coordinate,
    /// More segments or edges than the bounds take, or lines piled over one another past the
    /// work allowed; `segments` is the count reached.
    TooLarge { segments: usize },
}

impl fmt::Display for ShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShapeError::Coordinate => {
                write!(f, "a coordinate is not a finite number within ±10⁷ points")
            }
            ShapeError::TooLarge { segments } => {
                write!(f, "the shapes are too large: {segments} segments or more")
            }
        }
    }
}

impl std::error::Error for ShapeError {}

/// A coordinate within the bounds.
pub fn coordinate_ok(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.x.abs() <= MAX_COORDINATE && p.y.abs() <= MAX_COORDINATE
}

/// Every coordinate of the path within the bounds.
pub(crate) fn check_path(path: &Path) -> Result<(), ShapeError> {
    let ok = path.0.iter().all(|seg| match *seg {
        Segment::MoveTo(p) | Segment::LineTo(p) => coordinate_ok(p),
        Segment::CurveTo(a, b, c) => coordinate_ok(a) && coordinate_ok(b) && coordinate_ok(c),
        Segment::Close => true,
    });
    if ok {
        Ok(())
    } else {
        Err(ShapeError::Coordinate)
    }
}
