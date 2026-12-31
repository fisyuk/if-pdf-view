//! What a zone tells of a second page that is turned, and of the print that one page has outside the other.

mod made;

use ifpdf_view_compare::{Kept, Plan, Settings, Side, Turn, join};
use made::{Page, Plate, artwork, at, laid, page, paired, planned, sheet};

/// The least box round the samples that are not 0, of a plate `w` wide.
fn printed(plate: &[u8], w: usize) -> Option<[i64; 4]> {
    let marked = (0..).zip(plate).filter(|(_, v)| **v > 0);
    let pixel = |n: usize| {
        let (x, y) = ((n % w) as i64, (n / w) as i64);
        [x, y, x + 1, y + 1]
    };
    marked.map(|(n, _)| pixel(n)).reduce(join)
}

/// What each file has outside the other, over all zones.
fn outside(plan: &Plan, [first, second]: &[Kept; 2]) -> [Option<[i64; 4]>; 2] {
    let mut all = [None, None];
    for zone in 0..plan.zones() {
        let found = plan.job(zone, first, second).unwrap().unwrap().run();
        assert_eq!(found.failed(), None);
        for (all, one) in all.iter_mut().zip(found.outside()) {
            *all = [*all, one].into_iter().flatten().reduce(join);
        }
    }
    all
}

/// A page of one ink: its size and its marks.
type Marked<'a> = ((usize, usize), &'a [[i64; 4]]);

/// The outside of two pages, the second's corner moved by `by`.
fn outside_of([first, second]: [Marked; 2], by: [f64; 2]) -> [Option<[i64; 4]>; 2] {
    let [first, second] = [first, second].map(|((w, h), marks)| {
        let mut plate = Plate::new(w, h);
        for mark in marks {
            plate.rect(mark.map(|v| v as f64), 1.0);
        }
        page(&[("Plum", &plate)])
    });
    let usual = Settings::default();
    let (plan, kept) = planned(&first, &second, paired(&first), at(Turn::None, by), &usual);
    outside(&plan, &kept)
}

/// The same artwork on both pages, the second drawn in each turn, and a mark in an ink of its own on the second.
#[test]
fn a_turned_page_is_read_where_it_lies() {
    let (size, own, by) = ((640, 520), (500, 300), [14, -9]);
    let mark = [101, 57, 130, 75];
    let mut art = Plate::new(size.0, size.1);
    artwork(&mut art, [10.0, 10.0, 630.0, 510.0], 3);
    let blank = Plate::new(size.0, size.1);
    let mut marked = blank.clone();
    marked.rect(mark.map(|v: i64| v as f64), 1.0);
    let first = page(&[("Plum", &art), ("Teal", &blank)]);
    for turn in Turn::ALL {
        let second = Page {
            sheet: sheet(own, &["Plum", "Teal"]),
            plates: [&art, &marked]
                .map(|plate| laid(&plate.bytes(), size, own, turn, by))
                .to_vec(),
        };
        let place = at(turn, by.map(|v| v as f64));
        let usual = Settings::default();
        let (plan, [one, other]) = planned(&first, &second, paired(&first), place, &usual);
        let mut boxes = Vec::new();
        for zone in 0..plan.zones() {
            let found = plan.job(zone, &one, &other).unwrap().unwrap().run();
            assert_eq!(found.failed(), None, "{turn:?}");
            for cell in found.cells() {
                assert_eq!(cell.pair(), 1, "{turn:?}: the artwork is the same");
                boxes.push(cell.bounds());
            }
        }
        assert_eq!(boxes.into_iter().reduce(join), Some(mark), "{turn:?}");

        // On the second page's own raster the mark lies where it was drawn there.
        let [x0, y0, x1, y1] = printed(&second.plates[1], own.0).unwrap();
        let down = own.1 as i64;
        let expected = [x0, down - y1, x1, down - y0].map(|v| v as f64 * 72.0 / 300.0);
        let told = plan.on_page(Side::Second, mark);
        let near = told.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-9);
        assert!(near, "{turn:?}: {told:?}, not {expected:?}");
    }
}

#[test]
fn print_outside_the_other_page_is_told_for_its_own_file() {
    let size = (200, 200);
    // What both pages have is [60, 40, 200, 200]; print in it, and a pixel beside it, is not outside.
    let of_first = [10, 12, 30, 20];
    let of_second = [170, 180, 190, 195];
    let first = [of_first, [59, 100, 120, 120]];
    let second = [of_second, [0, 60, 60, 80]];
    let [left, top, right, bottom] = of_second;
    let moved = [left + 60, top + 40, right + 60, bottom + 40];
    let told = |first, second| outside_of([(size, first), (size, second)], [60.0, 40.0]);
    assert_eq!(told(&first, &second), [Some(of_first), Some(moved)]);
    assert_eq!(told(&first, &second[1..]), [Some(of_first), None]);
    assert_eq!(told(&first[1..], &second), [None, Some(moved)]);
}

/// A small page in the middle of a large one, both in one zone: print over it, under it, left and right of it.
#[test]
fn the_box_outside_is_round_all_parts() {
    let marks = [
        [90, 10, 100, 15],
        [100, 180, 110, 190],
        [5, 80, 12, 90],
        [170, 95, 185, 100],
    ];
    let told = |marks| outside_of([((200, 200), marks), ((60, 60), &[])], [70.0; 2]);
    for mark in &marks {
        assert_eq!(told(std::slice::from_ref(mark)), [Some(*mark), None]);
    }
    assert_eq!(told(&marks), [marks.into_iter().reduce(join), None]);
}

/// A sample of any one ink at the floor is print; samples under it are not, however many inks have one there.
#[test]
fn print_outside_begins_at_the_floor_of_an_ink() {
    let (size, spot) = ((200, 100), [150, 50, 151, 51]);
    let names = ["Plum", "Teal"];
    let second = Page {
        sheet: sheet((100, 100), &names),
        plates: vec![vec![0; 100 * 100]; 2],
    };
    for floor_percent in [1.0, 10.0] {
        let settings = Settings {
            floor_percent,
            ..Settings::default()
        };
        let told = |of_floor: fn(u8) -> [u8; 2]| {
            let mut first = Page {
                sheet: sheet(size, &names),
                plates: vec![vec![0; size.0 * size.1]; 2],
            };
            let floor = (2.55 * floor_percent).round() as u8;
            for (plate, value) in first.plates.iter_mut().zip(of_floor(floor)) {
                plate[50 * size.0 + 150] = value;
            }
            let place = at(Turn::None, [0.0; 2]);
            let (plan, kept) = planned(&first, &second, paired(&first), place, &settings);
            outside(&plan, &kept)
        };
        assert_eq!(told(|floor| [floor, 0]), [Some(spot), None]);
        assert_eq!(told(|floor| [0, floor]), [Some(spot), None]);
        assert_eq!(told(|floor| [floor - 1; 2]), [None, None]);
    }
}
