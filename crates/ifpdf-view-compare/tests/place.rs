//! Where the second page lies on the first.

mod made;

use std::cell::Cell;

use ifpdf_view_compare::{
    ByTrim, Kept, Overview, Placed, Placement, Sheet, Tile, Trimmed, Trust, Turn, by_picture,
    by_trim,
};
use made::{Plate, Shown, artwork, blank, cut, dots, fill, laid, placed, put, sheet, text, tiles};

const MM: f64 = 72.0 / 25.4;
/// Pixels a millimeter at 300 ppi.
const PX: f64 = 300.0 / 25.4;
const SIZE: (usize, usize) = (1000, 750);
/// In the middle of a page of `SIZE`, 240 x 180 points.
const MIDDLE: [f64; 4] = [20.0, 15.0, 220.0, 165.0];

fn with_trim(size: (usize, usize), trim: Option<[f64; 4]>) -> Sheet {
    Sheet {
        trim,
        ..sheet(size, &["Ink"])
    }
}

/// A sheet at 75 ppi, of which one pixel is 0.96 points.
fn coarse(size: (usize, usize)) -> Sheet {
    Sheet {
        ppi: 75,
        ..sheet(size, &["Ink"])
    }
}

fn turns(by_trim: &ByTrim) -> &[Trimmed] {
    match by_trim {
        ByTrim::Turns(turns) => turns,
        ByTrim::No => &[],
    }
}

/// The page with its samples turned by half laid over it: the same in both turns.
fn symmetric(page: &[u8]) -> Vec<u8> {
    (page.iter().zip(page.iter().rev()))
        .map(|(a, b)| *a.max(b))
        .collect()
}

fn doubt(turn: Option<Placement>, repeat: bool) -> Trust {
    Trust::Doubtful { turn, repeat }
}

/// How far a shift lies from one in pixels at 300 ppi, on the worse side.
fn off(at: &Placement, by: [f64; 2]) -> f64 {
    let [x, y] = [0, 1].map(|n| (at.shift[n] * 300.0 / 72.0 - by[n]).abs());
    x.max(y)
}

#[test]
fn trim_boxes_place_a_page() {
    // 240 x 180 points; trims of 200 x 100 points at unlike corners.
    let first = with_trim(SIZE, Some([10.0, 20.0, 210.0, 120.0]));
    let sizes = |w: f64, h: f64| with_trim(SIZE, Some([30.0, 50.0, 30.0 + w, 50.0 + h]));
    let told = |second: &Sheet, ratio| -> Vec<(Turn, [f64; 2], bool)> {
        let told = by_trim(&first, second, ratio);
        let one = |t: &Trimmed| (t.placement.turn, t.placement.shift.map(f64::round), t.exact);
        turns(&told).iter().map(one).collect()
    };
    let both = |none, half, exact| vec![(Turn::None, none, exact), (Turn::Half, half, exact)];
    assert_eq!(
        told(&sizes(200.0, 100.0), 1.0),
        both([-20.0, -30.0], [0.0, -10.0], true)
    );
    let by = 0.3 * MM;
    assert_eq!(
        told(&sizes(200.0 + by, 100.0), 1.0),
        both([-20.0, -30.0], [0.0, -10.0], false)
    );
    assert_eq!(told(&sizes(200.0 + 0.6 * MM, 100.0), 1.0), []);
    assert_eq!(told(&with_trim(SIZE, None), 1.0), []);
    // Twice as large as shown: the sizes agree by the ratio, and equal ones do not.
    assert_eq!(
        told(&sizes(100.0, 50.0), 2.0),
        both([-50.0, -80.0], [-210.0, -140.0], true)
    );
    assert_eq!(told(&sizes(200.0, 100.0), 2.0), []);
    // A square agrees in every turn; one a little higher than wide exactly in two.
    for (high, quarters) in [(100.0, true), (100.0 + by, false)] {
        let square = with_trim(SIZE, Some([10.0, 20.0, 110.0, 20.0 + high]));
        let told = by_trim(&square, &square, 1.0);
        let exact: Vec<(Turn, bool)> = (turns(&told).iter())
            .map(|t| (t.placement.turn, t.exact))
            .collect();
        let [right, left] = [Turn::Right, Turn::Left].map(|turn| (turn, quarters));
        assert_eq!(exact, [(Turn::None, true), (Turn::Half, true), right, left]);
    }

    // Equal trims mean no turn, unless the picture says better.
    let mut picture = Plate::new(SIZE.0, SIZE.1);
    artwork(&mut picture, [50.0, 90.0, 870.0, 490.0], 3);
    let picture = picture.bytes();
    let middle = with_trim(SIZE, Some(MIDDLE));
    let equal = by_trim(&middle, &middle, 1.0);
    let [none, half] = turns(&equal) else {
        panic!("{equal:?}");
    };
    let as_it_is = Placed {
        placement: none.placement,
        trust: Trust::Sure,
    };
    for page in [picture.clone(), symmetric(&picture), vec![0; picture.len()]] {
        let page = Shown::one(&middle, &page);
        assert_eq!(placed(&equal, &page, &page), Ok(as_it_is));
    }
    let page = Shown::one(&middle, &picture);
    let turned: Vec<u8> = picture.iter().rev().copied().collect();
    let by_half = Placed {
        placement: half.placement,
        trust: doubt(Some(none.placement), false),
    };
    assert_eq!(
        placed(&equal, &page, &Shown::one(&middle, &turned)),
        Ok(by_half)
    );
    // A tile lacking in the overview or let go from the plates: the other turn has not been ruled out.
    let mut lacking = [Shown::one(&middle, &picture), Shown::one(&middle, &picture)];
    lacking[0].overview = Overview::new(&middle, 300, &[0]).unwrap();
    lacking[1].kept = Kept::new(middle.raster, 1, 1 << 30).unwrap();
    for at in tiles(SIZE).into_iter().filter(|&at| at != (1, 1)) {
        let samples = cut(&picture, SIZE, at);
        let plates = vec![&samples[..]];
        let part = page.overview.part(&Tile { at, plates }).unwrap();
        lacking[0].overview.put(part).unwrap();
        put(
            &mut lacking[1].kept,
            std::slice::from_ref(&picture),
            SIZE,
            at,
        );
    }
    for lacking in &lacking {
        let found = placed(&equal, lacking, &page).unwrap();
        assert_eq!(
            (found.placement, found.trust),
            (none.placement, doubt(None, false))
        );
    }

    // The sides exchanged: the picture chooses between the quarter turns, and the shift stays the trims', though the
    // artwork lies 1 mm further.
    let size = (SIZE.1, SIZE.0);
    let second = laid(&picture, SIZE, size, Turn::Left, [PX as i64, 0]);
    // T to the left takes (x, y) to (y, w - x): the trim that lands on the first's.
    let turned = with_trim(size, Some([180.0 - 120.0, 10.0, 180.0 - 20.0, 210.0]));
    let second = Shown::one(&turned, &second);
    let mut page = Shown::one(&first, &picture);
    let either = by_trim(&first, &turned, 1.0);
    let found = placed(&either, &page, &second).unwrap();
    assert!(
        found.trust == Trust::Sure && found.placement.turn == Turn::Left,
        "{found:?}"
    );
    assert!(off(&found.placement, [0.0; 2]) < 1e-6, "{found:?}");
    // Every tile came blank first, as after a stop, and then right: the later copy counts.
    page.overview = Overview::new(&first, 300, &[0]).unwrap();
    fill(&mut page.overview, &[&vec![0; picture.len()]], SIZE);
    fill(&mut page.overview, &[&picture], SIZE);
    assert_eq!(placed(&either, &page, &second), Ok(found));
}

#[test]
fn the_picture_places_a_page_in_every_turn() {
    let drawn = |aside: f64| {
        let ink = |seed| {
            let mut plate = Plate::new(SIZE.0, SIZE.1);
            artwork(&mut plate, [60.0 + aside, 60.0, 940.0 + aside, 690.0], seed);
            plate.bytes()
        };
        [ink(8), ink(21), vec![200; SIZE.0 * SIZE.1]]
    };
    let inks = drawn(0.0);
    // The first file has the flat ink in the middle, the second one the others exchanged and the flat one last.
    let first = Shown::new(
        &coarse(SIZE),
        75,
        &[0, 2, 1],
        &[&inks[0], &inks[2], &inks[1]],
    );
    let by = [37, -22];
    for turn in Turn::ALL {
        // In one turn the second page's artwork lies a quarter of a pixel further, so the page a quarter less.
        let aside = if turn == Turn::Right { 0.25 } else { 0.0 };
        let page = drawn(aside);
        let shift = [by[0] as f64 - aside, by[1] as f64];
        let size = if turn.quarter() {
            (SIZE.1, SIZE.0)
        } else {
            SIZE
        };
        let other = |page: &[Vec<u8>; 3]| {
            let plates = page.each_ref().map(|ink| laid(ink, SIZE, size, turn, by));
            let [a, b, flat] = plates.each_ref().map(Vec::as_slice);
            Shown::new(&coarse(size), 75, &[1, 0, 2], &[b, a, flat])
        };
        let mut second = other(&page);
        // One place of the sixteen is another picture in the plates kept: the others outvote it.
        let mut spoiled = page.clone();
        for ink in &mut spoiled[..2] {
            for row in ink.chunks_mut(SIZE.0).skip(200).take(160) {
                row[290..500].reverse();
            }
        }
        second.kept = other(&spoiled).kept;
        let found = placed(&ByTrim::No, &first, &second).unwrap();
        let off = [0, 1].map(|n| (found.placement.shift[n] * 75.0 / 72.0 - shift[n]).abs());
        assert!(
            found.trust == Trust::Sure && found.placement.turn == turn,
            "{turn:?}: {found:?}"
        );
        assert!(off.iter().all(|v| *v < 0.1), "{turn:?}: {found:?}");
    }
}

#[test]
fn equal_labels_are_not_sure_and_paper_has_no_place() {
    let mut page = Plate::new(SIZE.0, SIZE.1);
    for n in 0..12 {
        let (x, y) = (f64::from(n % 4) * 250.0, f64::from(n / 4) * 250.0);
        artwork(&mut page, [x + 10.0, y + 10.0, x + 240.0, y + 240.0], 5);
    }
    let labels = Shown::one(&coarse(SIZE), &page.bytes());
    let found = placed(&ByTrim::No, &labels, &labels).unwrap();
    assert!(
        matches!(found.trust, Trust::Doubtful { repeat: true, .. }),
        "{found:?}"
    );

    let paper = Shown::one(&coarse(SIZE), &vec![0; SIZE.0 * SIZE.1]);
    let corners = Placed {
        placement: made::IN_PLACE,
        trust: doubt(None, false),
    };
    assert_eq!(placed(&ByTrim::No, &paper, &labels), Ok(corners));
    assert_eq!(placed(&ByTrim::No, &paper, &paper), Ok(corners));
}

#[test]
fn a_nearly_symmetric_page_names_the_other_turn() {
    let mut page = Plate::new(SIZE.0, SIZE.1);
    blank(&mut page, [80.0, 90.0, 920.0, 660.0], 3.0);
    text(&mut page, [350.0, 340.0], 8, 24.0, 5);
    let page = page.bytes();
    let by = [14, -9];
    let turned = laid(&page, SIZE, SIZE, Turn::Half, by);
    let first = with_trim(SIZE, Some(MIDDLE));
    let [l, t, r, b] = MIDDLE;
    let longer = with_trim(SIZE, Some([l, t, r + 0.3 * MM, b]));
    let [first_page, second] = [(&first, &page), (&longer, &turned)].map(|(s, p)| Shown::one(s, p));
    let by_trims = by_trim(&first, &longer, 1.0);
    assert_eq!(turns(&by_trims).len(), 2);
    // The blank lies in the middle, so not turned it is found the other way.
    let place = |at: &Placement| match at.turn {
        Turn::Half => off(at, by.map(|v| v as f64)) < 1.0,
        Turn::None => off(at, by.map(|v| -v as f64)) < 1.0,
        _ => false,
    };
    for by_trim in [by_trims, ByTrim::No] {
        let found = placed(&by_trim, &first_page, &second).unwrap();
        let Trust::Doubtful {
            turn: Some(rival), ..
        } = found.trust
        else {
            panic!("{found:?}");
        };
        assert!(
            rival.turn != found.placement.turn && place(&found.placement) && place(&rival),
            "{found:?}"
        );
    }
}

#[test]
fn a_repeat_is_not_sure() {
    let mut page = Plate::new(SIZE.0, SIZE.1);
    dots(&mut page, 20.0, [0.0; 2]);
    artwork(&mut page, [30.0, 30.0, 970.0, 720.0], 8);
    let page = page.bytes();
    let [l, t, r, b] = MIDDLE;
    let [first, second] = [0.0, 0.3 * MM].map(|by| with_trim(SIZE, Some([l, t, r + by, b])));
    let by_trims = by_trim(&first, &second, 1.0);
    let shown = |page: &[u8], other: &[u8]| (Shown::one(&first, page), Shown::one(&second, other));
    let (one, other) = shown(&page, &page);
    let found = placed(&by_trims, &one, &other).unwrap();
    assert!(
        matches!(found.trust, Trust::Doubtful { repeat: true, .. }),
        "{found:?}"
    );

    // Nothing repeats, but the artwork lies 50 px further inside its trim, and the places look no further than 38.
    let mut page = Plate::new(SIZE.0, SIZE.1);
    artwork(&mut page, [80.0, 80.0, 920.0, 670.0], 8);
    let page = page.bytes();
    let (one, other) = shown(&page, &laid(&page, SIZE, SIZE, Turn::None, [50, 0]));
    let found = placed(&by_trims, &one, &other).unwrap();
    assert_ne!(found.trust, Trust::Sure, "{found:?}");
}

#[test]
fn a_stop_is_heard() {
    let mut page = Plate::new(SIZE.0, SIZE.1);
    artwork(&mut page, [60.0, 60.0, 940.0, 690.0], 8);
    let page = Shown::one(&coarse(SIZE), &page.bytes());
    // Says stop at one look alone, so that one not heard is not made good by the next.
    let looks = |stop_at: usize| {
        let looks = Cell::new(0);
        let stopped = || {
            looks.set(looks.get() + 1);
            looks.get() == stop_at
        };
        let found = by_picture(&ByTrim::No, 1.0, page.page(), page.page(), &stopped);
        (looks.get(), found.unwrap())
    };
    let (all, found) = looks(0);
    assert!(found.is_some());
    // In the coarse search, in the votes, at the last.
    for n in [1, all * 3 / 4, all] {
        assert_eq!(looks(n), (n, None));
    }
}
