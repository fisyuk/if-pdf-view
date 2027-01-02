//! The fills of a page of lines: the solids and the letters of
//! View's own drawings, which stand in the levels `dashes.rs` reads. The edges of each are taken once,
//! with the walk, and turned so that the sum of their signed areas is the covered area; of a tile each
//! pixel gets the exact area they cover of it, and the fill that has it among them.

use ifpdf_geometry::Edge;
use ifpdf_host::Cancel;

use crate::geometry::{flatten, inside};
use crate::{DrawError, Region};

/// How near the edges come to their curves, pixels.
const NEAR: f64 = 1.0 / 16.0;
/// How near a ring comes to its curves where only its direction and what lies in it are asked, a part
/// of the longer side of its box.
const TURNED: f64 = 1.0 / 256.0;
/// A smaller share is of the rounding of the sums alone.
const LEAST: f32 = 1.0e-4;
/// The stop is looked at once in so many fills, or rings of one.
const FILLS_A_LOOK: usize = 256;
/// Within a fill it is looked at once in so many flattened edges and rows they go through.
const STEPS_A_LOOK: usize = 4096;

/// The fill of one object, its edges from the corner of its box.
#[derive(Debug)]
pub(crate) struct Fill {
    /// Its object, and so its place in the painting.
    pub(crate) object: u32,
    /// The place of its color among those the page tells.
    pub(crate) color: usize,
    /// In default user space, `[x0, y0, x1, y1]`; it holds the control points too.
    bounds: [f64; 4],
    rings: Vec<Ring>,
}

/// A closed subpath, its pieces cubics, a straight one with its control points at its thirds. The area
/// is on the left of an outer ring and of a hole alike.
#[derive(Debug)]
struct Ring {
    start: [f32; 2],
    pieces: Vec<[[f32; 2]; 3]>,
}

/// A ring as it is found.
struct Found {
    start: [f64; 2],
    pieces: Vec<[[f64; 2]; 3]>,
    bounds: [f64; 4],
    /// Flattened, without the closing point.
    points: Vec<[f64; 2]>,
}

/// The box of no point.
const NOWHERE: [f64; 4] = [
    f64::INFINITY,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
];

fn bounds_of<'a>(points: impl Iterator<Item = &'a [f64; 2]>) -> [f64; 4] {
    points.fold(NOWHERE, |[a, b, c, d], &[x, y]| {
        [a.min(x), b.min(y), c.max(x), d.max(y)]
    })
}

impl Found {
    fn of(edge: &Edge) -> Option<Found> {
        // Of a fill every subpath is closed.
        let track = crate::dashes::Track::of(edge)?;
        let (start, mut pieces) = (track.start, track.pieces);
        let end = pieces.last()?[2];
        if end != start {
            pieces.push(crate::dashes::straight(end, start));
        }
        let points = std::iter::once(&start).chain(pieces.iter().flatten());
        let bounds = bounds_of(points);
        let [x0, y0, x1, y1] = bounds;
        let longer = (x1 - x0).max(y1 - y0);
        if !(longer.is_finite() && longer > 0.0) {
            return None;
        }
        let mut points = vec![start];
        let mut from = start;
        for &[one, two, to] in &pieces {
            flatten([from, one, two, to], longer * TURNED, &mut points);
            from = to;
        }
        points.pop();
        Some(Found {
            start,
            pieces,
            bounds,
            points,
        })
    }

    /// Twice the area, above 0 where the ring goes against the clock.
    fn area(&self) -> f64 {
        let [x, y] = self.start;
        let next = self.points.iter().cycle().skip(1);
        (self.points.iter().zip(next))
            .map(|(p, q)| (p[0] - x) * (q[1] - y) - (q[0] - x) * (p[1] - y))
            .sum()
    }

    /// The middle of its first piece with a length.
    fn middle(&self) -> [f64; 2] {
        let mut from = self.start;
        for &[one, two, to] in &self.pieces {
            if [one, two, to].iter().any(|point| *point != from) {
                let at = |a: f64, b: f64, c: f64, d: f64| (a + 3.0 * (b + c) + d) / 8.0;
                let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = [from, one, two, to];
                return [at(x0, x1, x2, x3), at(y0, y1, y2, y3)];
            }
            from = to;
        }
        from
    }

    fn holds(&self, other: &Found) -> bool {
        let ([a, b, c, d], [x0, y0, x1, y1]) = (self.bounds, other.bounds);
        a <= x0
            && b <= y0
            && c >= x1
            && d >= y1
            && inside(&[self.points.as_slice()], other.middle())
    }

    /// It goes the other way.
    fn turned(mut self) -> Found {
        let mut to = self.start;
        for piece in &mut self.pieces {
            let [one, two, end] = *piece;
            *piece = [two, one, to];
            to = end;
        }
        self.pieces.reverse();
        self
    }
}

/// The box of the boxes of all.
fn around(found: &[Found]) -> [f64; 4] {
    found.iter().map(|ring| ring.bounds).fold(NOWHERE, |a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    })
}

/// Of each ring the number of the others that hold it, as `holds` says. The rings are taken in the
/// order of the low sides of their boxes along one axis, and each asks only those still open there:
/// what holds it begins no later and ends no sooner. It is the axis along which fewer are asked, of
/// equal ones the longer side of the box of all. `asked_by_the_drawer` of `ifpdf-view-dxf` charges a
/// solid for them.
fn rounds(
    found: &[Found],
    cancel: &Cancel,
    mut holds: impl FnMut(&Found, &Found) -> bool,
) -> Result<Vec<usize>, DrawError> {
    if found.len() < 2 {
        return Ok(vec![0; found.len()]);
    }
    let along = |ring: &Found, upright: bool| {
        let [x0, y0, x1, y1] = ring.bounds;
        if upright { (y0, y1) } else { (x0, x1) }
    };
    // How many are asked: of each ring those begun no later, less those ended sooner and itself.
    let [level, upright] = [false, true].map(|upright| -> usize {
        let sides = found.iter().map(|ring| along(ring, upright));
        let (mut from, mut to): (Vec<f64>, Vec<f64>) = sides.unzip();
        from.sort_by(f64::total_cmp);
        to.sort_by(f64::total_cmp);
        (from.iter())
            .map(|at| {
                let begun = from.partition_point(|other| other <= at);
                let ended = to.partition_point(|other| other < at);
                begun.saturating_sub(ended + 1)
            })
            .sum()
    });
    let [x0, y0, x1, y1] = around(found);
    let upright = upright < level || (upright == level && y1 - y0 > x1 - x0);
    let sides = |ring: &Found| along(ring, upright);
    let mut order: Vec<(usize, &Found)> = found.iter().enumerate().collect();
    order.sort_by(|a, b| sides(a.1).0.total_cmp(&sides(b.1).0));
    let mut round = vec![0; found.len()];
    let mut open: Vec<(usize, &Found)> = Vec::new();
    let mut asked = 0;
    // Those that begin at one place are all open before any of them asks.
    for group in order.chunk_by(|a, b| sides(a.1).0 == sides(b.1).0) {
        let Some(&(_, first)) = group.first() else {
            continue;
        };
        open.retain(|&(_, other)| sides(other).1 >= sides(first).0);
        open.extend_from_slice(group);
        for &(i, ring) in group {
            if asked % FILLS_A_LOOK == 0 && crate::canceled(cancel) {
                return Err(DrawError::Canceled);
            }
            asked += 1;
            let holders = (open.iter())
                .filter(|&&(j, other)| j != i && holds(other, ring))
                .count();
            if let Some(to) = round.get_mut(i) {
                *to = holders;
            }
        }
    }
    Ok(round)
}

impl Fill {
    /// The rings of a hit are the boundary of its area and do not cross, but tell nothing by their
    /// direction: each is turned by the number of the others round it, an even one as an outer ring,
    /// an odd one as a hole.
    pub(crate) fn of(
        object: u32,
        color: usize,
        edges: &[Edge],
        cancel: &Cancel,
    ) -> Result<Option<Fill>, DrawError> {
        let mut found = Vec::new();
        for (i, edge) in edges.iter().enumerate() {
            if i % FILLS_A_LOOK == 0 && crate::canceled(cancel) {
                return Err(DrawError::Canceled);
            }
            found.extend(Found::of(edge));
        }
        let bounds = around(&found);
        let round = rounds(&found, cancel, Found::holds)?;
        let from = |[x, y]: [f64; 2]| [(x - bounds[0]) as f32, (y - bounds[1]) as f32];
        let rings: Vec<Ring> = (found.into_iter().zip(round))
            .map(|(ring, round)| {
                let outer = round % 2 == 0;
                let ring = match (ring.area() > 0.0) == outer {
                    true => ring,
                    false => ring.turned(),
                };
                Ring {
                    start: from(ring.start),
                    pieces: (ring.pieces.iter()).map(|piece| piece.map(from)).collect(),
                }
            })
            .collect();
        Ok((!rings.is_empty()).then_some(Fill {
            object,
            color,
            bounds,
            rings,
        }))
    }

    /// The bytes it holds.
    pub(crate) fn held(&self) -> usize {
        let ring = |ring: &Ring| size_of::<Ring>() + size_of_val::<[_]>(ring.pieces.as_slice());
        size_of::<Fill>() + self.rings.iter().map(ring).sum::<usize>()
    }
}

/// The edges of a fill are those of one rectangle, the box `[x0, y0, x1, y1]` of its object: the area
/// tells, to a part of it that the rounding of the engine's numbers stays under.
pub(crate) fn rectangle(edges: &[Edge], [x0, y0, x1, y1]: [f64; 4]) -> bool {
    const ROUNDED: f64 = 1.0e-5;
    let whole = (x1 - x0) * (y1 - y0);
    let [edge] = edges else {
        return false;
    };
    Found::of(edge).is_some_and(|ring| (ring.area().abs() / 2.0 - whole).abs() <= whole * ROUNDED)
}

/// What the fills cover of a tile, pixel by pixel.
pub(crate) struct Covered {
    /// The sum of their shares, each up to 1.
    pub(crate) shares: Vec<f32>,
    /// The fill that has the pixel among them: the last that covers its middle, else the one with the
    /// greatest share, of equal ones the last.
    pub(crate) own: Vec<Option<Own>>,
}

#[derive(Clone, Copy)]
pub(crate) struct Own {
    pub(crate) object: u32,
    pub(crate) color: usize,
    pub(crate) share: f32,
    /// It covers the pixel's middle.
    pub(crate) middle: bool,
}

/// What `fills`, in paint order, cover of the pixels of `cell` through `matrix`, default user space to
/// the page's raster; none where none of them meets it.
pub(crate) fn covered(
    fills: &[Fill],
    matrix: [f64; 6],
    cell: Region,
    cancel: &Cancel,
) -> Result<Option<Covered>, DrawError> {
    covered_until(fills, matrix, cell, &mut || crate::canceled(cancel))
}

/// [`covered`], the look at the stop being `stop`.
fn covered_until(
    fills: &[Fill],
    matrix: [f64; 6],
    cell: Region,
    stop: &mut impl FnMut() -> bool,
) -> Result<Option<Covered>, DrawError> {
    let [a, b, c, d, e, f] = matrix;
    let (e, f) = (e - f64::from(cell.x), f - f64::from(cell.y));
    let place = |[x, y]: [f64; 2]| [a * x + c * y + e, b * x + d * y + f];
    // What lies right of an edge is covered where the edge of an outer ring goes down the numbers of
    // the rows; a matrix that turns the page over turns every ring.
    let sign = if a * d - b * c > 0.0 { -1.0 } else { 1.0 };
    let [width, height] = [cell.width, cell.height].map(|side| side as usize);
    let mut out: Option<Covered> = None;
    let mut sums = Sums::default();
    let mut points = Vec::new();
    for (i, fill) in fills.iter().enumerate() {
        if i % FILLS_A_LOOK == 0 && stop() {
            return Err(DrawError::Canceled);
        }
        let [x0, y0, x1, y1] = fill.bounds;
        let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(place);
        let [left, top, right, bottom] = bounds_of(corners.iter());
        // The pixels of the tile under the fill's box.
        let low = |v: f64, most: usize| v.floor().clamp(0.0, most as f64) as usize;
        let high = |v: f64, most: usize| v.ceil().clamp(0.0, most as f64) as usize;
        let columns = low(left, width)..high(right, width);
        let rows = low(top, height)..high(bottom, height);
        if columns.is_empty() || rows.is_empty() {
            continue;
        }
        if stop() {
            return Err(DrawError::Canceled);
        }
        sums.clear([columns.len(), rows.len()]);
        let mut steps = 0;
        for ring in &fill.rings {
            let at = |[x, y]: [f32; 2]| {
                let [x, y] = place([x0 + f64::from(x), y0 + f64::from(y)]);
                [x - columns.start as f64, y - rows.start as f64]
            };
            let mut from = at(ring.start);
            // Piece by piece, for a ring may have a million of them.
            for piece in &ring.pieces {
                let [one, two, to] = piece.map(at);
                points.clear();
                points.push(from);
                flatten([from, one, two, to], NEAR, &mut points);
                for [p, q] in points.array_windows() {
                    steps += 1 + sums.edge(*p, *q, sign);
                    if steps >= STEPS_A_LOOK {
                        steps = 0;
                        if stop() {
                            return Err(DrawError::Canceled);
                        }
                    }
                }
                from = to;
            }
        }
        let out = out.get_or_insert_with(|| Covered {
            shares: vec![0.0; width * height],
            own: vec![None; width * height],
        });
        for (row, y) in rows.enumerate() {
            let at = y * width;
            let to = at + columns.start..at + columns.end;
            let (Some(shares), Some(own)) = (out.shares.get_mut(to.clone()), out.own.get_mut(to))
            else {
                continue;
            };
            let found = sums.row(row).zip(shares.iter_mut().zip(own));
            for ((share, middle), (sum, own)) in found {
                if share <= LEAST && !middle {
                    continue;
                }
                *sum += share;
                let stays = own.is_some_and(|own| match (middle, own.middle) {
                    (true, _) => false,
                    (false, true) => true,
                    (false, false) => share + LEAST < own.share,
                });
                if !stays {
                    *own = Some(Own {
                        object: fill.object,
                        color: fill.color,
                        share,
                        middle,
                    });
                }
            }
        }
    }
    Ok(out)
}

/// The areas under the edges of one fill, row by row: of each pixel what it has more than the one left
/// of it, and the same of the sides its middle lies on.
#[derive(Default)]
struct Sums {
    size: [usize; 2],
    areas: Vec<f32>,
    middles: Vec<i32>,
}

impl Sums {
    /// Two columns more than the pixels: what an edge on the right side adds past it.
    fn across(&self) -> usize {
        self.size[0] + 2
    }

    fn clear(&mut self, size: [usize; 2]) {
        self.size = size;
        let count = self.across() * size[1];
        self.areas.clear();
        self.areas.resize(count, 0.0);
        self.middles.clear();
        self.middles.resize(count, 0);
    }

    /// The share of each pixel of a row, and whether its middle is covered.
    fn row(&self, row: usize) -> impl Iterator<Item = (f32, bool)> + '_ {
        let from = row * self.across();
        let of = from..from + self.size[0];
        let areas = self.areas.get(of.clone()).into_iter().flatten();
        let middles = self.middles.get(of).into_iter().flatten();
        areas
            .zip(middles)
            .scan((0.0f32, 0), |(area, middle), (a, m)| {
                *area += a;
                *middle += m;
                Some((area.clamp(0.0, 1.0), *middle > 0))
            })
    }

    /// Adds what lies right of the edge `p`-`q`. Cut at the sides: what lies left of them counts as
    /// lying on the left one, what lies right of them adds nothing, and so what is above and below.
    /// Gives the number of rows it went through.
    fn edge(&mut self, p: [f64; 2], q: [f64; 2], sign: f64) -> usize {
        if !p.iter().chain(&q).all(|v| v.is_finite()) || p[1] == q[1] {
            return 0;
        }
        let sign = if q[1] > p[1] { sign } else { -sign };
        let [p, q] = if q[1] > p[1] { [p, q] } else { [q, p] };
        let [width, height] = self.size.map(|side| side as f64);
        // Not at the side itself: there the rounding of `x_at` may leave a trace in the last column.
        if p[0] > width && q[0] > width {
            return 0;
        }
        // Not up to the side: there the rounding of the crossing may part a row in two sums.
        let left = p[0] <= -1.0 && q[0] <= -1.0;
        let slope = (q[0] - p[0]) / (q[1] - p[1]);
        let x_at = |y: f64| p[0] + (y - p[1]) * slope;
        let (top, bottom) = (p[1].max(0.0), q[1].min(height));
        if top >= bottom {
            return 0;
        }
        let rows = top.floor() as usize..bottom.ceil() as usize;
        for row in rows.clone() {
            let (y0, y1) = (top.max(row as f64), bottom.min(row as f64 + 1.0));
            let start = row * self.across();
            if left {
                // What `part` adds for an edge on the left side.
                if let Some(to) = self.areas.get_mut(start) {
                    *to += (sign * (y1 - y0)) as f32;
                }
            } else {
                // Where it passes a side within the row, it is taken in parts.
                let [one, other] = [0.0, width].map(|side| {
                    let y = p[1] + (side - p[0]) / slope;
                    if y > y0 && y < y1 { y } else { y1 }
                });
                let mut cuts = [y0, one, other, y1];
                cuts.sort_by(f64::total_cmp);
                for [from, to] in cuts.array_windows() {
                    if to > from {
                        let ends = [x_at(*from), x_at(*to)].map(|x| x.clamp(0.0, width));
                        self.part(row, ends, sign * (to - from));
                    }
                }
            }
            let middle = row as f64 + 0.5;
            if p[1] <= middle && middle < q[1] {
                // The first pixel whose middle is right of it.
                let first = (x_at(middle) - 0.5).ceil().clamp(0.0, width) as usize;
                if let Some(to) = self.middles.get_mut(start + first) {
                    *to += if sign > 0.0 { 1 } else { -1 };
                }
            }
        }
        rows.len()
    }

    /// Of a part of an edge within a row and the sides, `high` rows high: to a pixel goes the mean over
    /// the part of how much of the pixel lies right of it.
    fn part(&mut self, row: usize, [p, q]: [f64; 2], high: f64) {
        let [low, most] = if p <= q { [p, q] } else { [q, p] };
        let wide = most - low;
        // The mean of what of the places left of `at` lies right of the part.
        let right = |at: f64| match at {
            at if at >= most => at - (low + most) / 2.0,
            at if at <= low => 0.0,
            at => (at - low) * (at - low) / (2.0 * wide),
        };
        let first = low.floor() as usize;
        let from = row * self.across() + first;
        let last = most.floor() as usize - first;
        let Some(to) = self.areas.get_mut(from..=from + last + 1) else {
            return;
        };
        let mut before = 0.0;
        for (place, to) in to.iter_mut().enumerate() {
            let at = (first + place) as f64;
            let share = match place > last {
                true => 1.0,
                false => right(at + 1.0) - right(at),
            };
            *to += (high * (share - before)) as f32;
            before = share;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PaintsOut;
    use crate::dashes;
    use crate::geometry::Painted;
    use crate::{Drawn, EngineRender, Kept, LayerChoice, LineWeight, PlatesRequest, Render, Tile};
    use ifpdf_view_document::Document;

    const SIDE: u32 = 96;
    /// The device matrix of a page of [`SIDE`] at 72 ppi: it turns the page over.
    const OVER: [f64; 6] = [1.0, 0.0, 0.0, -1.0, 0.0, SIDE as f64];

    /// The page of this content, `/D0` to `/D2` the levels of three colors, `/L0` a layer the file may
    /// have, `/F0` a font that is not in the file.
    fn page(content: &str) -> Vec<u8> {
        let resources = "/Properties << /L0 5 0 R /D0 << /Color [1 0 0] >> /D1 << /Color [0 0 1] >> \
             /D2 << /Color [0.5] >> >> \
             /Font << /F0 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";
        crate::dashes::pdf([SIDE as usize; 2], resources, content)
    }

    fn painted(content: &str) -> Painted {
        let document = Document::open(page(content)).expect("the page opens");
        Painted::of_lines(
            &document,
            1,
            &LayerChoice::Document,
            &PaintsOut::default(),
            &Cancel::new(),
        )
        .expect("the walk")
    }

    fn whole() -> Region {
        Region {
            x: 0,
            y: 0,
            width: SIDE,
            height: SIDE,
        }
    }

    /// The shares of the whole page and whether the pixels' middles are covered, taken as the tiles of
    /// these columns and rows.
    fn shares(painted: &Painted, sides: &[u32]) -> Vec<(f32, bool)> {
        let mut out = vec![(0.0, false); (SIDE * SIDE) as usize];
        for y in sides.array_windows::<2>() {
            for x in sides.array_windows::<2>() {
                let cell = Region {
                    x: x[0],
                    y: y[0],
                    width: x[1] - x[0],
                    height: y[1] - y[0],
                };
                let found = covered(painted.fills(), OVER, cell, &Cancel::new());
                let Some(found) = found.expect("no stop") else {
                    continue;
                };
                for (at, (share, own)) in (0..).zip(found.shares.iter().zip(found.own)) {
                    let (column, row) = (x[0] + at % cell.width, y[0] + at / cell.width);
                    let middle = own.is_some_and(|own| own.middle);
                    out[(row * SIDE + column) as usize] = (share.min(1.0), middle);
                }
            }
        }
        out
    }

    /// A circle of four cubics.
    fn round_ring([x, y]: [f64; 2], r: f64) -> Edge {
        let k = r * 0.552_284_75;
        let segments = vec![
            [[x + r, y + k], [x + k, y + r], [x, y + r]],
            [[x - k, y + r], [x - r, y + k], [x - r, y]],
            [[x - r, y - k], [x - k, y - r], [x, y - r]],
            [[x + k, y - r], [x + r, y - k], [x + r, y]],
        ];
        Edge::Curves {
            start: [x + r, y],
            segments,
            closed: true,
        }
    }

    /// `count` letters "o" side by side: a ring and its hole.
    fn letters(count: usize) -> Vec<Edge> {
        (0..count)
            .flat_map(|i| {
                let at = [7.0 * i as f64, 0.0];
                [round_ring(at, 3.0), round_ring(at, 1.5)]
            })
            .collect()
    }

    fn found(edges: &[Edge]) -> Vec<Found> {
        edges.iter().filter_map(Found::of).collect()
    }

    /// The rule as it says it: every ring asks every other.
    fn all_by_all(found: &[Found]) -> Vec<usize> {
        (found.iter().enumerate())
            .map(|(i, ring)| {
                let others = found.iter().enumerate().filter(|(j, _)| *j != i);
                others.filter(|(_, other)| other.holds(ring)).count()
            })
            .collect()
    }

    fn polygon(points: [[f64; 2]; 4]) -> Edge {
        Edge::Line {
            points: points.to_vec(),
            closed: true,
        }
    }

    /// Its first side is the right one, so the box may lie on a low side of another that holds it.
    fn square([x0, y0, x1, y1]: [f64; 4]) -> Edge {
        polygon([[x1, y0], [x1, y1], [x0, y1], [x0, y0]])
    }

    fn diamond([x0, y0, x1, y1]: [f64; 4]) -> Edge {
        let [x, y] = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
        polygon([[x1, y], [x, y1], [x0, y], [x, y0]])
    }

    /// A line, a column or a block of letters in any order: rings in holes in rings to a depth of
    /// four, on a low side of the one round them or off it, some with a box twice, some all in a
    /// frame.
    fn seeded(seed: u64) -> Vec<Edge> {
        let mut state = seed + 1;
        let mut below = move |most: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % most
        };
        let [columns, rows] = [[30, 1], [1, 30], [10, 4]][seed as usize % 3];
        let mut out = Vec::new();
        if below(2) == 0 {
            let [right, top] = [columns, rows].map(|count| 20.0 * f64::from(count));
            out.push(square([-2.0, -2.0, right, top]));
        }
        for at in 0..columns * rows {
            let [x, y] = [at % columns, at / columns].map(|place| 20.0 * f64::from(place));
            let mut side = [x, y, x + 16.0, y + 16.0];
            let depth = 1 + below(4);
            for level in 1..=depth {
                let leaf = level == depth && below(3) == 0;
                out.push(if leaf { diamond(side) } else { square(side) });
                if below(8) == 0 {
                    let twice = if below(2) == 0 { diamond } else { square };
                    out.push(twice(side));
                }
                let [x0, y0, x1, y1] = side;
                side = [
                    x0 + below(3) as f64,
                    y0 + below(3) as f64,
                    x1 - 1.0 - below(2) as f64,
                    y1 - 1.0 - below(2) as f64,
                ];
            }
        }
        for i in (1..out.len()).rev() {
            out.swap(i, below(i as u64 + 1) as usize);
        }
        out
    }

    #[test]
    fn the_rings_round_a_ring_are_those_of_all_by_all() {
        for seed in 0..60 {
            let found = found(&seeded(seed));
            let round = rounds(&found, &Cancel::new(), Found::holds).expect("no stop");
            assert_eq!(round, all_by_all(&found), "seed {seed}");
        }
    }

    #[test]
    fn an_object_of_many_rings_stops() {
        let edges = letters(FILLS_A_LOOK);
        let cancel = Cancel::new();
        cancel.cancel();
        let made = Fill::of(0, 0, &edges, &cancel);
        assert!(matches!(made, Err(DrawError::Canceled)), "{made:?}");
        // A stop that comes while the rings are asked.
        let cancel = Cancel::new();
        let stopping = |other: &Found, ring: &Found| {
            cancel.cancel();
            other.holds(ring)
        };
        let asked = rounds(&found(&edges), &cancel, stopping);
        assert!(matches!(asked, Err(DrawError::Canceled)), "{asked:?}");
    }

    /// The stripes lie one above the other in a stack wider than it is high: along its longer side
    /// each would ask every other.
    #[test]
    fn a_line_of_letters_asks_few_of_its_rings() {
        let stripes: Vec<Edge> = (0..400)
            .map(|i| 2.0 * f64::from(i))
            .map(|y| square([0.0, y, 1_000.0, y + 1.0]))
            .collect();
        for (name, edges) in [("letters", letters(4_000)), ("stripes", stripes)] {
            let found = found(&edges);
            let mut asked = 0;
            let counted = |other: &Found, ring: &Found| {
                asked += 1;
                other.holds(ring)
            };
            rounds(&found, &Cancel::new(), counted).expect("no stop");
            assert!(asked < 20 * found.len(), "{name}: {asked}");
        }
    }


    #[test]
    #[ignore = "a probe, run by hand with --release"]
    fn fill_of_ten_thousand_letters() {
        let edges = letters(10_000);
        let least = (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                let fill = Fill::of(0, 0, &edges, &Cancel::new());
                std::hint::black_box(fill.expect("no stop"));
                start.elapsed()
            })
            .min();
        println!("Fill::of, 10,000 letters, 20,000 rings, least of 5: {least:?}");
    }

    /// The fill of these edges.
    fn filled(edges: &[Edge]) -> [Fill; 1] {
        let fill = Fill::of(0, 0, edges, &Cancel::new()).expect("no stop");
        [fill.expect("a fill")]
    }

    /// Defects: the steps counted anew at each ring, of which no letter has enough; the stop looked at
    /// between the rings alone.
    #[test]
    fn a_fill_looks_at_the_stop_inside() {
        // All but a few of them right of the tile.
        let row = filled(&letters(10_000));
        let points = (0..20_000).map(|i| {
            let turn = f64::from(i) / 20_000.0 * std::f64::consts::TAU;
            [48.0 + 40.0 * turn.cos(), 48.0 + 40.0 * turn.sin()]
        });
        let ring = filled(&[Edge::Line {
            points: points.collect(),
            closed: true,
        }]);
        for (name, fill, least) in [("letters", &row, 40), ("one ring", &ring, 4)] {
            let mut looks = 0;
            let found = covered_until(fill, OVER, whole(), &mut || {
                looks += 1;
                false
            });
            assert!(found.expect("no stop").is_some(), "{name}: on the tile");
            assert!(looks >= least, "{name}: {looks}");
        }
        // The first two are those before the fill.
        let mut looks = 0;
        let stopped = covered_until(&row, OVER, whole(), &mut || {
            looks += 1;
            looks == 3
        });
        assert!(matches!(stopped, Err(DrawError::Canceled)));
        assert_eq!(looks, 3);
    }


    #[test]
    #[ignore = "a probe, run by hand"]
    fn covered_of_many_rings() {
        use std::time::{Duration, Instant};
        const TILE: u32 = 256;
        fn least(mut run: impl FnMut()) -> Duration {
            let times = (0..5).map(|_| {
                let start = Instant::now();
                run();
                start.elapsed()
            });
            times.min().expect("five runs")
        }
        let tile = |name: &str, fills: &[Fill], matrix: [f64; 6], x: u32| {
            let cell = Region {
                x,
                y: 0,
                width: TILE,
                height: TILE,
            };
            let mut gap = Duration::MAX;
            let mut looks = 0;
            let time = least(|| {
                let (mut last, mut longest) = (Instant::now(), Duration::ZERO);
                looks = 0;
                let found = covered_until(fills, matrix, cell, &mut || {
                    looks += 1;
                    longest = longest.max(last.elapsed());
                    last = Instant::now();
                    false
                });
                std::hint::black_box(found.expect("no stop"));
                gap = gap.min(longest.max(last.elapsed()));
            });
            println!("covered, {name}: {time:?}; {looks} looks, at most {gap:?} apart");
        };

        const STRIPES: u32 = 20_000;
        let stripes: Vec<Edge> = (0..STRIPES)
            .map(|i| f64::from(2 * i))
            .map(|x| square([x, 0.0, x + 1.0, f64::from(TILE)]))
            .collect();
        let stripes = filled(&stripes);
        let over = [1.0, 0.0, 0.0, -1.0, 0.0, f64::from(TILE)];
        for (name, x) in [
            ("20,000 stripes, the first tile", 0),
            ("the middle tile", STRIPES),
            ("the last tile", 2 * STRIPES - TILE),
        ] {
            tile(name, &stripes, over, x);
        }

        const PAGE: f64 = 374.0;
        let squares: String = (0..6_000)
            .map(|i| 340.2 - 0.0567 * f64::from(i))
            .map(|side| {
                let from = (PAGE - side) / 2.0;
                format!("{from:.4} {from:.4} {side:.4} {side:.4} re ")
            })
            .collect();
        let list = "/Properties << /D0 << /Color [1 0 0] >> >>";
        let content = in_level(0, &(squares + "f* "));
        let pdf = crate::dashes::pdf([PAGE as usize; 2], list, &content);
        let document = Document::open(pdf).expect("the page opens");
        let cancel = Cancel::new();
        let walk = || {
            Painted::of_lines(
                &document,
                1,
                &LayerChoice::Document,
                &PaintsOut::default(),
                &cancel,
            )
            .expect("the walk")
        };
        let time = least(|| {
            std::hint::black_box(walk());
        });
        println!("6,000 squares one in the other, the walk: {time:?}");
        let painted = walk();
        assert_eq!(painted.fills().len(), 1);
        println!("rings: {}", painted.fills()[0].rings.len());
        // The area and the numbers `lines.rs` asks for.
        let margin = f64::from(LineWeight::default().margin());
        let side = f64::from(TILE);
        let area = [-margin, PAGE - side - margin, side + margin, PAGE + margin];
        let time = least(|| {
            let found = painted.middles(area, [0.1, 1.0, 0.0], &cancel);
            std::hint::black_box(found.expect("no stop"));
        });
        println!("middles of the first tile: {time:?}");
        let over = [1.0, 0.0, 0.0, -1.0, 0.0, PAGE];
        tile("the first tile", painted.fills(), over, 0);
    }

    /// The area of `ring`, in page points, within the pixel at `x`, `y`: the ring cut by the pixel's
    /// four sides in turn, then the area of what is left.
    fn exact(ring: &[[f64; 2]], x: u32, y: u32) -> f64 {
        let [x, y] = [f64::from(x), f64::from(SIDE - 1 - y)];
        let mut left = ring.to_vec();
        for (axis, side, sign) in [
            (0, x, 1.0),
            (0, x + 1.0, -1.0),
            (1, y, 1.0),
            (1, y + 1.0, -1.0),
        ] {
            let depth = |point: &[f64; 2]| (point[axis] - side) * sign;
            let next = left.iter().cycle().skip(1);
            let mut cut = Vec::new();
            for (p, q) in left.iter().zip(next) {
                let (from, to) = (depth(p), depth(q));
                if from >= 0.0 {
                    cut.push(*p);
                }
                if (from >= 0.0) != (to >= 0.0) {
                    let t = from / (from - to);
                    cut.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
                }
            }
            left = cut;
        }
        let next = left.iter().cycle().skip(1);
        let twice: f64 = left
            .iter()
            .zip(next)
            .map(|(p, q)| p[0] * q[1] - q[0] * p[1])
            .sum();
        twice.abs() / 2.0
    }

    fn subpath(points: &[[f64; 2]]) -> String {
        let path: Vec<String> = (points
            .iter()
            .zip(["m"].into_iter().chain(["l"].into_iter().cycle())))
        .map(|([x, y], operator)| format!("{x} {y} {operator} "))
        .collect();
        path.concat() + "h "
    }

    fn back(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
        points.iter().rev().copied().collect()
    }

    fn in_level(level: usize, inside: &str) -> String {
        format!("/IFPDFLine /D{level} BDC {inside}EMC ")
    }





    #[test]
    fn a_fill_covers_by_its_area() {
        let sides = [[8.25, 60.5], [20.5, 60.5], [20.5, 70.25], [8.25, 70.25]];
        let triangle = [[30.2, 58.3], [44.7, 61.9], [35.1, 71.6]];
        let outer = [[52.5, 56.25], [84.0, 56.25], [84.0, 88.5], [52.5, 88.5]];
        let hole = [[60.25, 64.5], [72.0, 64.5], [72.0, 80.75], [60.25, 80.75]];
        // Past the page on two sides: the tile in its corner lies wholly inside.
        let large = [[-4.0, -4.0], [44.6, -4.0], [44.6, 50.3], [-4.0, 50.3]];
        // A straight side closed by a curve.
        let bulge = [[56.0, 10.0], [56.0, 34.0], [84.0, 34.0], [84.0, 10.0]];
        let steps = (0..=4096).map(|step| {
            let t = f64::from(step) / 4096.0;
            let s = 1.0 - t;
            let parts = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
            [0, 1].map(|axis| {
                bulge
                    .iter()
                    .zip(parts)
                    .map(|(p, part)| p[axis] * part)
                    .sum()
            })
        });
        let curved: Vec<[f64; 2]> = steps.collect();
        for ways in 0..4 {
            let (one, two) = (ways & 1 == 0, ways & 2 == 0);
            let turned = |points: &[[f64; 2]], way: bool| match way {
                true => points.to_vec(),
                false => back(points),
            };
            let mut content = String::from("0 g ");
            for ring in [&sides[..], &triangle, &large] {
                content += &in_level(0, &(subpath(&turned(ring, one)) + "f "));
            }
            let rings = subpath(&turned(&outer, one)) + &subpath(&turned(&hole, two));
            content += &in_level(0, &(rings + "f* "));
            let [a, b, c, d] = match one {
                true => bulge,
                false => [bulge[3], bulge[2], bulge[1], bulge[0]],
            };
            let curve = format!(
                "{} {} m {} {} {} {} {} {} c h f ",
                a[0], a[1], b[0], b[1], c[0], c[1], d[0], d[1]
            );
            content += &in_level(0, &curve);
            let painted = painted(&content);
            assert_eq!(painted.fills().len(), 5);
            let one_tile = shares(&painted, &[0, SIDE]);
            let tiles = shares(&painted, &[0, 53, 64, SIDE]);
            for (at, ((share, middle), (parted, own))) in (0..).zip(one_tile.iter().zip(&tiles)) {
                let (x, y) = (at % SIDE, at / SIDE);
                let area: f64 = [&sides[..], &triangle, &large, &outer]
                    .map(|ring| exact(ring, x, y))
                    .iter()
                    .sum();
                let round = exact(&curved, x, y);
                let expected = area - exact(&hole, x, y) + round;
                // The curve is flattened to a sixteenth of a pixel, over a diagonal at the most.
                let part = round > 0.0 && round < 1.0;
                let near = 1.0 / 255.0 + if part { NEAR * 2.0_f64.sqrt() } else { 0.0 };
                let off = (f64::from(*share) - expected).abs();
                assert!(off <= near, "{ways}: {share} for {expected} at {x}, {y}");
                assert!(
                    (share - parted).abs() < 1.0e-3,
                    "{ways}: the tiles at {x}, {y}"
                );
                assert_eq!(middle, own, "{ways}: the middle at {x}, {y}");
            }
        }

        // An O in the letters shown for a font that is not in the file, as it is and mirrored.
        for mirrored in [false, true] {
            let place = if mirrored {
                "-60 0 0 60 80 24"
            } else {
                "60 0 0 60 14 24"
            };
            let content = in_level(0, &format!("BT /F0 1 Tf {place} Tm (O) Tj ET "));
            let painted = painted(&content);
            let [x0, y0, x1, y1] = painted.fills()[0].bounds;
            let [column, row] = [(x0 + x1) / 2.0, 96.0 - (y0 + y1) / 2.0].map(|v| v as usize);
            // Whole in a tile, and cut within its left stroke with the hole whole.
            let cut = x0.ceil() as u32 + 2;
            for tiles in [&[0, SIDE][..], &[0, cut, SIDE]] {
                let found = shares(&painted, tiles);
                let line = &found[row * SIDE as usize..][..SIDE as usize];
                assert_eq!(line[column].0, 0.0, "the hole, {mirrored}, {tiles:?}");
                let first = line.iter().position(|(share, _)| *share > 0.999);
                let left = first.expect("the left stroke") as f64;
                assert!(left < x0 + 4.0, "{left} from {x0}, {mirrored}, {tiles:?}");
                assert!(line[column..].iter().any(|(share, _)| *share > 0.999));
                assert_eq!(line[x1 as usize + 2].0, 0.0, "beside it");
            }
        }

        // Four corners of 8 bytes at the least, beside what the object itself counts.
        let content = in_level(0, &(subpath(&sides) + "f "));
        let (_, kept) = drawn(page(&content));
        assert!(kept.held() - kept.store_held() >= crate::geometry::OBJECT_BYTES + 4 * 8);
    }

    /// The page as the window's drawer has it, a page of lines, in one tile.
    fn drawn(pdf: Vec<u8>) -> (Tile, Kept) {
        drawn_in(pdf, whole(), LineWeight::default())
    }

    /// The tile `region` of such a page asked alone, its lines at `lines`.
    fn drawn_in(pdf: Vec<u8>, region: Region, lines: LineWeight) -> (Tile, Kept) {
        tile_in(&of_lines(pdf), region, lines)
    }

    /// The document of such a page.
    fn of_lines(pdf: Vec<u8>) -> Document {
        let made = ifpdf_view_document::MadeOf {
            id: String::from("test.fills"),
            format: String::from("Fills"),
            bytes: 1,
            hash: [0; 32],
            hash_time: std::time::Duration::ZERO,
            time: std::time::Duration::ZERO,
            lines: true,
        };
        Document::open_made(pdf, made).expect("the page opens")
    }

    /// The page of `document` in one tile, one sample to a pixel.
    fn tile_of(document: &Document) -> (Tile, Kept) {
        tile_in(document, whole(), LineWeight::default())
    }

    /// The tile `region` of `document` asked alone, its lines at `lines`.
    fn tile_in(document: &Document, region: Region, lines: LineWeight) -> (Tile, Kept) {
        let kept = Kept::with_cut_pages(document, crate::KEPT_BYTES, crate::CUT_PAGE_BYTES);
        (tile_kept(document, region, lines, &kept), kept)
    }

    /// [`tile_in`] with the store `kept` of the document.
    fn tile_kept(document: &Document, region: Region, lines: LineWeight, kept: &Kept) -> Tile {
        let request = PlatesRequest {
            region,
            max_k: 1,
            kept: Some(kept.clone()),
            drawn: Drawn {
                lines,
                output: crate::output_key(document),
                tilt: document.tilt(),
                ..Drawn::default()
            },
            ..crate::tiles::tests::need(0, 0, 1, 1)
        };
        let drawn = EngineRender.plates(document, &request).expect("the tiles");
        drawn.into_iter().next().expect("one tile")
    }

    /// of a page of lines alone shown at an angle nothing is drawn past its four
    /// corners, though its lines run on there. Defect: lines over the surround, which the page's own
    /// edge cuts when it is upright.
    #[test]
    fn lines_end_at_the_corners_of_a_page_at_an_angle() {
        let lines: String = (0..12)
            .map(|row| format!("-200 {0} m 300 {0} l S ", 4 + 8 * row))
            .collect();
        let pdf = page(&format!("4 w 1 0 0 RG {}", in_level(0, &lines)));
        let tilt = ifpdf_view_document::Tilt::of(30_000).expect("within 45 degrees");
        let document = of_lines(pdf).tilted(tilt);
        let raster = EngineRender.raster(&document, 1, 72).expect("the raster");
        let (width, height) = raster;
        let whole = Region {
            x: 0,
            y: 0,
            width,
            height,
        };
        let (tile, _) = tile_in(&document, whole, LineWeight::default());

        let sides = [f64::from(SIDE); 2];
        let [a, b, c, d, e, f] = tilt.affine(sides);
        let down = f64::from(height) - tilt.size(sides)[1];
        let share = &tile.lines.as_ref().expect("lines of View's own").share;
        let (mut inside, mut off) = (0, 0);
        for at in 0..(width * height) as usize {
            let x = f64::from(at as u32 % width) + 0.5 - e;
            let y = f64::from(at as u32 / width) + 0.5 - down - f;
            let on = [a * x + b * y, c * x + d * y];
            let drawn = share[at] > 0 || tile.plates.iter().any(|plate| plate.samples[at] > 0);
            match on.iter().all(|at| (0.0..=sides[0]).contains(at)) {
                true => inside += usize::from(drawn),
                false => {
                    assert!(!drawn, "drawn off the page at {at} of {raster:?}");
                    off += 1;
                }
            }
        }
        // Each of the 12 lines is a pixel wide at least; at 30 degrees the corners are 0.87 of the page.
        let least = (12 * SIDE as usize, (SIDE * SIDE / 2) as usize);
        assert!(inside > least.0 && off > least.1, "{inside} and {off}");
    }




    #[test]
    fn the_lines_have_the_inks_of_the_given_profile() {
        use ifpdf_view_document::testing::pale_cmyk_profile;
        let given = crate::given("Given", pale_cmyk_profile("The lines").into());
        let given = given.expect("the profile is taken");
        let line = "10 48 m 86 48 l S ";
        let pdf = page(&format!(
            "0 g 0 0 96 96 re f 1 w 1 0 0 RG {}",
            in_level(0, line)
        ));
        let file = of_lines(pdf.clone());
        let under = file.under(Some(given.clone()));
        let kept = Kept::with_cut_pages(&file, crate::KEPT_BYTES, crate::CUT_PAGE_BYTES);
        let tile = |document: &Document, kept: &Kept| {
            tile_kept(document, whole(), LineWeight::default(), kept)
        };
        let before = tile(&file, &kept);
        let after = tile(&under, &kept);
        assert!(after.lines.is_some(), "a page of lines");
        assert_ne!(before.plates, after.plates);
        let anew = of_lines(pdf.clone()).under(Some(given.clone()));
        let (anew, _) = tile_in(&anew, whole(), LineWeight::default());
        assert_eq!(after.plates, anew.plates);

        let file = Document::open(pdf).expect("the page opens");
        let kept = Kept::with_cut_pages(&file, crate::KEPT_BYTES, crate::CUT_PAGE_BYTES);
        let walk = |document: &Document| {
            let layers = LayerChoice::Document;
            (kept.walk(document, 1, &layers, &PaintsOut::default(), &Cancel::new()))
                .expect("the walk")
        };
        let _held = [walk(&file), walk(&file.under(Some(given)))];
        assert_eq!(kept.walks_started(), 1);
    }

    /// A thing of a scene, its color the place of its level.
    enum Thing {
        Area(usize, Vec<[f64; 2]>),
        Line(usize, [[f64; 2]; 2]),
    }

    impl Thing {
        fn content(&self) -> String {
            match self {
                Thing::Area(color, ring) => in_level(*color, &(subpath(ring) + "f ")),
                Thing::Line(color, [[a, b], [c, d]]) => {
                    in_level(*color, &format!("{a} {b} m {c} {d} l S "))
                }
            }
        }

        /// Its share of a pixel and whether it covers the middle.
        fn at(&self, x: u32, y: u32) -> (f64, bool) {
            let middle = [f64::from(x) + 0.5, f64::from(SIDE - y) - 0.5];
            match self {
                Thing::Area(_, ring) => (exact(ring, x, y), inside(&[ring], middle)),
                Thing::Line(_, [p, q]) => {
                    let way = [q[0] - p[0], q[1] - p[1]];
                    let from = [middle[0] - p[0], middle[1] - p[1]];
                    let along =
                        (from[0] * way[0] + from[1] * way[1]) / (way[0] * way[0] + way[1] * way[1]);
                    let t = along.clamp(0.0, 1.0);
                    let off = (from[0] - t * way[0]).hypot(from[1] - t * way[1]);
                    let width = crate::LineWeight::default().width();
                    (
                        (width / 2.0 + 0.5 - off).clamp(0.0, 1.0),
                        off <= width / 2.0,
                    )
                }
            }
        }
    }

    /// The inks of a pixel of the tile.
    fn inks_of(tile: &Tile, x: u32, y: u32) -> Vec<(String, u8)> {
        let at = (y * SIDE + x) as usize;
        let mut inks: Vec<_> = (tile.plates.iter())
            .map(|plate| (plate.name.clone(), plate.samples[at]))
            .filter(|(_, sample)| *sample > 0)
            .collect();
        inks.sort();
        inks
    }

    const GROUND: &str = "0 g 0 0 96 96 re f 0 w 1 j 1 J ";




    #[test]
    fn who_has_a_pixel() {
        let square = |x: f64| vec![[x, 8.0], [x + 16.0, 8.0], [x + 16.0, 24.0], [x, 24.0]];
        let colors: String = [(0, 4.0), (1, 36.0), (2, 68.0)]
            .map(|(color, x)| Thing::Area(color, square(x)).content())
            .concat();
        let (sample, _) = drawn(page(&(GROUND.to_owned() + &colors)));
        let color = [12, 44, 76].map(|x| inks_of(&sample, x, 80));
        let ground = inks_of(&sample, 2, 2);
        for (one, other) in [(0, 1), (0, 2), (1, 2)] {
            assert_ne!(color[one], color[other]);
        }

        let over = [[10.0, 40.3], [70.0, 57.9]];
        let block = vec![[30.0, 30.0], [60.4, 30.0], [60.4, 70.0], [30.0, 70.0]];
        // Its left side in a pixel whose middle neither it nor the line covers.
        let beside = vec![[40.7, 20.0], [55.0, 20.0], [55.0, 80.0], [40.7, 80.0]];
        let near = [[39.65, 10.0], [39.55, 90.0]];
        // Two solids with a common side at 0.4 of a pixel.
        let left = vec![[10.0, 20.0], [40.4, 20.0], [40.4, 70.0], [10.0, 70.0]];
        let right = vec![[40.4, 20.0], [80.0, 20.0], [80.0, 70.0], [40.4, 70.0]];
        let scenes = [
            (
                "a line over a fill",
                vec![Thing::Area(0, block.clone()), Thing::Line(1, over)],
            ),
            (
                "a fill over a line",
                vec![Thing::Line(1, over), Thing::Area(0, block)],
            ),
            (
                "side by side",
                vec![Thing::Area(0, beside.clone()), Thing::Line(1, near)],
            ),
            (
                "side by side, turned",
                vec![Thing::Line(1, near), Thing::Area(0, beside)],
            ),
            (
                "a side",
                vec![Thing::Area(0, left.clone()), Thing::Area(1, right.clone())],
            ),
            (
                "a side, turned",
                vec![Thing::Area(1, right), Thing::Area(0, left)],
            ),
        ];
        for (what, things) in scenes {
            let content: String = things.iter().map(Thing::content).collect();
            let (tile, _) = drawn(page(&(GROUND.to_owned() + &content)));
            let lines = tile.lines.as_ref().expect("a page of lines");
            for at in 0..SIDE * SIDE {
                let (x, y) = (at % SIDE, at / SIDE);
                let (mut fills, mut line, mut has) = (0.0, 0.0_f64, None);
                for thing in &things {
                    let (share, middle) = thing.at(x, y);
                    let own = match thing {
                        Thing::Area(color, _) => {
                            fills += share;
                            *color
                        }
                        Thing::Line(color, _) => {
                            line = line.max(share);
                            *color
                        }
                    };
                    has = match has {
                        Some((_, true, _)) if !middle => has,
                        Some((most, false, _)) if !middle && share < most => has,
                        _ if share > 0.0 => Some((share, middle, own)),
                        _ => has,
                    };
                }
                let expected = fills.min(1.0).max(line) * 255.0;
                let share = f64::from(lines.share[at as usize]);
                assert!(
                    (share - expected).abs() <= 1.0,
                    "{what}: {share} for {expected} at {x}, {y}"
                );
                let own = inks_of(&tile, x, y);
                match has {
                    Some((.., has)) if share > 1.0 => {
                        assert_eq!(own, color[has], "{what} at {x}, {y}");
                    }
                    _ if share == 0.0 => assert_eq!(own, ground, "{what} at {x}, {y}"),
                    _ => {}
                }
            }
        }

        // On a layer that is off, beside one with no layer.
        let ring = |x: f64| Thing::Area(0, square(x)).content();
        let content = format!("{GROUND}/OC /L0 BDC {}EMC {}", ring(4.0), ring(36.0));
        // The layer comes with an update after the page.
        let mut pdf = String::from_utf8(page(&content)).expect("a text");
        let (_, before) = pdf.split_once("startxref\n").expect("the table's place");
        let before = before.lines().next().expect("a number").to_owned();
        let mut table = String::new();
        let layer = "/OCProperties << /OCGs [5 0 R] /D << /OFF [5 0 R] >> >>";
        for (id, object) in [
            (1, format!("/Type /Catalog /Pages 2 0 R {layer}")),
            (5, String::from("/Type /OCG /Name (Off)")),
        ] {
            table += &format!("{id} 1\n{:010} 00000 n \n", pdf.len());
            pdf += &format!("{id} 0 obj\n<< {object} >>\nendobj\n");
        }
        let start = pdf.len();
        pdf += &format!(
            "xref\n{table}trailer\n<< /Size 6 /Root 1 0 R /Prev {before} >>\n\
             startxref\n{start}\n%%EOF\n"
        );
        let (tile, _) = drawn(pdf.into_bytes());
        assert_eq!(inks_of(&tile, 12, 80), ground, "off");
        assert_eq!(inks_of(&tile, 44, 80), color[0], "with no layer");

        // No ground, and the first object is a fill of the drawing.
        let (tile, _) = drawn(page(&format!("0 w {}{}", ring(4.0), ring(36.0))));
        assert_eq!(inks_of(&tile, 12, 80), color[0], "the first fill");
        assert_eq!(inks_of(&tile, 28, 80), [], "the bare page");
        assert_eq!(
            tile.lines.as_ref().expect("lines").share[80 * SIDE as usize + 28],
            0
        );
    }




    #[test]
    fn the_ground_of_a_page_with_no_level() {
        let with_layer = |state: &str, first: &str| {
            let layers = format!(
                "<< /Type /Catalog /Pages 2 0 R \
                 /OCProperties << /OCGs [5 0 R] /D << /{state} [5 0 R] >> >> >>"
            );
            let content = format!("0 0 0 1 k {first} 0 0 0 1 K 1 w 10 80 m 86 80 l S");
            let layer = "<< /Type /OCG /Name (Layer) >>";
            let pdf = updated(page(&content), [(1, layers.as_str()), (5, layer)]);
            let (tile, _) = drawn(pdf);
            assert!(tile.lines.is_some(), "{first}: a page of lines");
            tile.ground("Black")
        };
        let ground = |first: &str| with_layer("OFF", first);
        assert_eq!(ground("0 0 96 96 re f"), 255);
        let in_layer = "/OC /L0 BDC 0 0 96 96 re f EMC";
        assert_eq!(ground(in_layer), 0, "off");
        assert_eq!(with_layer("ON", in_layer), 0, "in a layer that is on");
        assert_eq!(ground("0 0 96 20 re f"), 0, "less than the crop box");
        // At the width 0, for a wider stroke makes the object's box larger than its rectangle.
        assert_eq!(ground("0 w 0 0 96 96 re B"), 0, "stroked too");
        assert_eq!(ground("0 0 m 96 0 l 0 96 l h f"), 0, "three corners");
        assert_eq!(ground("0 0 96 96 re 30 30 20 20 re f*"), 0, "a hole");
    }

    /// The tint transform of a made-up ink.
    const INK: &str = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 1 0] /N 1 >>";

    /// The page of this content by the rules of the interface ("A page of lines"): `/C0` to `/C2` inks
    /// of its own, `/C3` the space of all plates, `/P0` a pattern, `/F0` a font that is not in the file;
    /// the lists `/Solid`, `/Dashed`, `/Red`, the layer `/L0`, and `/Ref` and the form `/Fm` where the
    /// file has them.
    fn ruled(content: &str) -> Vec<u8> {
        let space = |name: &str| format!("[/Separation /{name} /DeviceCMYK {INK}]");
        let [cut, fold, size, all] = ["BoardCut", "Board#23Fold", "Size", "All"].map(space);
        let resources = format!(
            "/ColorSpace << /C0 {cut} /C1 {fold} /C2 {size} /C3 {all} >> \
             /Properties << /Solid << >> /Dashed << /Dash [12 8] >> /Red << /Color [1 0 0] >> \
             /Ref 5 0 R /L0 << /Type /OCG /Name (Layer) >> >> /XObject << /Fm 6 0 R >> \
             /Pattern << /P0 << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceCMYK \
             /Coords [0 0 96 0] /Function {INK} >> >> >> \
             /Font << /F0 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>"
        );
        crate::dashes::pdf([SIDE as usize; 2], &resources, content)
    }

    /// The file with these objects more, by an update.
    fn updated(pdf: Vec<u8>, objects: [(u32, &str); 2]) -> Vec<u8> {
        let mut pdf = String::from_utf8(pdf).expect("a text");
        let (_, before) = pdf.rsplit_once("startxref\n").expect("the table's place");
        let before = before.lines().next().expect("a number").to_owned();
        let mut table = String::new();
        for (id, object) in objects {
            table += &format!("{id} 1\n{:010} 00000 n \n", pdf.len());
            pdf += &format!("{id} 0 obj\n{object}\nendobj\n");
        }
        let start = pdf.len();
        pdf += &format!(
            "xref\n{table}trailer\n<< /Size 7 /Root 1 0 R /Prev {before} >>\n\
             startxref\n{start}\n%%EOF\n"
        );
        pdf.into_bytes()
    }

    /// The ground, a line, its arrowhead, a dashed line, a letter and a square filled and stroked in
    /// two inks.
    const RULED: [&str; 6] = [
        "0 0 0 0 k 0 0 96 96 re f 0.3 w 1 j 1 J ",
        "/IFPDFLine /Solid BDC /C0 CS 1 SCN 10 80 m 86 80 l S EMC ",
        "/IFPDFLine /Solid BDC /C0 cs 1 scn 86 80 m 74 85 l 74 75 l h f EMC ",
        "/IFPDFLine /Dashed BDC /C1 CS 1 SCN 10 60 m 86 60 l S EMC ",
        "/IFPDFLine BMC /C2 cs 1 scn BT /F0 40 Tf 12 12 Td (I) Tj ET EMC ",
        "/IFPDFLine /Solid BDC /C2 cs 1 scn /C0 CS 1 SCN 60 12 20 20 re B EMC ",
    ];





    #[test]
    fn a_pixel_has_the_inks_of_the_page() {
        let dots = "/IFPDFLine /Solid BDC /C0 CS 1 SCN 20.5 45.5 m 20.51 45.5 l S \
             40.5 45.5 m 40.5 45.5 l S EMC ";
        let pdf = ruled(&(RULED.concat() + dots));
        let (tile, _) = drawn(pdf.clone());
        assert!(tile.lines.is_some(), "a page of lines");
        let document = Document::open(pdf).expect("the page opens");
        let info = document.info(&Cancel::new());
        let listed = ifpdf_view_document::inks(info.inks().expect("the inks"));
        for (what, [x, y], ink) in [
            ("the solid line", [40, 16], Some("BoardCut")),
            ("the arrowhead", [77, 14], Some("BoardCut")),
            ("a dash", [38, 36], Some("Board#23Fold")),
            ("a gap", [28, 36], None),
            ("the letter", [17, 70], Some("Size")),
            ("the square", [70, 74], Some("Size")),
            ("its side", [60, 74], Some("BoardCut")),
            ("a line of 0.01 points", [20, 50], Some("BoardCut")),
            ("a line of no length", [40, 50], None),
        ] {
            let expected: Vec<_> = ink.iter().map(|ink| (ink.to_string(), 255)).collect();
            assert_eq!(inks_of(&tile, x, y), expected, "{what}");
            let known = |ink: &&str| listed.iter().any(|one| one.name == **ink);
            assert!(ink.iter().all(known), "{what}: {listed:?}");
        }
    }




    #[test]
    fn a_page_that_breaks_a_rule_is_the_pdf() {
        let letter = RULED[4].replace("/IFPDFLine BMC ", "").replace("EMC ", "");
        let corner = "1 0 0 0 k 0 0 m 96 0 l 0 96 l h f 0.3 w 1 j 1 J ".to_owned();
        for (what, at, instead) in [
            ("a letter in no level", 4, letter),
            ("a ground that is a triangle", 0, corner),
        ] {
            let mut content = RULED.map(str::to_owned);
            content[at] = instead;
            let pdf = ruled(&content.concat());
            let (tile, kept) = drawn(pdf.clone());
            let document = Document::open(pdf).expect("the page opens");
            let (plain, _) = tile_of(&document);
            assert!(tile.lines.is_none(), "{what}: no lines of View's");
            assert_eq!(tile.plates, plain.plates, "{what}");
            // The tools read the walk the tiles asked for.
            let walk = kept.walk(
                &document,
                1,
                &LayerChoice::Document,
                &PaintsOut::default(),
                &Cancel::new(),
            );
            assert!(walk.is_ok(), "{what}: {walk:?}");
            assert_eq!(kept.walks_started(), 1, "{what}");
        }
    }

    /// the rules of the interface's "A page of lines", a branch of the reading to a row.
    /// Red here with a rule changed means a new number of the interface.
    #[test]
    fn the_rules_of_a_page_of_lines() {
        let told = |content: &str| {
            let list = "<< /Dash [12 8] >>";
            let arrow = "0 1 1 0 k 10 10 20 20 re f";
            let form = format!(
                "<< /Type /XObject /Subtype /Form /BBox [0 0 96 96] /Length {} >>\n\
                 stream\n{arrow}\nendstream",
                arrow.len()
            );
            let pdf = updated(ruled(content), [(5, list), (6, &form)]);
            let document = Document::open(pdf).expect("the page opens");
            let engine = crate::engine_of(&document).expect("the engine's");
            let mut options = ifpdf_geometry::Options::default();
            options.marked = true;
            let page = crate::page_of(&document, 1).expect("the page");
            let geometry =
                ifpdf_geometry::PageGeometry::new(engine, &page, &options).expect("the walk");
            dashes::told(&geometry, Some([0.0, 0.0, 96.0, 96.0]))
        };
        let line = "/C0 CS 1 SCN 10 80 m 86 80 l S EMC ";
        let area = "10 10 20 20 re f ";

        // The object, its pattern, and whether the level tells the color of its fill.
        for (what, content, object, pattern, color) in [
            (
                "a list by reference",
                format!("/IFPDFLine /Ref BDC {line}"),
                1,
                Some([12.0, 8.0]),
                None,
            ),
            (
                "a list in the content",
                format!("/IFPDFLine << /Dash [12 8] >> BDC {line}"),
                1,
                Some([12.0, 8.0]),
                None,
            ),
            ("no list", format!("/IFPDFLine BMC {line}"), 1, None, None),
            (
                "a color told for one to be converted",
                format!("/IFPDFLine /Red BDC 0 1 0 rg {area} EMC "),
                1,
                None,
                Some(true),
            ),
            (
                "a form in a level",
                String::from("/IFPDFLine BMC /Fm Do EMC "),
                2,
                None,
                Some(false),
            ),
        ] {
            let told = told(&(RULED[0].to_owned() + &content));
            let told = told.expect(what).expect(what);
            assert_eq!(told.objects.len(), 1, "{what}");
            let thing = told.objects.get(&object).expect(what);
            let lengths = thing.pattern.as_ref().map(|of| of.lengths.as_slice());
            assert_eq!(lengths, pattern.as_ref().map(|of| &of[..]), "{what}");
            let of_level = |place: usize| matches!(told.colors[place], dashes::Color::Told(_));
            assert_eq!(thing.fill.map(of_level), color, "{what}");
        }

        // After the ground and a good line, and a word of the reason.
        let good = RULED[1];
        for (what, content, reason) in [
            (
                "a letter in no level",
                "/C2 cs 1 scn BT /F0 40 Tf 12 12 Td (I) Tj ET ".to_owned(),
                "in no level",
            ),
            (
                "a list not in /Properties",
                format!("/IFPDFLine /None BDC {line}"),
                "/Properties",
            ),
            (
                "an unknown key",
                format!("/IFPDFLine << /Width 1 >> BDC {line}"),
                "unknown key",
            ),
            (
                "three lengths",
                format!("/IFPDFLine << /Dash [6 2 6] >> BDC {line}"),
                "/Dash",
            ),
            (
                "a color of four numbers",
                format!("/IFPDFLine << /Color [0 0 0 1] >> BDC {line}"),
                "/Color",
            ),
            (
                "corners by a number",
                format!("/IFPDFLine << /Corners 5 >> BDC {line}"),
                "/Corners",
            ),
            (
                "a stroke to be converted",
                "/IFPDFLine BMC 1 0 0 RG 10 40 m 86 40 l S EMC ".to_owned(),
                "inks of its own",
            ),
            (
                "all plates",
                format!("/IFPDFLine BMC /C3 cs 1 scn {area} EMC "),
                "inks of its own",
            ),
            (
                "an image mask",
                "/IFPDFLine /Red BDC q 8 0 0 8 10 10 cm BI /W 8 /H 1 /IM true ID A EI Q EMC "
                    .to_owned(),
                "image mask",
            ),
            (
                "a pattern",
                format!("/IFPDFLine /Red BDC /Pattern cs /P0 scn {area} EMC "),
                "pattern",
            ),
        ] {
            let wrong = told(&format!("{}{good}{content}", RULED[0]));
            let wrong = wrong.expect_err(what);
            assert_eq!(wrong.object, 2, "{what}: {wrong:?}");
            assert!(wrong.reason.contains(reason), "{what}: {wrong:?}");
        }

        for (what, content, object, reason) in [
            (
                "a ground to be converted",
                format!("1 0 0 rg 0 0 96 96 re f {good}"),
                0,
                "inks of its own",
            ),
            (
                "a ground stroked too",
                format!("0 0 0 0 k 0 0 96 96 re B {good}"),
                0,
                "stroked",
            ),
            (
                "a ground in a layer",
                format!("/OC /L0 BDC {}EMC {good}", RULED[0]),
                0,
                "in a layer",
            ),
            (
                "a small first fill in no level",
                format!("0 0 0 0 k {area}{good}"),
                0,
                "crop box",
            ),
            (
                "the only level wrong",
                format!("{}/IFPDFLine /None BDC {line}", RULED[0]),
                1,
                "/Properties",
            ),
        ] {
            let wrong = told(&content).expect_err(what);
            assert_eq!(wrong.object, object, "{what}: {wrong:?}");
            assert!(wrong.reason.contains(reason), "{what}: {wrong:?}");
        }

        let none = told(&format!("{area}/Span /Solid BDC {line}")).expect("no level");
        assert!(none.is_none(), "no level at all");
    }

    /// a line 8 wide, 3.4 pixels past the border of a tile that is asked alone, without
    /// a level and in one over an earlier fill. Defects: its body cut at the border, for a raster or
    /// paths read no farther than the thinnest line needs; the fill's color over its outer part.
    #[test]
    fn a_thick_line_over_a_tiles_border() {
        const WIDE: u32 = 300;
        let resources = "/Properties << /D0 << /Color [1 0 0] >> /D1 << /Color [0 0 1] >> >>";
        let tile = |content: &str| {
            let content = format!("0 g 0 0 {WIDE} {SIDE} re f 0 w 1 j 1 J 0 0 1 RG {content}");
            let pdf = crate::dashes::pdf([WIDE as usize, SIDE as usize], resources, &content);
            let region = Region {
                width: crate::TILE_SIDE,
                ..whole()
            };
            drawn_in(pdf, region, LineWeight::new(8)).0
        };
        let line = "259.4 -20 m 259.4 116 l S ";
        let block = [[200.0, -9.0], [290.0, -9.0], [290.0, 99.0], [200.0, 99.0]];
        let block = in_level(0, &(subpath(&block) + "f "));
        let inks = |tile: &Tile, x: u32| -> Vec<(String, u8)> {
            let at = (48 * tile.region.width + x) as usize;
            let plates = tile.plates.iter();
            (plates.map(|plate| (plate.name.clone(), plate.samples[at]))).collect()
        };
        for (what, line, under) in [
            ("no level", line.to_owned(), String::new()),
            ("over a fill", in_level(1, line), block),
        ] {
            // Its inks, of the same line within the tile.
            let color = inks(&tile(&line.replace("259.4", "100.5")), 100);
            let tile = tile(&(under.clone() + &line));
            let shares = &tile.lines.as_ref().expect("a page of lines").share;
            // It stands on the border of pixels nearest to it, 259.
            for x in 250..256 {
                let share = (4.5 - (259.0 - f64::from(x) - 0.5)).clamp(0.0, 1.0);
                let has_line = share > 0.0;
                let share = if under.is_empty() { share } else { 1.0 };
                let found = shares[(48 * tile.region.width + x) as usize];
                assert_eq!(f64::from(found), share * 255.0, "{what} at {x}");
                assert_eq!(inks(&tile, x) == color, has_line, "{what} at {x}");
            }
        }
    }
}
