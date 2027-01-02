//! The mask of the pixels that differ, over either page.

mod made;

use std::ops::Range;

use ifpdf_view_compare::{Fault, Mode, Pair, Placement, Plan, Settings, Side, Turn, Unlike};
use ifpdf_view_compare::{ZoneUnlike, of_percent};
use made::{IN_PLACE, Page, Plate, at, page, paired, planned};

const SIZE: (usize, usize) = (700, 600);
/// The arms of an L, over borders of cells and zones, off the grid of cells.
const L: [[f64; 4]; 2] = [[101.0, 57.0, 141.0, 330.0], [101.0, 290.0, 415.0, 330.0]];

fn plate(draw: impl FnOnce(&mut Plate)) -> Plate {
    let mut plate = Plate::new(SIZE.0, SIZE.1);
    draw(&mut plate);
    plate
}

/// The L as one solid.
fn strokes(plate: &mut Plate) {
    for arm in L {
        plate.rect(arm, 1.0);
    }
}

/// A plan of two pages and what each of its zones gives.
fn run(first: &Page, second: &Page, mode: Mode, by: Placement) -> (Plan, Vec<ZoneUnlike>) {
    let (plan, [one, other]) = planned(first, second, mode, by, &Settings::default());
    let job = |zone| plan.job(zone, &one, &other).unwrap().unwrap();
    let zones = (0..plan.zones()).map(|zone| {
        let (found, unlike) = job(zone).run_unlike();
        // The cells are those of the plain run.
        assert_eq!(format!("{found:?}"), format!("{:?}", job(zone).run()));
        unlike
    });
    let zones = zones.collect();
    (plan, zones)
}

fn unlike(first: &Page, second: &Page, mode: Mode, by: Placement) -> Unlike {
    let (plan, zones) = run(first, second, mode, by);
    let mut all = Unlike::new(&plan, 1 << 30);
    for zone in zones {
        assert!(!all.whole());
        all.put(zone).unwrap();
    }
    assert!(all.whole());
    all
}

/// The whole of a page's raster.
fn whole(page: &Page) -> [u32; 4] {
    [0, 0, page.sheet.raster.0, page.sheet.raster.1]
}

/// The pixels of a plate with print, each as `mark`.
fn printed(plate: &[u8], mark: u8) -> Vec<u8> {
    let floor = of_percent(Settings::default().floor_percent);
    plate.iter().map(|&v| u8::from(v >= floor) * mark).collect()
}

/// Compares without a print of all samples where they are not alike.
fn assert_alike(mask: &[u8], expected: &[u8], what: &str) {
    assert_eq!(mask.len(), expected.len(), "{what}");
    let wrong = mask.iter().zip(expected).position(|(a, b)| a != b);
    assert_eq!(wrong, None, "{what}");
}

#[test]
fn the_mask_is_what_one_file_alone_has() {
    let blank = plate(|_| ());
    let stroke = plate(strokes);
    // Over the corner of four zones and the end of the stroke.
    let dot = plate(|p| {
        p.disc([256.0, 256.0], 41.0, 1.0);
    });
    let first = page(&[("Plum", &stroke), ("Teal", &blank)]);
    // The second file has its inks in another order.
    let second = page(&[("Teal", &dot), ("Plum", &blank)]);
    let pairs = [(0, 1), (1, 0)].map(|(a, b)| Pair::new(Some(a), Some(b)).unwrap());
    let all = unlike(&first, &second, Mode::Inks(pairs.to_vec()), IN_PLACE);

    let stroke = printed(&first.plates[0], 1);
    let dot = printed(&second.plates[0], 2);
    // On the rim of the dot over the stroke the first file has more; a difference counts in 16 steps.
    let less = |n: usize| second.plates[0][n] >> 4 < first.plates[0][n] >> 4;
    let both = stroke.iter().zip(&dot).enumerate();
    let both = both.map(|(n, (&a, &b))| if a == 1 && less(n) { a } else { a.max(b) });
    let both: Vec<u8> = both.collect();
    let none = vec![0; both.len()];
    for (shown, expected) in [
        ([true, true], &both),
        ([true, false], &stroke),
        ([false, true], &dot),
        ([false, false], &none),
    ] {
        let mask = all.mask(Side::First, whole(&first), 300, &shown, 0);
        assert_alike(&mask, expected, &format!("{shown:?}"));
        assert_eq!(all.any(None, &shown), shown != [false, false]);
    }
}

/// The mask of a region asked in four parts, joined; the parts meet at the middle one of three columns and rows.
fn in_parts(mask: impl Fn([u32; 4]) -> Vec<u8>, columns: [u32; 3], rows: [u32; 3]) -> Vec<u8> {
    let mut parts = Vec::new();
    for down in rows.windows(2) {
        let [left, right] = [0, 1].map(|n| mask([columns[n], down[0], columns[n + 1], down[1]]));
        let lines = left.chunks((columns[1] - columns[0]) as usize);
        for (a, b) in lines.zip(right.chunks((columns[2] - columns[1]) as usize)) {
            parts.extend([a, b].concat());
        }
    }
    parts
}

#[test]
fn a_region_in_parts_is_the_region_whole() {
    let blank = page(&[("Plum", &plate(|_| ()))]);
    let marks = plate(|p| {
        strokes(p);
        p.disc([520.0, 256.0], 20.0, 1.0);
    });
    let marks = unlike(&blank, &page(&[("Plum", &marks)]), paired(&blank), IN_PLACE);
    // The last pixel of three across and down.
    let pixel = plate(|p| {
        p.rect([302.0, 251.0, 303.0, 252.0], 1.0);
    });
    let pixel = unlike(&blank, &page(&[("Plum", &pixel)]), paired(&blank), IN_PLACE);

    for (ppi, grow, wide) in [(600, 0, 2), (300, 0, 1), (100, 2, 5)] {
        let of = |v: u32| v * ppi / 300;
        // The parts meet at the pixel, inside the stroke and beside the round.
        let (columns, rows) = ([of(90), of(303), of(700)], [of(40), of(252), of(600)]);
        for (all, count) in [(&marks, None), (&pixel, Some(wide * wide))] {
            let mask = |region| all.mask(Side::Second, region, ppi, &[true], grow);
            let together = mask([columns[0], rows[0], columns[2], rows[2]]);
            let parts = in_parts(mask, columns, rows);
            assert_alike(&parts, &together, &format!("{ppi} ppi"));
            let marked = together.iter().filter(|&&v| v == 2).count();
            assert!(count.is_none_or(|count| count == marked), "{ppi}: {marked}");
        }
    }
}

#[test]
fn a_turned_page_has_its_marks_where_they_are_on_it() {
    let first = page(&[("Plum", &plate(|_| ()))]);
    let mut own = Plate::new(500, 300);
    own.rect([101.0, 57.0, 330.0, 75.0], 1.0);
    own.rect([101.0, 57.0, 125.0, 270.0], 1.0);
    let second = page(&[("Plum", &own)]);
    let by = at(Turn::Right, [14.0, 9.0]);
    let all = unlike(&first, &second, paired(&first), by);
    let mask = all.mask(Side::Second, whole(&second), 300, &[true], 0);
    assert_alike(&mask, &printed(&second.plates[0], 2), "on its own raster");
}

#[test]
fn print_off_the_other_sheet_is_marked_on_its_own() {
    // The second page lies 60 to the right and 40 down.
    let by = at(Turn::None, [60.0, 40.0]);
    let blank = page(&[("Plum", &plate(|_| ()))]);
    let marked = |[left, top]: [f64; 2]| {
        let mark = [left, top, left + 20.0, top + 13.0];
        page(&[(
            "Plum",
            &plate(|p| {
                p.rect(mark, 1.0);
            }),
        )])
    };

    let second = marked([670.0, 580.0]);
    let all = unlike(&blank, &second, paired(&blank), by);
    let mask = all.mask(Side::Second, whole(&second), 300, &[true], 0);
    assert_alike(&mask, &printed(&second.plates[0], 2), "the second's");

    let first = marked([10.0, 12.0]);
    let all = unlike(&first, &blank, paired(&first), by);
    assert!(all.any(None, &[true]));
    assert!(!all.any(Some(Side::Second), &[true]));
    assert!(all.any(Some(Side::First), &[true]));
    assert!(all.beyond(Side::Second, &[true]) && !all.beyond(Side::First, &[true]));
}

#[test]
fn a_zone_over_the_bound_or_of_another_plan_is_not_put() {
    let first = page(&[("Plum", &plate(|_| ()))]);
    let second = page(&[(
        "Plum",
        &plate(|p| {
            p.rect(L[0], 1.0);
        }),
    )]);
    let of = || run(&first, &second, paired(&first), IN_PLACE);
    let held = unlike(&first, &second, paired(&first), IN_PLACE).held();

    let (plan, zones) = of();
    // The last zone with marks is one byte too many.
    let mut all = Unlike::new(&plan, held - 1);
    let mut refused = 0;
    for zone in zones {
        let before = all.held();
        if let Err(fault) = all.put(zone) {
            assert_eq!((fault, all.held()), (Fault::TooLarge, before));
            refused += 1;
        }
    }
    assert_eq!((refused, all.whole()), (1, false));

    let mut all = Unlike::new(&plan, held);
    let (_, others) = of();
    for zone in others {
        assert_eq!(all.put(zone), Err(Fault::Stale));
    }
    assert!(!all.whole() && !all.any(None, &[true]));
}

const CMYK: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];
/// The ground of the report, and one whose inks together are more than a solid of black.
const GROUND: [f64; 4] = [0.05, 0.0, 0.3, 0.0];
const HEAVY: [f64; 4] = [0.6, 0.5, 0.5, 0.0];
const OBJECT: [f64; 4] = [0.8, 0.2, 0.0, 0.0];
const BLACK: [f64; 4] = [0.0, 0.0, 0.0, 1.0];
/// The object in the one file, and moved right and up in the other, over borders of zones.
/// Where the edges of the two meet at (118, 164), one cell alone has the marks of both files in a pixel of 30 ppi.
const RECT: [f64; 4] = [101.0, 164.0, 401.0, 464.0];
const MOVED: [f64; 4] = [118.0, 147.0, 418.0, 447.0];

/// A page of a ground with rectangles that knock it out.
fn knocked(ground: [f64; 4], rects: &[[f64; 4]], object: [f64; 4]) -> Page {
    let plates = [0, 1, 2, 3].map(|ink| {
        plate(|p| {
            p.rect([0.0, 0.0, SIZE.0 as f64, SIZE.1 as f64], ground[ink]);
            for &rect in rects {
                p.rect(rect, object[ink]);
            }
        })
    });
    let inks = CMYK.iter().copied().zip(&plates);
    page(&inks.collect::<Vec<_>>())
}

/// The pairs of inks in this order.
fn inks<const N: usize>(order: [usize; N]) -> Mode {
    Mode::Inks(order.map(|n| Pair::new(Some(n), Some(n)).unwrap()).to_vec())
}

/// For each pixel the file that alone has one of its rectangles there: 1, 2, or 0 for none.
fn alone(rects: [&[[f64; 4]]; 2]) -> Vec<u8> {
    let pixels = (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x as f64, y as f64)));
    let has = |rects: &[[f64; 4]], (x, y)| {
        let mut rects = rects.iter();
        rects.any(|&[x0, y0, x1, y1]| (x0..x1).contains(&x) && (y0..y1).contains(&y))
    };
    let pixels = pixels.map(|at| match rects.map(|rects| has(rects, at)) {
        [true, false] => 1,
        [false, true] => 2,
        _ => 0,
    });
    pixels.collect()
}

/// The files the other way round.
fn other(mask: &[u8]) -> Vec<u8> {
    mask.iter().map(|&v| (3 - v) % 3).collect()
}

/// Every mark is its pixel's `owner`, and a pixel is marked where all within the tolerance, 1, have the same owner.
fn assert_owned(mask: &[u8], owner: &[u8], what: &str) {
    assert_eq!(mask.len(), owner.len(), "{what}");
    for (n, (&mark, &own)) in mask.iter().zip(owner).enumerate() {
        let (x, y) = (n % SIZE.0, n / SIZE.0);
        let mut near = (y.saturating_sub(1)..(y + 2).min(SIZE.1)).flat_map(|y| {
            let row = &owner[y * SIZE.0..(y + 1) * SIZE.0];
            &row[x.saturating_sub(1)..(x + 2).min(SIZE.0)]
        });
        let inside = near.all(|&v| v == own);
        assert!(
            mark == own || mark == 0 && !inside,
            "{what}: {mark} at {x}, {y}"
        );
    }
}

/// The mask at the comparison's own resolution.
fn plain(all: &Unlike, shown: &[bool]) -> Vec<u8> {
    all.mask(
        Side::Second,
        [0, 0, SIZE.0 as u32, SIZE.1 as u32],
        300,
        shown,
        0,
    )
}

#[test]
fn on_a_ground_an_edge_belongs_to_the_file_with_the_object() {
    let files = [RECT, MOVED].map(|rect| knocked(GROUND, &[rect], OBJECT));
    let owner = alone([&[RECT], &[MOVED]]);
    for order in [[0, 1, 2], [2, 1, 0]] {
        let all = unlike(&files[0], &files[1], inks(order), IN_PLACE);
        assert_owned(&plain(&all, &[true; 3]), &owner, &format!("{order:?}"));
        let all = unlike(&files[1], &files[0], inks(order), IN_PLACE);
        let what = format!("{order:?}, the files exchanged");
        assert_owned(&plain(&all, &[true; 3]), &other(&owner), &what);
    }
}

#[test]
fn on_a_ground_a_letter_belongs_to_its_file() {
    let owner = alone([&L, &[]]);
    for (ground, order) in [
        (GROUND, [0, 1, 2, 3]),
        (GROUND, [3, 2, 1, 0]),
        (HEAVY, [0, 1, 2, 3]),
        (HEAVY, [3, 2, 1, 0]),
    ] {
        let letter = knocked(ground, &L, BLACK);
        let bare = knocked(ground, &[], BLACK);
        let what = format!("{ground:?}, {order:?}");
        let all = unlike(&letter, &bare, inks(order), IN_PLACE);
        assert_owned(&plain(&all, &[true; 4]), &owner, &what);
        let all = unlike(&bare, &letter, inks(order), IN_PLACE);
        assert_owned(&plain(&all, &[true; 4]), &other(&owner), &what);
    }
}

#[test]
fn the_shown_inks_alone_decide() {
    let files = [RECT, MOVED].map(|rect| knocked(GROUND, &[rect], OBJECT));
    let ground = other(&alone([&[RECT], &[MOVED]]));
    // Yellow last and Yellow first; of the two shown it has the greater difference.
    for (order, yellow, with_magenta) in [
        ([0, 1, 2], [false, false, true], [false, true, true]),
        ([2, 1, 0], [true, false, false], [true, true, false]),
    ] {
        let all = unlike(&files[0], &files[1], inks(order), IN_PLACE);
        for shown in [yellow, with_magenta] {
            let what = format!("{order:?}, {shown:?}");
            assert_owned(&plain(&all, &shown), &ground, &what);
        }
    }
}

#[test]
fn of_equal_differences_the_sum_decides_and_then_the_second_file_wins() {
    let of = |one: [f64; 4], other: [f64; 4]| {
        let [one, other] = [one, other].map(|tones| knocked([0.0; 4], &[RECT], tones));
        unlike(&one, &other, inks([0, 1, 2]), IN_PLACE)
    };
    let (more, less) = ([0.6, 0.0, 0.3, 0.0], [0.0, 0.6, 0.0, 0.0]);
    let owner = alone([&[RECT], &[]]);
    assert_owned(&plain(&of(more, less), &[true; 3]), &owner, "the first");
    let second = other(&owner);
    assert_owned(&plain(&of(less, more), &[true; 3]), &second, "the second");
    // Without the third ink the sums are equal too.
    for (one, two) in [(more, less), (less, more)] {
        let mask = plain(&of(one, two), &[true, true, false]);
        assert_owned(&mask, &second, "equal");
    }
}

#[test]
fn smaller_and_grown_the_edges_stay_with_their_files() {
    let files = [RECT, MOVED].map(|rect| knocked(GROUND, &[rect], OBJECT));
    let all = unlike(&files[0], &files[1], inks([0, 1, 2]), IN_PLACE);
    let exact = plain(&all, &[true; 3]);
    // At 30 ppi a cell lies in one pixel of the mask as a whole. The parts meet on the upper edge of the object.
    for (ppi, grow, meet) in [(100, 2, [101, 49]), (30, 0, [10, 14])] {
        // The second file's mark wins over the n x n pixels of the comparison in one, and then over what the marks
        // grow by.
        let n = 300 / ppi;
        let (wide, high) = (SIZE.0.div_ceil(n), SIZE.1.div_ceil(n));
        let most = |from: &[u8], width: usize, x: Range<usize>, y: Range<usize>| {
            let rows = from.chunks(width).take(y.end).skip(y.start);
            let near = rows.flat_map(|row| &row[x.start..x.end.min(width)]);
            near.copied().max().unwrap()
        };
        let pixels = || (0..high).flat_map(|y| (0..wide).map(move |x| (x, y)));
        let under = |v: usize| n * v..n * v + n;
        let small: Vec<u8> = pixels()
            .map(|(x, y)| most(&exact, SIZE.0, under(x), under(y)))
            .collect();
        let near = |v: usize| v.saturating_sub(grow)..v + grow + 1;
        let grown: Vec<u8> = pixels()
            .map(|(x, y)| most(&small, wide, near(x), near(y)))
            .collect();

        let mask = |region| all.mask(Side::Second, region, ppi as u32, &[true; 3], grow as u32);
        let (wide, high) = (wide as u32, high as u32);
        let together = mask([0, 0, wide, high]);
        assert_alike(&together, &grown, &format!("the whole, {ppi} ppi"));
        let parts = in_parts(mask, [0, meet[0], wide], [0, meet[1], high]);
        assert_alike(&parts, &together, &format!("in parts, {ppi} ppi"));
    }
}

#[test]
fn differences_over_the_bound_refuse_no_zone() {
    let files = [RECT, MOVED].map(|rect| knocked(GROUND, &[rect], OBJECT));
    let of = |mode| run(&files[0], &files[1], mode, IN_PLACE);
    let all = unlike(&files[0], &files[1], inks([0, 1, 2]), IN_PLACE);
    let (plan, _) = of(inks([0, 1, 2]));
    let empty = Unlike::new(&plan, 0).held();
    // A pair alone has nothing to disagree with.
    let alone_held = |n| unlike(&files[0], &files[1], inks([n]), IN_PLACE).held() - empty;
    let bits = empty + [0, 1, 2].map(alone_held).iter().sum::<u64>();
    assert!(bits < all.held());

    let marked = |mask: &[u8]| mask.iter().map(|&v| v.min(1)).collect::<Vec<_>>();
    let settled = plain(&all, &[true; 3]);
    let owner = alone([&[RECT], &[MOVED]]);
    for bound in [bits, (bits + all.held()) / 2] {
        let (plan, zones) = of(inks([0, 1, 2]));
        let mut some = Unlike::new(&plan, bound);
        for zone in zones {
            some.put(zone).unwrap();
            assert!(some.held() <= bound);
        }
        assert!(some.whole());
        let mask = plain(&some, &[true; 3]);
        assert_alike(&marked(&mask), &marked(&settled), "the pixels marked");
        if bound == bits {
            // Nothing is left to settle by: the last ink, Yellow, decides.
            assert_eq!(some.held(), bits);
            assert_owned(&mask, &other(&owner), "by the order");
        }
    }
}
