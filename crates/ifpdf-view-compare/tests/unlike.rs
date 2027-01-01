//! The mask of the pixels that differ, over either page.

mod made;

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
    let both: Vec<u8> = stroke.iter().zip(&dot).map(|(a, b)| *a.max(b)).collect();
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
            let mut parts = Vec::new();
            for down in rows.windows(2) {
                let [left, right] =
                    [0, 1].map(|n| mask([columns[n], down[0], columns[n + 1], down[1]]));
                let lines = left.chunks((columns[1] - columns[0]) as usize);
                for (a, b) in lines.zip(right.chunks((columns[2] - columns[1]) as usize)) {
                    parts.extend([a, b].concat());
                }
            }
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
