//! What a caller gives and reads: the zones still to be run, the two pages to be placed, the cells of a zone.

mod made;

use ifpdf_view_compare::{CELL, Kept, Settings, TILE, Turn, Want, by_picture, by_trim};
use ifpdf_view_compare::{find_place, join};
use made::{IN_PLACE, Plate, Shown, artwork, laid, page, paired, planned, sheet};

#[test]
fn the_zones_not_taken_are_kept_and_the_others_let_go() {
    let plate = Plate::new(5 * TILE as usize, TILE as usize);
    let flat = page(&[("Plum", &plate)]);
    let (plan, [first, mut second]) =
        planned(&flat, &flat, paired(&flat), IN_PLACE, &Settings::default());
    let last = plan.zones() - 1;
    let there = |zone, second: &Kept| plan.job(zone, &first, second).unwrap().is_some();
    assert!(there(0, &second) && there(last, &second));

    // A zone that is not there is refused, and nothing is let go.
    let held = second.held();
    assert!(plan.release([0, plan.zones()], &mut second).is_err());
    assert_eq!(second.held(), held);

    plan.release(std::iter::once(0), &mut second).unwrap();
    assert!(there(0, &second) && !there(last, &second));
    assert!(second.held() < held);
    plan.release([], &mut second).unwrap();
    assert!(!there(0, &second));
}

#[test]
fn the_cells_of_a_zone_lie_where_the_pages_differ() {
    // A solid in the second ink of the second page alone, across cells and zones.
    let drawn = [251, 242, 270, 277];
    let blank = Plate::new(700, 600);
    let mut solid = Plate::new(700, 600);
    solid.rect(drawn.map(|v: i64| v as f64), 1.0);
    let same = page(&[("Plum", &blank), ("Teal", &blank)]);
    let other = page(&[("Plum", &blank), ("Teal", &solid)]);
    let (plan, [first, second]) =
        planned(&same, &other, paired(&same), IN_PLACE, &Settings::default());
    let mut cells = Vec::new();
    for zone in 0..plan.zones() {
        let found = plan.job(zone, &first, &second).unwrap().unwrap().run();
        assert_eq!((found.zone(), found.failed()), (zone, None));
        assert_eq!(found.check_plan(&plan), Ok(()));
        cells.extend(found.into_cells());
    }
    for cell in &cells {
        let [x0, y0, x1, y1] = cell.bounds();
        let at = (i64::from(cell.at() >> 16), i64::from(cell.at() & 0xffff));
        assert_eq!((y0 / CELL, x0 / CELL), at);
        assert_eq!(join(cell.bounds(), drawn), drawn, "{x0} {y0} {x1} {y1}");
        assert_eq!(cell.pair(), 1);
        let (less, more) = (cell.less(), cell.more());
        assert_eq!((less.count(), u32::from(more.count())), (0, cell.count()));
        assert_eq!(more.strength(), cell.strength());
        assert_eq!((more.before(), more.after()), (0, 255));
    }
    let all = cells.iter().map(|cell| cell.bounds()).reduce(join);
    assert_eq!(all, Some(drawn));
}

#[test]
fn the_two_pages_are_placed_in_their_order() {
    let size = (700, 600);
    let mut plate = Plate::new(size.0, size.1);
    artwork(&mut plate, [60.0, 60.0, 640.0, 540.0], 3);
    let plate = plate.bytes();
    let moved = laid(&plate, size, size, Turn::None, [14, -9]);
    let sheets = [sheet(size, &["Ink"]), sheet(size, &["Ink"])];
    let [one, other] = [(&sheets[0], &plate), (&sheets[1], &moved)].map(|(s, p)| Shown::one(s, p));
    let trims = by_trim(&sheets[0], &sheets[1], 1.0);
    let by_two = by_picture(&trims, 1.0, one.page(), other.page(), &|| false);
    let found = find_place(
        &Want::Picture,
        &sheets,
        [one.page(), other.page()],
        None,
        &|| false,
    );
    let (by_two, found) = (by_two.unwrap().unwrap(), found.unwrap().unwrap());
    assert_eq!(
        (found.placement, found.trust),
        (by_two.placement, by_two.trust)
    );
    assert_ne!(found.placement, IN_PLACE);
}
