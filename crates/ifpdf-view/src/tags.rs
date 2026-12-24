//! Where the pop-ups beside the things a tool found stand:
//! a pure function of the things' frames on the surface, the boxes' measured sizes and the
//! window's area. No toolkit state: the surface measures the boxes and calls it.

use masonry::kurbo::{Rect, Size};

/// A box's distance from the frame of its thing (logical pixels).
pub(crate) const GAP: f64 = 12.0;
/// The room of a mark around a thing's frame, which no box may take.
pub(crate) const ROOM: f64 = 8.0;
/// The most boxes placed; the others are as those with no place.
pub(crate) const MOST: usize = 24;
/// The most things with a fault joined to a box away from them.
pub(crate) const JOINED: usize = 8;
/// The grid a joined box is placed on.
pub(crate) const GRID: f64 = 24.0;
/// What a box carried over may miss the window's edge or another box by: a place kept as a
/// distance from its thing comes back with a float's error.
const SLACK: f64 = 1e-6;

/// A box that wants a place: the frame of its thing on the surface, the box's size, whether the
/// thing has a fault, whether it was opened by hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wanted {
    pub around: Rect,
    pub size: Size,
    pub wrong: bool,
    pub first: bool,
}

/// Where a box stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Stands {
    /// Beside its thing.
    Beside(Rect),
    /// A thing with a fault and no place beside it: the nearest free place on the grid, a line
    /// joining them, its mark kept.
    Joined(Rect),
    /// No place: a mark at its thing.
    Mark,
}

/// Where a thing stands in the order of the boxes: one opened by hand first, then those with a
/// fault, then the others as they stand (a key of a stable sort).
pub(crate) fn rank(first: bool, wrong: bool) -> (bool, bool) {
    (!first, !wrong)
}

/// The places of the boxes, in the order of `wanted`: one opened by hand first, then those with a
/// fault, then the others as they stand. Each is tried under its thing, above, right and left,
/// [`GAP`] off its frame, first with the near edges level, then with the far ones; a place is free
/// in `area` (not asked for a thing wholly out of it) clear of the boxes placed and of every
/// thing's frame widened by [`ROOM`], those of `others` too (the things with no box built). At
/// most [`MOST`] boxes are placed. A thing with a fault and no place beside it, in sight, takes
/// the free place on a grid of [`GRID`] nearest to its frame, at most [`JOINED`] such.
pub(crate) fn places(wanted: &[Wanted], others: &[Rect], area: Rect) -> Vec<Stands> {
    places_around(wanted, others, area, &[], 0)
}

/// [`places`] around the boxes `held`, which stay where they are, `joined` of them joined.
fn places_around(
    wanted: &[Wanted],
    others: &[Rect],
    area: Rect,
    held: &[Rect],
    mut joined: usize,
) -> Vec<Stands> {
    let mut order: Vec<(usize, &Wanted)> = wanted.iter().enumerate().collect();
    order.sort_by_key(|(_, w)| rank(w.first, w.wrong));
    let rooms: Vec<Rect> = (wanted.iter().map(|w| w.around))
        .chain(others.iter().copied())
        .map(|around| around.inflate(ROOM, ROOM))
        .collect();
    let mut out = vec![Stands::Mark; wanted.len()];
    let mut placed: Vec<Rect> = held.to_vec();
    for &(i, wanted) in &order {
        if placed.len() >= MOST {
            break;
        }
        let Wanted {
            around: a, size, ..
        } = *wanted;
        let seen = a.intersect(area).area() > 0.0;
        let (w, h) = (size.width, size.height);
        let tries = [
            // Under, above: the left edges level, then the right ones.
            Rect::new(a.x0, a.y1 + GAP, a.x0 + w, a.y1 + GAP + h),
            Rect::new(a.x1 - w, a.y1 + GAP, a.x1, a.y1 + GAP + h),
            Rect::new(a.x0, a.y0 - GAP - h, a.x0 + w, a.y0 - GAP),
            Rect::new(a.x1 - w, a.y0 - GAP - h, a.x1, a.y0 - GAP),
            // Right, left: the top edges level, then the bottom ones.
            Rect::new(a.x1 + GAP, a.y0, a.x1 + GAP + w, a.y0 + h),
            Rect::new(a.x1 + GAP, a.y1 - h, a.x1 + GAP + w, a.y1),
            Rect::new(a.x0 - GAP - w, a.y0, a.x0 - GAP, a.y0 + h),
            Rect::new(a.x0 - GAP - w, a.y1 - h, a.x0 - GAP, a.y1),
        ];
        let free = |r: &Rect| (!seen || area.contains_rect(*r)) && clear(r, &placed, &rooms);
        if let Some(place) = tries.into_iter().find(|r| free(r))
            && let Some(slot) = out.get_mut(i)
        {
            placed.push(place);
            *slot = Stands::Beside(place);
        }
    }
    for (i, wanted) in order {
        if joined >= JOINED || placed.len() >= MOST {
            break;
        }
        let a = wanted.around;
        if !wanted.wrong || out.get(i) != Some(&Stands::Mark) || a.intersect(area).area() <= 0.0 {
            continue;
        }
        let (w, h) = (wanted.size.width, wanted.size.height);
        let mut best: Option<(f64, Rect)> = None;
        let mut y = (area.y0 / GRID).ceil() * GRID;
        while y + h <= area.y1 {
            let mut x = (area.x0 / GRID).ceil() * GRID;
            while x + w <= area.x1 {
                let r = Rect::new(x, y, x + w, y + h);
                let far = apart(r, a);
                if best.is_none_or(|(near, _)| far < near) && clear(&r, &placed, &rooms) {
                    best = Some((far, r));
                }
                x += GRID;
            }
            y += GRID;
        }
        if let (Some((_, place)), Some(slot)) = (best, out.get_mut(i)) {
            placed.push(place);
            *slot = Stands::Joined(place);
            joined += 1;
        }
    }
    out
}

/// The places of the boxes of one series: `stood` is where each box of `wanted` stood,
/// as its thing stands now, its size then, and whether it was joined to it; none for a new thing's.
/// A box of the same size stays. One that grew keeps its upper left corner if it then is clear of
/// its thing and of the other boxes kept, and in `area` (not asked for a thing wholly out of it);
/// else the edges that face its thing; else it is placed anew, with the new things' boxes, around
/// those kept, as [`places`] does. Along an axis on which it got smaller it keeps at once the edge
/// that faces its thing, or, where none does, the one nearer to the thing's same edge, so that it
/// draws away from its thing neither way.
pub(crate) fn places_kept(
    wanted: &[Wanted],
    stood: &[Option<(Rect, Size, bool)>],
    others: &[Rect],
    area: Rect,
) -> Vec<Stands> {
    let mut held: Vec<Option<(Rect, bool)>> = (stood.iter())
        .map(|stood| stood.map(|(place, _, joined)| (place, joined)))
        .collect();
    let mut order: Vec<usize> = (0..wanted.len()).collect();
    order.sort_by_key(|i| wanted.get(*i).map(|w| rank(w.first, w.wrong)));
    for i in order {
        let (Some(wanted), Some((old, joined))) = (wanted.get(i), held.get(i).copied().flatten())
        else {
            continue;
        };
        // The sizes as measured: a rectangle's own comes back with a float's error.
        let Some((_, was, _)) = stood.get(i).copied().flatten() else {
            continue;
        };
        if was == wanted.size {
            continue;
        }
        let thing = wanted.around;
        let room = [thing.inflate(ROOM, ROOM)];
        let kept: Vec<Rect> = (held.iter().enumerate())
            .filter(|(at, _)| *at != i)
            .filter_map(|(_, held)| held.map(|(r, _)| r))
            .collect();
        let seen = thing.intersect(area).area() > 0.0;
        let x = starts(
            (old.x0, old.x1),
            (thing.x0, thing.x1),
            was.width,
            wanted.size.width,
        );
        let y = starts(
            (old.y0, old.y1),
            (thing.y0, thing.y1),
            was.height,
            wanted.size.height,
        );
        let tries = [
            Rect::from_origin_size((x[0], y[0]), wanted.size),
            Rect::from_origin_size((x[1], y[1]), wanted.size),
        ];
        let free = |r: &Rect| {
            let r = r.inflate(-SLACK, -SLACK);
            (!seen || area.contains_rect(r)) && clear(&r, &kept, &room)
        };
        let place = tries.into_iter().find(|r| free(r));
        if let Some(slot) = held.get_mut(i) {
            *slot = place.map(|r| (r, joined));
        }
    }
    let new: Vec<usize> = (0..wanted.len())
        .filter(|i| held.get(*i).is_none_or(Option::is_none))
        .collect();
    let anew: Vec<Wanted> = (new.iter())
        .filter_map(|i| wanted.get(*i).copied())
        .collect();
    let kept: Vec<Rect> = held.iter().flatten().map(|(r, _)| *r).collect();
    let others: Vec<Rect> = (wanted.iter().zip(&held))
        .filter_map(|(w, held)| held.map(|_| w.around))
        .chain(others.iter().copied())
        .collect();
    let joined = held.iter().flatten().filter(|(_, joined)| *joined).count();
    let found = places_around(&anew, &others, area, &kept, joined);
    let mut out: Vec<Stands> = (held.iter())
        .map(|held| match held {
            Some((r, true)) => Stands::Joined(*r),
            Some((r, false)) => Stands::Beside(*r),
            None => Stands::Mark,
        })
        .collect();
    for (i, stands) in new.into_iter().zip(found) {
        if let Some(slot) = out.get_mut(i) {
            *slot = stands;
        }
    }
    out
}

/// Where a box that stood on `old` along an axis beside its `thing`, and measured `was` along it,
/// may begin there once it measures `now`, the likelier first: [`places_kept`].
fn starts(old: (f64, f64), thing: (f64, f64), was: f64, now: f64) -> [f64; 2] {
    let (near, far) = (old.0, old.1 - now);
    let before = old.1 <= thing.0;
    if now >= was {
        // The upper left corner, then the edge that faces the thing.
        return [near, if before { far } else { near }];
    }
    let beside = !before && old.0 < thing.1;
    let ends = beside && (old.1 - thing.1).abs() < (old.0 - thing.0).abs();
    [if before || ends { far } else { near }; 2]
}

/// Whether `r` meets none of the boxes placed and the rooms of the things.
fn clear(r: &Rect, placed: &[Rect], rooms: &[Rect]) -> bool {
    !(placed.iter().chain(rooms)).any(|other| r.intersect(*other).area() > 0.0)
}

/// The distance between two rectangles, 0 where they meet.
fn apart(a: Rect, b: Rect) -> f64 {
    let dx = (b.x0 - a.x1).max(a.x0 - b.x1).max(0.0);
    let dy = (b.y0 - a.y1).max(a.y0 - b.y1).max(0.0);
    dx.hypot(dy)
}


#[cfg(test)]
mod tests {
    use masonry::kurbo::Point;

    use super::*;

    const AREA: Rect = Rect::new(0.0, 0.0, 800.0, 600.0);
    const BOX: Size = Size::new(180.0, 60.0);

    fn code(x: f64, y: f64) -> Wanted {
        Wanted {
            around: Rect::new(x, y, x + 100.0, y + 50.0),
            size: BOX,
            wrong: false,
            first: false,
        }
    }

    fn beside(stands: Stands) -> Rect {
        match stands {
            Stands::Beside(r) => r,
            other => panic!("no place beside: {other:?}"),
        }
    }

    #[test]
    fn a_box_stands_beside_its_code_and_covers_none() {
        // One code: under it, the left edges level.
        let one = code(100.0, 100.0);
        let r = beside(places(&[one], &[], AREA)[0]);
        assert_eq!((r.x0, r.y0), (one.around.x0, one.around.y1 + GAP));
        // At the window's lower edge: above it.
        let low = code(100.0, 540.0);
        let r = beside(places(&[low], &[], AREA)[0]);
        assert_eq!(r.y1, low.around.y0 - GAP);
        // At its right edge: under it, the right edges level.
        let right = code(700.0, 100.0);
        let r = beside(places(&[right], &[], AREA)[0]);
        assert_eq!((r.x1, r.y0), (right.around.x1, right.around.y1 + GAP));
        // Four different codes, close together: no box meets a frame or another box.
        let four = [
            code(200.0, 200.0),
            code(320.0, 200.0),
            Wanted {
                wrong: true,
                ..code(200.0, 270.0)
            },
            code(320.0, 270.0),
        ];
        let stands = places(&four, &[], AREA);
        let boxes: Vec<Rect> = stands
            .iter()
            .filter_map(|s| match s {
                Stands::Beside(r) => Some(*r),
                _ => None,
            })
            .collect();
        assert!(
            matches!(stands[2], Stands::Beside(_)),
            "the faulty one first"
        );
        let meets = |a: &Rect, b: &Rect| a.intersect(*b).area() > 0.0;
        for (i, a) in boxes.iter().enumerate() {
            assert!(AREA.contains_rect(*a), "{a:?}");
            for w in &four {
                assert!(!meets(a, &w.around.inflate(ROOM, ROOM)), "{a:?} on {w:?}");
            }
            for b in &boxes[i + 1..] {
                assert!(!meets(a, b), "{a:?} on {b:?}");
            }
        }
        // A box larger than the window: no place.
        let large = Wanted {
            size: Size::new(900.0, 60.0),
            ..one
        };
        assert_eq!(places(&[large], &[], AREA), [Stands::Mark]);
    }

    #[test]
    fn at_most_24_boxes_are_placed() {
        let many: Vec<Wanted> = (0..200)
            .map(|i| {
                let (x, y) = (f64::from(i % 20) * 400.0, f64::from(i / 20) * 300.0);
                Wanted {
                    size: Size::new(100.0, 40.0),
                    ..code(x, y)
                }
            })
            .collect();
        let wide = Rect::new(-1e5, -1e5, 1e5, 1e5);
        let stands = places(&many, &[], wide);
        let placed = stands.iter().filter(|s| matches!(s, Stands::Beside(_)));
        assert_eq!(placed.count(), MOST);
    }

    #[test]
    fn on_a_dense_sheet_the_faulty_code_is_joined_and_the_others_have_marks() {
        // 4 × 3 codes whose gaps hold no box, and under the last row a band too low for a box 12
        // off the codes, not for one on the grid.
        let area = Rect::new(0.0, 0.0, 800.0, 590.0);
        let sheet: Vec<Wanted> = (0..12)
            .map(|i| {
                let (x, y) = (
                    20.0 + 200.0 * f64::from(i % 4),
                    20.0 + 190.0 * f64::from(i / 4),
                );
                Wanted {
                    around: Rect::new(x, y, x + 150.0, y + 120.0),
                    wrong: i == 5,
                    ..code(0.0, 0.0)
                }
            })
            .collect();
        let stands = places(&sheet, &[], area);
        let Stands::Joined(r) = stands[5] else {
            panic!("the faulty one joined: {:?}", stands[5]);
        };
        assert!(area.contains_rect(r), "{r:?}");
        assert_eq!((r.x0 % GRID, r.y0 % GRID), (0.0, 0.0), "{r:?}");
        for w in &sheet {
            assert!(
                r.intersect(w.around.inflate(ROOM, ROOM)).area() <= 0.0,
                "{r:?} on {w:?}"
            );
        }
        let others = stands.iter().enumerate().filter(|(i, _)| *i != 5);
        assert!(
            others.into_iter().all(|(_, s)| *s == Stands::Mark),
            "{stands:?}"
        );
    }

    /// a box of a series that grows keeps its upper left corner, or the edges that face
    /// its thing; with no room for either it alone is placed anew; a new thing's box moves none; one
    /// that gets smaller draws away from its thing on no side.
    #[test]
    fn a_box_of_a_series_keeps_its_place() {
        let grown = Size::new(BOX.width + 20.0, BOX.height + 40.0);
        let kept = |wanted: Wanted, old: Rect| {
            let grown = Wanted {
                size: grown,
                ..wanted
            };
            beside(places_kept(&[grown], &[Some((old, BOX, false))], &[], AREA)[0])
        };
        // Under its thing: the upper left corner.
        let thing = code(300.0, 200.0);
        let under = beside(places(&[thing], &[], AREA)[0]);
        assert_eq!(kept(thing, under).origin(), under.origin());
        // Above it, the lower edge; left of it, the right one: neither covers its thing.
        let above = Rect::from_origin_size((300.0, 200.0 - GAP - BOX.height), BOX);
        let r = kept(thing, above);
        assert_eq!((r.x0, r.y1), (above.x0, above.y1));
        let left = Rect::from_origin_size((300.0 - GAP - BOX.width, 200.0), BOX);
        let r = kept(thing, left);
        assert_eq!((r.x1, r.y0), (left.x1, left.y0));
        assert_eq!(r.intersect(thing.around).area(), 0.0);

        // One that gets smaller stays at its thing: above it the lower edge, at the gap; under it
        // with the right edges level the right one. A second box stays.
        let aside = code(600.0, 400.0);
        let other = Rect::from_origin_size((600.0, 450.0 + GAP), BOX);
        let shrunk = |size: Size, old: Rect| {
            let wanted = [Wanted { size, ..thing }, aside];
            let stood = [Some((old, BOX, false)), Some((other, BOX, false))];
            let stands = places_kept(&wanted, &stood, &[], AREA);
            assert_eq!(beside(stands[1]), other);
            beside(stands[0])
        };
        let r = shrunk(Size::new(BOX.width, 25.0), above);
        assert_eq!((r.x0, r.y1), (above.x0, thing.around.y0 - GAP));
        let level = Rect::from_origin_size((400.0 - BOX.width, 250.0 + GAP), BOX);
        let r = shrunk(Size::new(70.0, BOX.height), level);
        assert_eq!((r.x1, r.y0), (thing.around.x1, level.y0));

        // Two things, the first one's box under it and the second's under that box's reach: the
        // first grows into it and is placed anew alone, the second stays.
        let (first, second) = (code(100.0, 100.0), code(100.0, 300.0));
        let stood = [
            Some((Rect::new(100.0, 162.0, 280.0, 222.0), BOX, false)),
            Some((Rect::new(100.0, 222.0, 280.0, 282.0), BOX, false)),
        ];
        let large = Wanted {
            size: grown,
            ..first
        };
        let stands = places_kept(&[large, second], &stood, &[], AREA);
        assert_eq!(beside(stands[1]), stood[1].expect("it stood").0);
        let moved = beside(stands[0]);
        assert_ne!(moved.origin(), Point::new(100.0, 162.0));
        assert_eq!(moved.intersect(beside(stands[1])).area(), 0.0, "{moved:?}");

        // A new thing, first in the order: its box goes around the one that stands.
        let old = beside(places(&[first], &[], AREA)[0]);
        let new = Wanted {
            wrong: true,
            ..code(100.0, 290.0)
        };
        let stands = places_kept(&[first, new], &[Some((old, BOX, false)), None], &[], AREA);
        assert_eq!(beside(stands[0]), old);
        assert_eq!(beside(stands[1]).intersect(old).area(), 0.0);

        // A box of the same size scrolled across the window's lower edge stays, at whatever
        // fraction of a pixel; a grown one a float's error past the window's edge keeps its
        // corner.
        for step in 0..100 {
            let scrolled = code(
                100.0 + f64::from(step) * 0.137,
                500.1 + f64::from(step) * 0.1,
            );
            let place = Rect::from_origin_size((scrolled.around.x0, scrolled.around.y1 + GAP), BOX);
            let stands = places_kept(&[scrolled], &[Some((place, BOX, false))], &[], AREA);
            assert_eq!(beside(stands[0]), place, "{step}");
        }
        let edge = Rect::from_origin_size((-1e-12, 262.0), BOX);
        assert_eq!(kept(code(0.0, 200.0), edge).origin(), edge.origin());
    }
}
