//! Paths flattened to straight pieces, counted against a bound before the pieces are made.

use crate::model::{FLATNESS_MM, Path, Point, Segment, ShapeError, pt};

/// A count of segments against its bound.
pub struct Budget {
    count: usize,
    limit: usize,
}

impl Budget {
    pub fn new(limit: usize) -> Budget {
        Budget { count: 0, limit }
    }

    /// Counts `n` more; over the bound, the error with the count reached.
    pub fn take(&mut self, n: usize) -> Result<(), ShapeError> {
        self.count = self.count.saturating_add(n);
        if self.count > self.limit {
            Err(ShapeError::TooLarge {
                segments: self.count,
            })
        } else {
            Ok(())
        }
    }
}

/// The chords a cubic needs to lie within the flatness everywhere: the bound on the second
/// differences of its control points (degree 3: n = √(3·2/8 · M / tolerance)).
fn chords(p0: Point, p1: Point, p2: Point, p3: Point) -> usize {
    let dd = |a: Point, b: Point, c: Point| {
        let x = a.x - 2.0 * b.x + c.x;
        let y = a.y - 2.0 * b.y + c.y;
        x.hypot(y)
    };
    let m = dd(p0, p1, p2).max(dd(p1, p2, p3));
    let n = (0.75 * m / pt(FLATNESS_MM)).sqrt().ceil();
    if !n.is_finite() || n > 1.0e9 {
        1_000_000_000
    } else if n < 1.0 {
        1
    } else {
        n as usize
    }
}

fn cubic(p0: Point, p1: Point, p2: Point, p3: Point, t: f64) -> Point {
    let s = 1.0 - t;
    let a = s * s * s;
    let b = 3.0 * s * s * t;
    let c = 3.0 * s * t * t;
    let d = t * t * t;
    Point {
        x: a * p0.x + b * p1.x + c * p2.x + d * p3.x,
        y: a * p0.y + b * p1.y + c * p2.y + d * p3.y,
    }
}

/// Counts the pieces of a path, making none.
///
/// Callers outside View use it.
pub fn count(path: &Path, budget: &mut Budget) -> Result<(), ShapeError> {
    walk(path, budget, &mut |_, _| {})
}

/// The straight pieces of a path, each counted before it is made; pieces of no length are
/// passed on too (the caller drops them).
///
/// Callers outside View use it.
pub fn walk(
    path: &Path,
    budget: &mut Budget,
    out: &mut dyn FnMut(Point, Point),
) -> Result<(), ShapeError> {
    let mut current: Option<Point> = None;
    let mut start: Option<Point> = None;
    for seg in &path.0 {
        match *seg {
            Segment::MoveTo(p) => {
                current = Some(p);
                start = Some(p);
            }
            Segment::LineTo(p) => {
                if let Some(c) = current {
                    budget.take(1)?;
                    out(c, p);
                } else {
                    start = Some(p);
                }
                current = Some(p);
            }
            Segment::CurveTo(p1, p2, p3) => {
                if let Some(p0) = current {
                    let n = chords(p0, p1, p2, p3);
                    budget.take(n)?;
                    let mut prev = p0;
                    for i in 1..=n {
                        let q = if i == n {
                            p3
                        } else {
                            cubic(p0, p1, p2, p3, i as f64 / n as f64)
                        };
                        out(prev, q);
                        prev = q;
                    }
                } else {
                    start = Some(p3);
                }
                current = Some(p3);
            }
            Segment::Close => {
                if let (Some(c), Some(s)) = (current, start) {
                    budget.take(1)?;
                    out(c, s);
                    current = Some(s);
                }
            }
        }
    }
    Ok(())
}
