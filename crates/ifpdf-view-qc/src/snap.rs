//! Where an end of the Tape Measure snaps: the rule on
//! the page's lines as polylines in shown points, its sizes logical pixels at the view's zoom. A
//! point (an end, a corner, a crossing) before the nearest place on a line, both within the tool's
//! reach; a stroke by its middle, and by its sides only where it is over twice the reach wide, told
//! by its width where the caller knows it, else by the lines.
//! No window and no engine: the caller brings the lines and asks the engine for them by
//! [`middle_box`] and [`side_box`].

use std::cell::Cell;
use std::collections::BTreeMap;

use crate::edge::{REACH, SAME, normal};

/// How much farther than the nearest place on a line a point may be and still win: with it an end
/// can follow a line through artwork, where a corner of something else is nearly always near.
pub const LEAD: f64 = 3.0;
/// The least angle between two segments, degrees, for their vertex or their crossing to be a
/// point: over what a curve flattened at [`FINE`] turns a vertex from a radius of 2.7 pixels up,
/// and over what two lines lying on each other have between them.
pub const TURN: f64 = 25.0;
/// The tolerance of the engine's queries and of the curves flattened, logical pixels.
pub const FINE: f64 = 1.0 / 16.0;
/// With more segments than these in reach there are no crossings: the pairs grow by the square.
pub const CROSSED: usize = 512;

/// The most segments of the strokes' middles gone over for the places on their sides, for one spot:
/// each such place is held against all the middles of its object, and for a hatch in one path that
/// grows by the square, which the engine's budget does not count. Past it the sides give no places
/// and the middles stand, as where the query for the sides gives up. One to two milliseconds,
/// and 60 times the most that a place on 210 pages of production files took at 50 and 150 ppi.
pub const SIDES: u64 = 1 << 18;

/// The most between a stroke's side and its middle, degrees, for the two to run along each other:
/// over what the flattening at [`FINE`] parts them by from a radius of 16 pixels up.
const BESIDE: f64 = 5.0;
/// How far past the stage a place may lie, points: the rounding of a line on its edge.
const PAST: f64 = 1e-6;
/// Two directions whose sine is under this are parallel: rounding alone parts them.
const PARALLEL: f64 = 1e-6;

/// Where to look: the free place of the end (shown points), with Shift the angle of the ray it
/// keeps to (degrees counterclockwise from the level, y down), a logical pixel in shown points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub at: [f64; 2],
    pub along: Option<f64>,
    pub pixel: f64,
}

/// What a place is, in the order a place that is several is told by: what one line has of itself
/// before what two lines make.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlaceKind {
    End,
    Corner,
    Crossing,
    Line,
}

/// Where an end snaps, shown points, and what is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: [f64; 2],
    pub kind: PlaceKind,
}

/// What a line is of. `Edge`: a fill's, a text's, an image's, a page box's. The number pairs a
/// stroke's middle with its sides: one for each object, copy of the repeat and shift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    Edge,
    Middle(usize),
    Side(usize),
}

/// A line near the spot, a closed one ending at its first point.
#[derive(Clone, Debug, PartialEq)]
pub struct Near {
    pub points: Vec<[f64; 2]>,
    pub of: Of,
    /// The width of its stroke in shown points, where it is known.
    pub width: Option<f64>,
    /// The area the engine was asked for, `[left, top, right, bottom]` in shown points, moved with
    /// its line: an end on its boundary is the query's cut, no end of the drawing. `None` for a
    /// page box.
    pub asked: Option<[f64; 4]>,
}

/// The box asked round a spot for the lines with the strokes' middles, `[left, top, right,
/// bottom]`: a side in reach is at most `REACH` off, its middle at most `REACH` more.
pub fn middle_box(spot: &Spot) -> [f64; 4] {
    grown(spot, 2.0 * REACH + 1.0)
}

/// The box asked round a spot for the strokes' sides.
pub fn side_box(spot: &Spot) -> [f64; 4] {
    grown(spot, REACH + 1.0)
}

fn grown(spot: &Spot, by: f64) -> [f64; 4] {
    let ([x, y], by) = (spot.at, by * spot.pixel);
    [x - by, y - by, x + by, y + by]
}

/// A segment in reach of the spot: its line and its place in it.
struct Segment {
    a: [f64; 2],
    b: [f64; 2],
    line: usize,
    index: usize,
}

fn less(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn length([x, y]: [f64; 2]) -> f64 {
    x.hypot(y)
}

fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

/// The place on the segment `a`–`b` nearest to `at`.
fn foot(at: [f64; 2], a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    let d = less(b, a);
    let square = dot(d, d);
    if square == 0.0 {
        return a;
    }
    match dot(less(at, a), d) / square {
        t if t <= 0.0 => a,
        t if t >= 1.0 => b,
        t => [a[0] + t * d[0], a[1] + t * d[1]],
    }
}

/// Whether `p` lies on the boundary of `[left, top, right, bottom]`, within `same`.
fn on_boundary([x, y]: [f64; 2], [left, top, right, bottom]: [f64; 4], same: f64) -> bool {
    let held =
        (left - same..=right + same).contains(&x) && (top - same..=bottom + same).contains(&y);
    let side = (x - left).abs().min((x - right).abs());
    let level = (y - top).abs().min((y - bottom).abs());
    held && side.min(level) <= same
}

/// A segment of a stroke's side, for whether a middle runs beside it.
struct Flank {
    from: [f64; 2],
    /// Its direction, of length 1.
    way: [f64; 2],
    /// Where it begins and ends along `way` from `from`; endless where the query cut it.
    span: [f64; 2],
}

impl Flank {
    /// Whether the segment `a`–`b` of a middle runs along the flank within `REACH`: then this is
    /// the side of a stroke at most twice that wide. No side of a wider one has a middle of its
    /// stroke so near beside it, for the stroke would paint over it.
    fn is_beside(&self, a: [f64; 2], b: [f64; 2], pixel: f64) -> bool {
        let d = less(b, a);
        if cross(self.way, d).abs() > BESIDE.to_radians().sin() * length(d) {
            return false;
        }
        let along = |p: [f64; 2]| dot(less(p, self.from), self.way);
        let (from, to) = (along(a), along(b));
        let low = from.min(to).max(self.span[0]);
        let high = from.max(to).min(self.span[1]);
        let off = |at: f64| {
            let share = (at - from) / (to - from);
            let place = [a[0] + share * d[0], a[1] + share * d[1]];
            cross(self.way, less(place, self.from)).abs()
        };
        high - low > FINE * pixel && off(low).min(off(high)) <= REACH * pixel
    }
}

/// The lines about a spot, for the places they give.
struct Lines<'a> {
    lines: &'a [Near],
    /// Each line's points, one lying on the point before it left out.
    points: Vec<Vec<[f64; 2]>>,
    /// The strokes' middles by their number.
    middles: BTreeMap<usize, Vec<usize>>,
    stage: [f64; 4],
    spot: Spot,
    /// What is left of [`SIDES`]; none once more was wanted.
    left: Cell<Option<u64>>,
}

impl Lines<'_> {
    fn reaches(&self, place: [f64; 2]) -> bool {
        length(less(place, self.spot.at)) <= REACH * self.spot.pixel
    }

    fn on_stage(&self, [x, y]: [f64; 2]) -> bool {
        let [left, top, right, bottom] = self.stage;
        (left - PAST..=right + PAST).contains(&x) && (top - PAST..=bottom + PAST).contains(&y)
    }

    /// Whether `place` on `line` counts, at its vertex `at` with `after` 1, on its segment `at`
    /// with 2. On the side of a stroke whose width is known it does where that is over twice
    /// `REACH`; of another it does not
    ///
    /// - within `REACH` of the middle;
    /// - where the stroke is at most twice `REACH` wide: a middle runs that near beside the
    ///   segments that meet there, or beside a neighbor of the one it is on, for the end of a
    ///   stroke has no middle beside it;
    /// - by a corner so sharp that such a stroke's middle could end out of the box asked;
    /// - once [`SIDES`] is spent.
    fn counts(&self, line: usize, at: usize, after: usize, place: [f64; 2]) -> bool {
        let Some((near, points)) = self.lines.get(line).zip(self.points.get(line)) else {
            return true;
        };
        let Of::Side(number) = near.of else {
            return true;
        };
        if let Some(width) = near.width {
            return width > 2.0 * REACH * self.spot.pixel;
        }
        // The line's points from the one before `at`, round a ring.
        let round = points.len().saturating_sub(1);
        let ring = points.len() > 2 && points.first() == points.last();
        let point = |k: usize| {
            let k = if ring && k > round { k - round } else { k };
            points.get(k).copied()
        };
        let before = match at.checked_sub(1) {
            None if ring => point(round - 1),
            None => None,
            Some(k) => point(k),
        };
        let about = [
            before,
            point(at),
            point(at + 1),
            point(at + 2).filter(|_| after > 1),
        ];
        let doubtful = about.windows(3).any(
            |three| matches!(three, &[Some(a), Some(at), Some(b)] if self.is_doubtful(a, at, b)),
        );
        if doubtful {
            return false;
        }
        let same = SAME * self.spot.pixel;
        let is_cut =
            |end: [f64; 2]| (near.asked).is_some_and(|asked| on_boundary(end, asked, same));
        let flank = |two: &[Option<[f64; 2]>]| {
            let &[Some(a), Some(b)] = two else {
                return None;
            };
            let d = less(b, a);
            let long = length(d);
            Some(Flank {
                from: a,
                way: [d[0] / long, d[1] / long],
                span: [
                    if is_cut(a) { f64::NEG_INFINITY } else { 0.0 },
                    if is_cut(b) { f64::INFINITY } else { long },
                ],
            })
        };
        let flanks = [flank(&about[..2]), flank(&about[1..3]), flank(&about[2..])];
        let pixel = self.spot.pixel;
        let middles = self.middles.get(&number).into_iter().flatten();
        let segments = middles
            .filter_map(|middle| self.points.get(*middle))
            .flat_map(|points| points.iter().zip(points.iter().skip(1)));
        for (&a, &b) in segments {
            #[cfg(test)]
            tests::GONE.set(tests::GONE.get() + 1);
            self.left
                .set(self.left.get().and_then(|left| left.checked_sub(1)));
            if self.left.get().is_none()
                || length(less(foot(place, a, b), place)) <= REACH * pixel
                || (flanks.iter().flatten()).any(|flank| flank.is_beside(a, b, pixel))
            {
                return false;
            }
        }
        true
    }

    /// Whether the side's corner at `at` could be of a stroke at most twice `REACH` wide with its
    /// middle out of the box asked: the tip of a sharp corner stands far off it. At twice `REACH`
    /// the middle's corner is `REACH / sin(half the angle)` inward of the tip; in the box, it would
    /// be known.
    fn is_doubtful(&self, before: [f64; 2], at: [f64; 2], next: [f64; 2]) -> bool {
        if !turns(before, at, next) {
            return false;
        }
        let one = |to: [f64; 2]| {
            let d = less(to, at);
            [d[0] / length(d), d[1] / length(d)]
        };
        let (d, e) = (one(before), one(next));
        let (inward, apart) = ([d[0] + e[0], d[1] + e[1]], length(less(d, e)));
        let far = 2.0 * REACH * self.spot.pixel / (apart * length(inward));
        let [x, y] = [at[0] + far * inward[0], at[1] + far * inward[1]];
        let [left, top, right, bottom] = middle_box(&self.spot);
        // The way back on itself has no inside: `far` is no number, or endless.
        !((left - PAST..=right + PAST).contains(&x) && (top - PAST..=bottom + PAST).contains(&y))
    }

    /// The segments in reach.
    fn segments(&self) -> Vec<Segment> {
        let mut out = Vec::new();
        for (line, points) in self.points.iter().enumerate() {
            for (index, (&a, &b)) in points.iter().zip(points.iter().skip(1)).enumerate() {
                if self.reaches(foot(self.spot.at, a, b)) {
                    out.push(Segment { a, b, line, index });
                }
            }
        }
        out
    }

    /// The ends of the open lines and the vertices where a line turns by `TURN` or more, in reach.
    fn ends_and_corners(&self, out: &mut Vec<Place>) {
        let same = SAME * self.spot.pixel;
        for (line, (points, near)) in self.points.iter().zip(self.lines).enumerate() {
            let mut put = |kind: PlaceKind, at: usize, place: [f64; 2]| {
                if self.reaches(place) && self.counts(line, at, 1, place) {
                    out.push(Place { at: place, kind });
                }
            };
            let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
                continue;
            };
            let ring = points.len() > 2 && first == last;
            if ring {
                if let (Some(&next), Some(&before)) = (points.get(1), points.iter().rev().nth(1))
                    && turns(before, first, next)
                {
                    put(PlaceKind::Corner, 0, first);
                }
            } else {
                for (at, end) in [(0, first), (points.len() - 1, last)] {
                    let cut = near
                        .asked
                        .is_some_and(|asked| on_boundary(end, asked, same));
                    if !cut {
                        put(PlaceKind::End, at, end);
                    }
                }
            }
            for (index, three) in points.windows(3).enumerate() {
                if let &[before, at, next] = three
                    && turns(before, at, next)
                {
                    put(PlaceKind::Corner, index + 1, at);
                }
            }
        }
    }

    /// The crossings in reach of the `segments`, at `TURN` or more between them, but of a line's
    /// neighbors; none of more than [`CROSSED`].
    fn crossings(&self, segments: &[Segment], out: &mut Vec<Place>) {
        if segments.len() > CROSSED {
            return;
        }
        let least = TURN.to_radians().sin();
        for (k, one) in segments.iter().enumerate() {
            for two in segments.iter().skip(k + 1) {
                if one.line == two.line && self.neighbors(one, two) {
                    continue;
                }
                let (d, e) = (less(one.b, one.a), less(two.b, two.a));
                let over = cross(d, e);
                if over.abs() < least * length(d) * length(e) {
                    continue;
                }
                let way = less(two.a, one.a);
                let (t, u) = (cross(way, e) / over, cross(way, d) / over);
                let within = -1e-9..=1.0 + 1e-9;
                if !within.contains(&t) || !within.contains(&u) {
                    continue;
                }
                let place = [one.a[0] + t * d[0], one.a[1] + t * d[1]];
                if self.reaches(place)
                    && self.counts(one.line, one.index, 2, place)
                    && self.counts(two.line, two.index, 2, place)
                {
                    let kind = PlaceKind::Crossing;
                    out.push(Place { at: place, kind });
                }
            }
        }
    }

    /// Whether two segments of one line meet at a vertex of it, a ring's first point too.
    fn neighbors(&self, one: &Segment, two: &Segment) -> bool {
        let Some(points) = self.points.get(one.line) else {
            return false;
        };
        let apart = one.index.abs_diff(two.index);
        let ring = points.len() > 2 && points.first() == points.last();
        apart == 1 || (ring && apart + 2 == points.len())
    }

    /// The nearest of `places` in reach and on the stage, with its distance; at equal distances
    /// the lesser x, then the lesser y.
    fn nearest(&self, places: impl IntoIterator<Item = [f64; 2]>) -> Option<(f64, [f64; 2])> {
        let off = |place: [f64; 2]| length(less(place, self.spot.at));
        (places.into_iter())
            .filter(|place| self.reaches(*place) && self.on_stage(*place))
            .map(|place| (off(place), place))
            .min_by(|(a, p), (b, q)| {
                (a.total_cmp(b))
                    .then(p[0].total_cmp(&q[0]))
                    .then(p[1].total_cmp(&q[1]))
            })
    }
}

/// Whether the way through `before`, `at` and `next` turns by `TURN` or more at `at`.
fn turns(before: [f64; 2], at: [f64; 2], next: [f64; 2]) -> bool {
    let (d, e) = (less(at, before), less(next, at));
    cross(d, e).atan2(dot(d, e)).abs() >= TURN.to_radians()
}

/// Where the end at `spot` snaps, shown points; `None` where nothing is near. `stage` is the
/// window's in the space of the spot and the lines (`View::stage`): nothing past it counts.
///
/// Free, the nearest point within `REACH` where it is at most `LEAD` farther than the nearest place
/// on a line, else that place. Along a ray, the nearest within `REACH` of the places where the ray
/// crosses a line and of the feet on it of the points within `SAME` of it.
///
/// Its kind is that of the points within `SAME` of it, along a ray by the feet of those that count
/// there: rounding decides which of a corner and a crossing on one place is the nearer.
pub fn snapped(lines: &[Near], spot: &Spot, stage: [f64; 4]) -> Option<Place> {
    placed(lines, spot, stage).unwrap_or_else(|| {
        let lines: Vec<Near> = (lines.iter())
            .filter(|line| !matches!(line.of, Of::Side(_)))
            .cloned()
            .collect();
        placed(&lines, spot, stage).flatten()
    })
}

/// [`snapped`] by all the `lines`; `None` where their sides ask for more work than [`SIDES`].
fn placed(lines: &[Near], spot: &Spot, stage: [f64; 4]) -> Option<Option<Place>> {
    let mut middles: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (index, line) in lines.iter().enumerate() {
        if let Of::Middle(number) = line.of {
            middles.entry(number).or_default().push(index);
        }
    }
    let points = lines.iter().map(|line| {
        let mut points = line.points.clone();
        points.dedup();
        points
    });
    let near = Lines {
        lines,
        points: points.collect(),
        middles,
        stage,
        spot: *spot,
        left: Cell::new(Some(SIDES)),
    };
    let segments = near.segments();
    let mut found = Vec::new();
    near.ends_and_corners(&mut found);
    near.crossings(&segments, &mut found);
    let pixel = spot.pixel;
    let told = |points: &[Place], at: [f64; 2]| {
        let same = |point: &&Place| length(less(point.at, at)) <= SAME * pixel;
        let kinds = points.iter().filter(same).map(|point| point.kind);
        let kind = kinds.min().unwrap_or(PlaceKind::Line);
        Place { at, kind }
    };
    let Some(angle) = spot.along else {
        let on = (segments.iter())
            .map(|segment| (segment, foot(spot.at, segment.a, segment.b)))
            .filter(|(on, place)| near.counts(on.line, on.index, 2, *place))
            .map(|(_, place)| place);
        let line = near.nearest(on);
        let point = near.nearest(found.iter().map(|point| point.at));
        let place = match (point, line) {
            (Some((far, point)), Some((close, _))) if far <= close + LEAD * pixel => Some(point),
            (Some((_, point)), None) => Some(point),
            (_, line) => line.map(|(_, place)| place),
        };
        return near.left.get().map(|_| place.map(|at| told(&found, at)));
    };
    // Off the ray and along it, from the spot.
    let [nx, ny] = normal(angle);
    let way = [ny, -nx];
    let off = |place: [f64; 2]| dot(less(place, spot.at), [nx, ny]);
    let on_ray = |t: f64| [spot.at[0] + t * way[0], spot.at[1] + t * way[1]];
    let along = |place: [f64; 2]| dot(less(place, spot.at), way);
    let feet: Vec<Place> = (found.iter())
        .filter(|point| off(point.at).abs() <= SAME * pixel)
        .map(|point| Place {
            at: on_ray(along(point.at)),
            kind: point.kind,
        })
        .collect();
    let mut places: Vec<[f64; 2]> = feet.iter().map(|foot| foot.at).collect();
    for segment in &segments {
        let (a, b) = (off(segment.a), off(segment.b));
        if (a - b).abs() <= PARALLEL * length(less(segment.b, segment.a)) || a * b > 0.0 {
            continue;
        }
        let share = a / (a - b);
        let (from, to) = (along(segment.a), along(segment.b));
        let place = on_ray(from + share * (to - from));
        if near.counts(segment.line, segment.index, 2, place) {
            places.push(place);
        }
    }
    let place = near.nearest(places).map(|(_, place)| place);
    near.left.get().map(|_| place.map(|at| told(&feet, at)))
}


#[cfg(test)]
mod tests {
    use super::*;

    const STAGE: [f64; 4] = [-100.0, -100.0, 100.0, 100.0];

    std::thread_local! {
        /// The segments of middles gone over for places on sides.
        pub(super) static GONE: Cell<u64> = const { Cell::new(0) };
    }

    fn line(points: &[[f64; 2]]) -> Near {
        of(Of::Edge, points)
    }

    fn of(of: Of, points: &[[f64; 2]]) -> Near {
        Near {
            points: points.to_vec(),
            of,
            width: None,
            asked: Some([-13.0, -13.0, 13.0, 13.0]),
        }
    }

    /// The place from (0, 0), a pixel of 1.
    fn free(lines: &[Near]) -> Option<[f64; 2]> {
        ray(lines, None)
    }

    fn ray(lines: &[Near], along: Option<f64>) -> Option<[f64; 2]> {
        let spot = Spot {
            at: [0.0, 0.0],
            along,
            pixel: 1.0,
        };
        snapped(lines, &spot, STAGE).map(|place| place.at)
    }

    #[track_caller]
    fn near(found: Option<[f64; 2]>, meant: [f64; 2]) {
        let found = found.expect("caught");
        assert!(length(less(found, meant)) < 1e-9, "{found:?} for {meant:?}");
    }

    /// A point 5 off wins over a line 3 off, not over one 1 off.
    #[test]
    fn a_point_leads_a_line() {
        let end = line(&[[5.0, 0.0], [13.0, 0.0]]);
        let corner = line(&[[5.0, 13.0], [5.0, 0.0], [13.0, 0.0]]);
        let across = [
            line(&[[-1.0, -6.0], [11.0, 6.0]]),
            line(&[[-1.0, 6.0], [11.0, -6.0]]),
        ];
        let ring = line(&[
            [5.0, 0.0],
            [13.0, 0.0],
            [13.0, 13.0],
            [5.0, 13.0],
            [5.0, 0.0],
        ]);
        for thing in [&[end][..], &[corner][..], &[ring][..], &across[..]] {
            for (off, wins) in [(3.0, true), (1.0, false)] {
                let mut lines = thing.to_vec();
                lines.push(line(&[[-off, -13.0], [-off, 13.0]]));
                let meant = if wins { [5.0, 0.0] } else { [-off, 0.0] };
                near(free(&lines), meant);
            }
        }
        // Past the reach nothing, on a line at the reach that line.
        assert_eq!(free(&[line(&[[-13.0, 6.1], [13.0, 6.1]])]), None);
        near(free(&[line(&[[-13.0, 6.0], [13.0, 6.0]])]), [0.0, 6.0]);
    }



    #[test]
    fn what_a_place_is() {
        use PlaceKind::{Corner, Crossing, End, Line};
        let level = |y: f64, to: f64| line(&[[-13.0, y], [to, y]]);
        let upright = |x: f64| line(&[[x, -13.0], [x, 13.0]]);
        let cornered = |x: f64, y: f64| line(&[[x, 13.0], [x, y], [13.0, y]]);
        let ring = |[x0, y0]: [f64; 2], [x1, y1]: [f64; 2]| {
            line(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]])
        };
        type Case = (&'static str, Vec<Near>, Option<f64>, [f64; 2], PlaceKind);
        let cases: [Case; 8] = [
            ("an end", vec![level(2.0, 3.0)], None, [3.0, 2.0], End),
            (
                "a corner",
                vec![cornered(3.0, 2.0)],
                None,
                [3.0, 2.0],
                Corner,
            ),
            (
                "a crossing",
                vec![level(2.0, 13.0), upright(3.0)],
                None,
                [3.0, 2.0],
                Crossing,
            ),
            ("a line", vec![level(2.0, 13.0)], None, [0.0, 2.0], Line),
            // The crossing is the nearer, and it is an end that meets a line.
            (
                "an end just past the line it meets",
                vec![level(2.0, 3.3), upright(3.0)],
                None,
                [3.0, 2.0],
                End,
            ),
            // Their sides cross there too.
            (
                "a corner of two rings",
                vec![
                    ring([3.0, 3.0], [13.0, 13.0]),
                    ring([3.0, 3.0], [-9.0, -9.0]),
                ],
                None,
                [3.0, 3.0],
                Corner,
            ),
            (
                "a corner beside the ray",
                vec![cornered(4.0, 0.4)],
                Some(0.0),
                [4.0, 0.0],
                Corner,
            ),
            // Its end 3 off the ray has its foot on the very place.
            (
                "a line across the ray",
                vec![line(&[[2.0, -3.0], [2.0, 13.0]])],
                Some(0.0),
                [2.0, 0.0],
                Line,
            ),
        ];
        for (what, lines, along, meant, kind) in cases {
            let spot = Spot {
                at: [0.0, 0.0],
                along,
                pixel: 1.0,
            };
            let place = snapped(&lines, &spot, STAGE).expect(what);
            near(Some(place.at), meant);
            assert_eq!(place.kind, kind, "{what}");
        }
    }

    /// What is no point: a slight turn, a flattened curve once and twice over itself, a cut of the
    /// query. The line under them stays.
    #[test]
    fn what_is_no_point() {
        // A turn of 20° at (1, 2), 1 beside the foot.
        let slight = 20f64.to_radians().tan() * 12.0;
        let turn = line(&[[-13.0, 2.0], [1.0, 2.0], [13.0, 2.0 + slight]]);
        near(free(&[turn]), [0.0, 2.0]);
        // A ring of radius 10 flattened at FINE, its top 2 below, a vertex half a chord beside:
        // its first point there too, and drawn twice.
        let step = 2.0 * (1.0 - FINE / 10.0).acos();
        let count = (std::f64::consts::TAU / step).ceil() as usize;
        let step = std::f64::consts::TAU / count as f64;
        let at = |k: f64| {
            let turn = (k + 0.5) * step;
            [10.0 * turn.sin(), 12.0 - 10.0 * turn.cos()]
        };
        let mut ring: Vec<[f64; 2]> = (0..count).map(|k| at(k as f64)).collect();
        ring.push(at(0.0));
        let mut half: Vec<[f64; 2]> = (0..count).map(|k| at(k as f64 + 0.5)).collect();
        half.push(at(0.5));
        let chord = 12.0 - 10.0 * (step / 2.0).cos();
        near(free(&[line(&ring)]), [0.0, chord]);
        near(free(&[line(&ring), line(&ring)]), [0.0, chord]);
        // Flattened once more with its vertices elsewhere: the chords cross at slight angles.
        let both = free(&[line(&ring), line(&half)]).expect("caught");
        assert!(
            (both[1] - 2.0).abs() < 1e-9 && both[0].abs() < 1e-9,
            "{both:?}"
        );
        // An end on the boundary asked, 3 to the right; the same end of a line not cut there.
        let mut cut = line(&[[3.0, 2.0], [-13.0, 2.0]]);
        cut.asked = Some([-13.0, -13.0, 3.0, 13.0]);
        near(free(&[cut.clone()]), [0.0, 2.0]);
        cut.asked = Some([-13.0, -13.0, 13.0, 13.0]);
        near(free(&[cut]), [3.0, 2.0]);
    }

    /// (A): a side 0.5 from its middle never counts, one 8 from it does, with its corner.
    #[test]
    fn a_stroke_by_its_middle() {
        let middle = |y: f64| of(Of::Middle(3), &[[-13.0, y], [13.0, y]]);
        let sides = |y: f64, wide: f64| {
            let (top, bottom) = (y - wide, y + wide);
            let ring = [
                [-9.0, top],
                [1.0, top],
                [1.0, bottom],
                [-9.0, bottom],
                [-9.0, top],
            ];
            of(Of::Side(3), &ring)
        };
        near(free(&[middle(4.0), sides(4.0, 0.5)]), [0.0, 4.0]);
        near(free(&[middle(-4.0), sides(-4.0, 0.5)]), [0.0, -4.0]);
        // Its middle out of reach, 6.4 off, the side in it at 5.9: still nothing.
        assert_eq!(free(&[middle(6.4), sides(6.4, 0.5)]), None);
        near(free(&[middle(10.0), sides(10.0, 8.0)]), [1.0, 2.0]);
        // Along the side past the corner's lead: the side; of another stroke's middle too.
        let side = of(Of::Side(3), &[[-13.0, 2.0], [13.0, 2.0]]);
        near(free(&[middle(10.0), side.clone()]), [0.0, 2.0]);
        let other = of(Of::Middle(4), &[[-13.0, 6.5], [13.0, 6.5]]);
        near(free(&[middle(10.0), other, side]), [0.0, 2.0]);
        // A crossing on a dropped side goes with it.
        let upright = line(&[[3.0, -13.0], [3.0, 13.0]]);
        let side = of(Of::Side(3), &[[-13.0, 3.5], [13.0, 3.5]]);
        near(free(&[middle(4.0), side, upright]), [3.0, 4.0]);
        // The outer tip of a mitered corner a pixel off, the stroke going away from it, and the
        // corner of a projecting end: farther from the middle than half the width.
        for turned in [0.0, 30.0, 45.0] {
            for (angle, wide, caught) in [
                (90.0, 10.0, false),
                (90.0, 14.0, true),
                (30.0, 4.0, false),
                // Its middle out of the box asked.
                (30.0, 8.0, false),
            ] {
                let what = format!("{angle}, {wide} wide, turned {turned}");
                let (tip, lines) = corner(angle, wide, turned);
                assert_eq!(free(&lines), caught.then_some(tip), "{what}");
                if angle == 90.0 {
                    let mut end = lines;
                    end[0].points.pop();
                    assert_eq!(free(&end), caught.then_some(tip), "the end, {what}");
                }
            }
        }
        // with the width known the tip of a sharp corner of a
        // wide stroke counts, and no place on the side of a thin one, behind its tip: 7.5 under the
        // spot, the leg beside it going up at 45°, the middle's corner out of the box asked.
        let known = |mut lines: Vec<Near>, width: f64| {
            lines.iter_mut().for_each(|line| line.width = Some(width));
            lines
        };
        let (tip, wide) = corner(30.0, 20.0, 0.0);
        assert_eq!(free(&wide), None, "the tip, the width not known");
        near(free(&known(wide, 20.0)), tip);
        let mut spike = [
            of(Of::Side(3), &[[0.5, -7.0], [7.0, -0.5]]),
            of(Of::Side(3), &[[1.866, -7.0], [7.0, -5.624]]),
        ];
        spike
            .iter_mut()
            .for_each(|line| line.asked = Some([-7.0, -7.0, 7.0, 7.0]));
        near(free(&spike), [3.75, -3.75]);
        assert_eq!(free(&known(spike.to_vec(), 8.0)), None, "behind the tip");
        // A frame of four strokes 16 wide, each to the corner of their middles: the end of the one
        // stands on the line of the other's middle, and the side catches.
        let level = of(Of::Middle(3), &[[-13.0, 10.0], [4.0, 10.0]]);
        let upright = of(Of::Middle(3), &[[4.0, 10.0], [4.0, 13.0]]);
        let side = of(
            Of::Side(3),
            &[[-13.0, 2.0], [4.0, 2.0], [4.0, 10.0], [12.0, 10.0]],
        );
        near(free(&[level, upright, side]), [4.0, 2.0]);
    }

    /// The tip of a stroke's corner of `angle` degrees, a pixel from the spot, and its lines as the
    /// engine cuts them: the middle, from its corner, and the outer side.
    fn corner(angle: f64, wide: f64, turned: f64) -> ([f64; 2], Vec<Near>) {
        let half = (angle / 2.0).to_radians();
        let way = |by: f64| {
            let turn = turned.to_radians() + by;
            [turn.cos(), turn.sin()]
        };
        let (inward, legs) = (way(0.0), [way(-half), way(half)]);
        let from = |far: f64| [far * inward[0], far * inward[1]];
        let cut = |[x, y]: [f64; 2], [dx, dy]: [f64; 2], by: f64| {
            let to = |p: f64, d: f64| {
                if d == 0.0 {
                    f64::MAX
                } else {
                    (by - p * d.signum()) / d.abs()
                }
            };
            let far = to(x, dx).min(to(y, dy));
            [x + far * dx, y + far * dy]
        };
        let line = |of: Of, at: [f64; 2], by: f64| Near {
            points: vec![cut(at, legs[0], by), at, cut(at, legs[1], by)],
            of,
            width: None,
            asked: Some([-by, -by, by, by]),
        };
        let (tip, middle) = (from(1.0), from(1.0 + wide / 2.0 / half.sin()));
        let mut lines = Vec::new();
        if middle.iter().all(|p| p.abs() < 13.0) {
            lines.push(line(Of::Middle(3), middle, 13.0));
        }
        lines.push(line(Of::Side(3), tip, 7.0));
        (tip, lines)
    }

    /// A hatch in one path, its lines wide, each of its sides held against the middle of each: over
    /// `SIDES` the sides give no place, free and along a ray, the middles stand, and the rest is not
    /// gone over.
    #[test]
    fn a_hatch_past_the_work_is_by_its_middles() {
        let hatch = |count: u64| {
            let mut lines = vec![line(&[[-13.0, -5.0], [13.0, -5.0]])];
            for k in 0..count {
                let y = 2.0 + 3.0 * k as f64 / count as f64;
                lines.push(of(Of::Side(3), &[[-13.0, y], [13.0, y]]));
                lines.push(of(Of::Middle(3), &[[-13.0, y + 10.0], [13.0, y + 10.0]]));
            }
            lines
        };
        let most = SIDES.isqrt();
        for along in [None, Some(90.0)] {
            near(ray(&hatch(most), along), [0.0, 2.0]);
            GONE.set(0);
            near(ray(&hatch(2 * most), along), [0.0, -5.0]);
            // One more for each place asked, one on each side.
            assert!(GONE.get() <= SIDES + 2 * most, "{} gone over", GONE.get());
        }
    }

    /// With Shift: where the ray crosses a line, the foot of a point beside it, nothing on a line
    /// along it.
    #[test]
    fn on_the_ray() {
        let slanted = line(&[[2.0, -13.0], [5.0, 13.0]]);
        near(ray(std::slice::from_ref(&slanted), Some(0.0)), [3.5, 0.0]);
        let upright = line(&[[-13.0, -2.0], [13.0, -2.0]]);
        near(ray(&[upright], Some(45.0)), [2.0, -2.0]);
        let r = std::f64::consts::FRAC_1_SQRT_2;
        // An end 4 along the ray and `off` beside it, the line going away from the ray.
        let beside = |[x, y]: [f64; 2], off: f64| {
            let across = [-y, x];
            let at = |by: f64| [4.0 * x + by * across[0], 4.0 * y + by * across[1]];
            line(&[at(off), at(off + 9.0)])
        };
        for (angle, way) in [(0.0, [1.0, 0.0]), (45.0, [r, -r])] {
            near(
                ray(&[beside(way, 0.4)], Some(angle)),
                [4.0 * way[0], 4.0 * way[1]],
            );
            assert_eq!(ray(&[beside(way, 0.6)], Some(angle)), None, "{angle}");
        }
        // A line along the ray, by rounding across it, gives no place.
        let along = line(&[[-13.0, -1e-13], [13.0, 1e-13]]);
        assert_eq!(ray(&[along], Some(0.0)), None);
    }

    /// Nothing past the stage's edge; a place on it by rounding stays.
    #[test]
    fn on_the_stage() {
        let spot = Spot {
            at: [0.0, 0.0],
            along: None,
            pixel: 1.0,
        };
        let corner = [line(&[[2.0, 13.0], [2.0, 3.0], [13.0, 3.0]])];
        let to = |right: f64| {
            let place = snapped(&corner, &spot, [-100.0, -100.0, right, 100.0]);
            place.map(|place| place.at)
        };
        near(to(2.0 - 1e-7), [2.0, 3.0]);
        assert_eq!(to(1.9), None);
    }

    /// Over `CROSSED` segments in reach no crossing is sought, and the ends stand.
    #[test]
    fn many_segments() {
        // Two lines crossing at (3, 0) and a comb of level strokes over (0, 5), as many as asked.
        let lines = |count: usize| {
            let mut lines = vec![
                line(&[[-3.0, -6.0], [9.0, 6.0]]),
                line(&[[-3.0, 6.0], [9.0, -6.0]]),
            ];
            lines.extend((2..count).map(|_| line(&[[-13.0, 5.0], [13.0, 5.0]])));
            lines
        };
        near(free(&lines(CROSSED)), [3.0, 0.0]);
        let on = free(&lines(CROSSED + 1)).expect("a line");
        assert!(
            (on[0] - 1.5).abs() < 1e-9 && (on[1].abs() - 1.5).abs() < 1e-9,
            "{on:?}"
        );
        let mut ended = lines(CROSSED);
        ended.push(line(&[[-2.5, 0.0], [-13.0, 0.0]]));
        near(free(&ended), [-2.5, 0.0]);
    }
}
