//! The places of a picture's callouts: a badge stands beside its
//! target, where it hides least, with a line to it. A badge keeps its size on the screen while the
//! picture shrinks to the Help window's column, so the places are computed for the shrink the
//! picture is shown at: by the Help window at each, by the export at full size. No widget here;
//! [`crate::help_window::Badge`] draws.
//!
//! Lengths are the picture's logical pixels; one that is constant on the screen is divided by `k`,
//! the shrink.

use ifpdf_view_help::Side;
use masonry::kurbo::{Point, Rect, Vec2};

use crate::help_window::Badge;

/// What a callout of a drawn picture points at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// Its left, top, right and bottom in the picture's pixels; a point has no size.
    pub rect: [f64; 4],
    /// The side its badge stands on; none: the program's choice.
    pub side: Option<Side>,
}

impl Target {
    /// Its rectangle in the logical pixels of a picture drawn at `scale`, and its side.
    pub(crate) fn at(&self, scale: f64) -> (Rect, Option<Side>) {
        let [x0, y0, x1, y1] = self.rect.map(|edge| edge / scale);
        (Rect::new(x0, y0, x1, y1), self.side)
    }
}

/// Where a callout's badge stands, and the end of its line inside the target; the two are one
/// where the badge stands over the target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub center: Point,
    pub end: Point,
}

/// The gaps between a badge and its target, as shown, in the order they are tried.
const GAPS: [f64; 5] = [8.0, 14.0, 20.0, 28.0, 36.0];
/// The most between two candidates of a side, as shown.
const STEP: f64 = 8.0;
/// How far inside its target a line ends, as shown.
const INSIDE: f64 = 3.0;
/// The least between a badge and another badge or its line, as shown.
const APART: f64 = 2.0;
/// The side of a cell of [`Detail`].
const CELL: f64 = 4.0;
/// The difference of two neighboring pixels, summed over R, G and B, that is a detail.
const EDGE: u32 = 60;
/// What a detail under the badge, one under the line, a pixel of the line and a pixel to the
/// target's center cost, as shown.
const COST: [f64; 4] = [1.0, 1.0, 1.2, 0.02];

/// The shrink the places are computed for: `shrink` rounded down to a tenth. A badge only gets
/// smaller against the picture as it grows, so a place holds for its whole tenth.
pub(crate) fn tenth(shrink: f64) -> f64 {
    ((shrink + 1e-6) * 10.0).floor().clamp(1.0, 10.0) / 10.0
}

/// How much there is to hide in each cell of 4 × 4 logical pixels of a picture.
#[derive(Debug, PartialEq)]
pub(crate) struct Detail {
    width: f64,
    height: f64,
    columns: usize,
    cells: Vec<u8>,
}

impl Detail {
    /// Of the RGBA rows of `width` pixels of a picture drawn at `scale`.
    pub(crate) fn new(rgba: &[u8], width: u32, height: u32, scale: f64) -> Detail {
        let logical = |pixels: u32| (f64::from(pixels) / scale).round() as usize;
        let (across, down) = (logical(width), logical(height));
        let (pixels, _) = rgba.as_chunks::<4>();
        // Each logical pixel once, at its center: the same map at any scale.
        let at = |logical: usize, most: u32| {
            (((logical as f64 + 0.5) * scale) as usize).min((most as usize).saturating_sub(1))
        };
        let row = |y: usize| -> Vec<[u8; 4]> {
            let start = at(y, height) * width as usize;
            (0..across)
                .map(|x| {
                    pixels
                        .get(start + at(x, width))
                        .copied()
                        .unwrap_or_default()
                })
                .collect()
        };
        let differ = |a: &[u8; 4], b: &[u8; 4]| {
            let sum = |(a, b): (&u8, &u8)| u32::from(a.abs_diff(*b));
            a.iter().zip(b).take(3).map(sum).sum::<u32>() > EDGE
        };
        let cell = CELL as usize;
        let columns = across.div_ceil(cell);
        let mut cells = vec![0_u8; columns * down.div_ceil(cell)];
        let mut this = row(0);
        for y in 0..down {
            let below = (y + 1 < down).then(|| row(y + 1));
            for (x, pixel) in this.iter().enumerate() {
                let right = this.get(x + 1).is_some_and(|right| differ(pixel, right));
                let lower = || (below.as_ref()?.get(x)).map(|lower| differ(pixel, lower));
                if (right || lower().unwrap_or(false))
                    && let Some(count) = cells.get_mut(y / cell * columns + x / cell)
                {
                    *count += 1;
                }
            }
            this = below.unwrap_or_default();
        }
        Detail {
            width: across as f64,
            height: down as f64,
            columns,
            cells,
        }
    }

    /// The count of the cell in `column` and `row`.
    fn cell(&self, column: usize, row: usize) -> f64 {
        let count = (column < self.columns).then(|| self.cells.get(row * self.columns + column));
        count.flatten().map_or(0.0, |count| f64::from(*count))
    }

    /// The sum over the cells whose centers lie within `radius` of `center`.
    fn within(&self, center: Point, radius: f64) -> f64 {
        // The first and the last cell whose center lies between `from` and `to`.
        let span = |from: f64, to: f64| {
            let first = (from / CELL - 0.5).ceil().max(0.0) as usize;
            let last = (to / CELL - 0.5).floor();
            first..(if last < 0.0 { 0 } else { last as usize + 1 })
        };
        let mut sum = 0.0;
        for row in span(center.y - radius, center.y + radius) {
            let up = (row as f64 + 0.5) * CELL - center.y;
            let half = (radius * radius - up * up).max(0.0).sqrt();
            for column in span(center.x - half, center.x + half).take_while(|c| *c < self.columns) {
                sum += self.cell(column, row);
            }
        }
        sum
    }

    /// The sum over the cells under the line of a badge of the radius `reach`, from its rim to its
    /// end, at steps of a cell's side; those inside `target` left out.
    fn under(&self, place: Place, reach: f64, target: Rect) -> f64 {
        let along = place.end - place.center;
        let length = along.hypot();
        let mut sum = 0.0;
        let mut from = reach;
        while from <= length {
            let at = place.center + along * (from / length);
            if !holds(target, at) && at.x >= 0.0 && at.y >= 0.0 {
                sum += self.cell((at.x / CELL) as usize, (at.y / CELL) as usize);
            }
            from += CELL;
        }
        sum
    }
}

/// Whether `rect` holds `at`, its edges included.
fn holds(rect: Rect, at: Point) -> bool {
    (rect.x0..=rect.x1).contains(&at.x) && (rect.y0..=rect.y1).contains(&at.y)
}

/// The point of `rect` nearest to `at`.
fn nearest(rect: Rect, at: Point) -> Point {
    Point::new(at.x.clamp(rect.x0, rect.x1), at.y.clamp(rect.y0, rect.y1))
}

/// How far `at` is from the line of `place`.
fn off_line(place: Place, at: Point) -> f64 {
    let along: Vec2 = place.end - place.center;
    let share = (at - place.center).dot(along) / along.hypot2().max(f64::MIN_POSITIVE);
    at.distance(place.center + along * share.clamp(0.0, 1.0))
}

/// Whether `at` lies on `side` of `target`.
fn on_side(side: Side, target: Rect, at: Point) -> bool {
    match side {
        Side::Above => at.y < target.y0,
        Side::Below => at.y > target.y1,
        Side::Left => at.x < target.x0,
        Side::Right => at.x > target.x1,
    }
}

/// The candidates of `target`, `out` from it: its top and its bottom from the left, its left and
/// its right from the top.
fn candidates(target: Rect, out: f64, step: f64) -> impl Iterator<Item = Point> {
    let around = target.inflate(out, out);
    let steps = move |length: f64| ((length / step).ceil() as usize).max(2);
    let (across, down) = (steps(around.width()), steps(around.height()));
    let part = |n: usize, of: usize| n as f64 / of as f64;
    let row = move |y: f64| {
        (0..=across).map(move |n| Point::new(around.x0 + around.width() * part(n, across), y))
    };
    // The corners stand in the rows.
    let column = move |x: f64| {
        (1..down).map(move |n| Point::new(x, around.y0 + around.height() * part(n, down)))
    };
    (row(around.y0).chain(row(around.y1)))
        .chain(column(around.x0))
        .chain(column(around.x1))
}

/// The callouts of a picture at one shrink.
struct Placing<'a> {
    detail: &'a Detail,
    targets: &'a [(Rect, Option<Side>)],
    k: f64,
}

impl Placing<'_> {
    /// The place of the callout `index` on `side` beside the ones `placed`, or none is left.
    fn place(&self, index: usize, side: Option<Side>, placed: &[Place]) -> Option<Place> {
        let (target, _) = *self.targets.get(index)?;
        let k = self.k;
        let reach = Badge::REACH / k;
        let picture = Rect::new(0.0, 0.0, self.detail.width, self.detail.height);
        let room = picture.inset(-reach);
        let inside = |length: f64| (INSIDE / k).min(length / 2.0);
        let ends = target.inset((-inside(target.width()), -inside(target.height())));
        let [badge, line, long, far] = COST;
        let mut best: Option<(f64, Place)> = None;
        for gap in GAPS {
            for center in candidates(target, reach + gap / k, STEP / k) {
                let place = Place {
                    center,
                    end: nearest(ends, center),
                };
                let length = center.distance(place.end);
                let way = center.distance(target.center());
                let mut cost = long * k * (length - reach) + far * k * way;
                // What is hidden only adds to it.
                if best.is_some_and(|(least, _)| cost >= least) {
                    continue;
                }
                let dropped = !holds(room, center)
                    || side.is_some_and(|side| !on_side(side, target, center))
                    || placed.iter().any(|other| {
                        center.distance(other.center) < 2.0 * reach + APART / k
                            || off_line(place, other.center) < reach + APART / k
                            || off_line(*other, center) < reach + APART / k
                    })
                    || self.targets.iter().enumerate().any(|(n, (other, _))| {
                        n != index && center.distance(nearest(*other, center)) < reach
                    });
                if dropped {
                    continue;
                }
                cost += badge * k * k * self.detail.within(center, reach + 1.0 / k);
                cost += line * k * self.detail.under(place, reach, target);
                if best.is_none_or(|(least, _)| cost < least) {
                    best = Some((cost, place));
                }
            }
        }
        best.map(|(_, place)| place)
    }
}

/// The places of the callouts of `targets`, in the picture's logical pixels, for a picture shown
/// at `shrink`; else the index of the first that has none on the side its scene names.
pub(crate) fn places(
    detail: &Detail,
    targets: &[(Rect, Option<Side>)],
    shrink: f64,
) -> Result<Vec<Place>, usize> {
    placed(detail, targets, shrink, |_| None)
}

/// [`places`] for a reader, who never loses a number: a callout with no place on its side takes
/// any other, else its badge stands over the target.
pub(crate) fn places_always(
    detail: &Detail,
    targets: &[(Rect, Option<Side>)],
    shrink: f64,
) -> Vec<Place> {
    let over = |target: Rect| {
        let center = target.center();
        Some(Place {
            center,
            end: center,
        })
    };
    placed(detail, targets, shrink, over).unwrap_or_default()
}

/// The places in the callouts' order; `over`: the last resort of one with none, before which it
/// is tried without its side.
fn placed(
    detail: &Detail,
    targets: &[(Rect, Option<Side>)],
    shrink: f64,
    over: impl Fn(Rect) -> Option<Place>,
) -> Result<Vec<Place>, usize> {
    let placing = Placing {
        detail,
        targets,
        k: tenth(shrink),
    };
    let mut placed = Vec::new();
    for (index, (target, side)) in targets.iter().enumerate() {
        let place = placing.place(index, *side, &placed).or_else(|| {
            let last = over(*target)?;
            Some((placing.place(index, None, &placed)).unwrap_or(last))
        });
        placed.push(place.ok_or(index)?);
    }
    Ok(placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: u8 = 0xff;
    const BLACK: u8 = 0;

    /// A gray picture's detail, each pixel by `tone`.
    fn drawn(width: u32, height: u32, tone: impl Fn(u32, u32) -> u8) -> Detail {
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let tone = tone(x, y);
                rgba.extend_from_slice(&[tone, tone, tone, 0xff]);
            }
        }
        Detail::new(&rgba, width, height, 1.0)
    }

    /// How far a badge's rim, as shown at `k`, is from `rect`.
    fn clear(place: Place, rect: Rect, k: f64) -> f64 {
        place.center.distance(nearest(rect, place.center)) * k - Badge::REACH
    }

    /// The rule, a row per path of it. Rows at the full size, and one at a shrink between two
    /// tenths, where a place found at full size, or for a shrink rounded up, brings the badge's rim
    /// as shown nearer than the first gap.
    #[test]
    fn a_badge_stands_beside_its_target() {
        let plain = |width, height| drawn(width, height, |_, _| WHITE);
        let find = |detail: &Detail, targets: &[(Rect, Option<Side>)], shrink| {
            places(detail, targets, shrink).expect("every callout has a place")
        };
        const NEAR: f64 = 1e-9;

        // Free ground: at the first gap, the line's end inside the target.
        let middle = Rect::new(186.0, 136.0, 214.0, 164.0);
        let free = plain(400, 300);
        let [place] = find(&free, &[(middle, None)], 1.0)[..] else {
            panic!("one place");
        };
        assert!(
            (clear(place, middle, 1.0) - GAPS[0]).abs() < NEAR,
            "{place:?}"
        );
        assert!(holds(middle.inset(-INSIDE), place.end), "{place:?}");

        // Shown at 0.55 of its size: 8 at least between the rim as shown and the target.
        let [place] = find(&free, &[(middle, None)], 0.55)[..] else {
            panic!("one place");
        };
        let rim = clear(place, middle, 0.55);
        assert!((GAPS[0]..GAPS[1]).contains(&rim), "{rim}: {place:?}");

        // A target in a corner: the badge is whole.
        let corner = Rect::new(0.0, 0.0, 28.0, 28.0);
        let [place] = find(&free, &[(corner, None)], 1.0)[..] else {
            panic!("one place");
        };
        let whole = Rect::new(0.0, 0.0, 400.0, 300.0).inset(-Badge::REACH);
        assert!(holds(whole, place.center), "{place:?}");

        // Two buttons side by side in a bar at the top, higher than wide: the nearest place of the
        // first is on the second.
        let icons = [
            Rect::new(128.0, 4.0, 156.0, 36.0),
            Rect::new(100.0, 4.0, 128.0, 36.0),
        ];
        let both = find(&free, &icons.map(|icon| (icon, None)), 1.0);
        for (n, place) in both.iter().enumerate() {
            for icon in icons {
                assert!(clear(*place, icon, 1.0) >= 0.0, "{n}: {both:?}");
            }
        }
        let apart = both[0].center.distance(both[1].center);
        assert!(apart >= 2.0 * Badge::REACH + APART, "{both:?}");

        // Stripes on every side but the right, farther than a line goes: the detail under the
        // badge decides.
        let line = middle.inflate(12.0, 12.0);
        let busy = drawn(400, 300, |x, y| {
            let plain = holds(line, Point::new(f64::from(x), f64::from(y)));
            if x < 214 && !plain && x / 2 % 2 == 0 {
                BLACK
            } else {
                WHITE
            }
        });
        let [place] = find(&busy, &[(middle, None)], 1.0)[..] else {
            panic!("one place");
        };
        assert!(place.center.x - Badge::REACH >= 214.0, "{place:?}");

        // A side named, each.
        for side in Side::ALL {
            let [place] = find(&free, &[(middle, Some(side))], 1.0)[..] else {
                panic!("one place");
            };
            assert!(on_side(side, middle, place.center), "{side:?}: {place:?}");
        }

        // A picture filled by its target: no room, but for a reader over it.
        let small = plain(40, 40);
        let filled = Rect::new(2.0, 2.0, 38.0, 38.0);
        let targets = [(filled, None)];
        assert_eq!(places(&small, &targets, 1.0), Err(0));
        let [over] = places_always(&small, &targets, 1.0)[..] else {
            panic!("one place");
        };
        assert_eq!((over.center, over.end), (filled.center(), filled.center()));

        // One plain lane among stripes: the second badge does not stand on the first's line.
        let lane = drawn(240, 120, |x, _| {
            if (94..122).contains(&x) || x / 2 % 2 == 1 {
                WHITE
            } else {
                BLACK
            }
        });
        let targets = [
            Rect::new(127.0, 24.0, 155.0, 38.0),
            Rect::new(0.0, 0.0, 200.0, 20.0),
        ];
        let both = find(&lane, &targets.map(|target| (target, None)), 1.0);
        for (line, badge) in [(0, 1), (1, 0)] {
            let off = off_line(both[line], both[badge].center);
            assert!(off >= Badge::REACH + APART, "{line} {badge}: {both:?}");
        }
    }
}
