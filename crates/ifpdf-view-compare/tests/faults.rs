//! Broken input: an error, not a crash.

mod made;

use ifpdf_view_compare::{Fault, Kept, MAX_SIDE, Tile};

const LOTS: u64 = 1 << 30;

#[test]
fn a_page_that_cannot_be_kept() {
    let new = |raster, plates, bytes| Kept::new(raster, plates, bytes).err();
    assert_eq!(new((0, 10), 1, LOTS), Some(Fault::Empty));
    assert_eq!(
        new((u32::MAX, u32::MAX), 1, u64::MAX),
        Some(Fault::TooLarge)
    );
    assert_eq!(
        new((MAX_SIDE, MAX_SIDE), usize::MAX, u64::MAX),
        Some(Fault::TooLarge)
    );
    assert_eq!(new((1000, 1000), 1, 10), Some(Fault::TooLarge));
    assert_eq!(Kept::most((u32::MAX, u32::MAX), 1), None);

    let mut kept = Kept::new((300, 300), 1, LOTS).unwrap();
    let samples: Vec<u8> = (0..256 * 256).map(|n| (n % 251) as u8).collect();
    let pack = |at, plates| kept.pack(&[Tile { at, plates }]).err();
    assert_eq!(pack((2, 0), vec![&samples[..]]), Some(Fault::Tile));
    assert_eq!(
        pack((u32::MAX, u32::MAX), vec![&samples[..]]),
        Some(Fault::Tile)
    );
    assert_eq!(pack((1, 0), vec![&samples[..]]), Some(Fault::Tile));
    assert_eq!(
        pack((0, 0), vec![&samples[..], &samples[..]]),
        Some(Fault::Count)
    );

    let tile = Tile {
        at: (0, 0),
        plates: vec![&samples[..]],
    };
    let mut small = Kept::new((300, 300), 1, 1000).unwrap();
    let before = small.held();
    assert_eq!(
        small.put(kept.pack(std::slice::from_ref(&tile)).unwrap()),
        Err(Fault::TooLarge)
    );
    assert_eq!(small.held(), before);
    let other = Kept::new((301, 300), 1, LOTS).unwrap();
    assert_eq!(kept.put(other.pack(&[tile]).unwrap()), Err(Fault::Stale));
    assert_eq!(kept.read(0, [0, 0, 10, 10]), None);
    assert_eq!(kept.read(0, [0, 0, u32::MAX, 10]), None);
}

#[test]
fn a_comparison_that_cannot_be_made() {
    use ifpdf_view_compare::{InPlanes, Mode, Placement, Plan, Settings, Sheet, Turn};
    use made::{IN_PLACE, at, drawn, keep, paired, planned};

    let page = drawn(|p| _ = p.rect([0.0, 0.0, 700.0, 600.0], 1.0));
    let inks = || paired(&page);
    let usual = Settings::default();
    let of = |sheet: &Sheet, at| Plan::new(sheet, &page.sheet, inks(), at, &usual).err();
    let raster = |raster| Sheet {
        raster,
        ..page.sheet.clone()
    };
    let placed = |shift, ratio| Placement {
        turn: Turn::None,
        shift,
        ratio,
    };
    assert_eq!(of(&raster((0, 5)), IN_PLACE), Some(Fault::Empty));
    assert_eq!(
        of(&raster((u32::MAX, u32::MAX)), IN_PLACE),
        Some(Fault::TooLarge)
    );
    assert_eq!(
        of(&page.sheet, placed([f64::NAN, 0.0], 1.0)),
        Some(Fault::Value)
    );
    assert_eq!(
        of(&page.sheet, placed([f64::INFINITY, 0.0], 1.0)),
        Some(Fault::Value)
    );
    assert_eq!(
        of(&page.sheet, placed([1e300, 0.0], 1.0)),
        Some(Fault::Value)
    );
    assert_eq!(of(&page.sheet, placed([0.0; 2], 0.0)), Some(Fault::Value));
    assert_eq!(of(&page.sheet, placed([0.0; 2], 1.01)), Some(Fault::Grid));
    assert_eq!(
        of(&page.sheet, at(Turn::None, [700.0, 0.0])),
        Some(Fault::Apart)
    );
    let mut odd = page.sheet.clone();
    odd.to_page[4] = f64::NAN;
    assert_eq!(of(&odd, IN_PLACE), Some(Fault::Value));

    let plan =
        |mode, settings| Plan::new(&page.sheet, &page.sheet, mode, IN_PLACE, &settings).err();
    assert_eq!(
        plan(Mode::Color([vec![InPlanes::Shown], Vec::new()]), usual),
        Some(Fault::Count)
    );
    let Mode::Inks(pairs) = inks() else { panic!() };
    assert_eq!(
        plan(Mode::Inks([pairs.clone(), pairs].concat()), usual),
        Some(Fault::Count)
    );
    let far = Settings {
        tolerance: 3,
        ..usual
    };
    assert_eq!(plan(inks(), far), Some(Fault::Value));

    // A zone and a keep of another comparison.
    let (run, kept) = planned(&page, &page, inks(), IN_PLACE, &usual);
    let (other, others) = planned(&page, &page, inks(), IN_PLACE, &usual);
    let [first, second] = &others;
    let job = other.job(0, first, second).unwrap().unwrap();
    assert_eq!(job.run().check_plan(&run), Err(Fault::Stale));
    let [first, second] = &kept;
    assert_eq!(run.job(usize::MAX, first, second).err(), Some(Fault::Stale));
    for wrong in [
        keep(&[vec![0; 100]], (10, 10)),
        keep(
            &[page.plates[0].clone(), page.plates[0].clone()],
            (700, 600),
        ),
    ] {
        assert_eq!(run.job(0, first, &wrong).err(), Some(Fault::Stale));
        assert_eq!(run.check_kept(first, &wrong), Err(Fault::Stale));
    }
}

#[test]
fn a_page_that_cannot_be_placed() {
    use ifpdf_view_compare::{ByTrim, by_picture};
    use made::{Shown, sheet};

    let samples = vec![0; 300 * 300];
    let of = |size, order: &[usize]| {
        let (w, h) = size;
        let plate = &samples[..w * h];
        Shown::new(&sheet(size, &["Ink", "Other"]), 300, order, &[plate, plate])
    };
    let page = of((300, 300), &[0]);
    let two = of((300, 300), &[0, 1]);
    let mut other = of((300, 300), &[0]);
    other.kept = of((300, 200), &[0]).kept;
    for (second, ratio, fault) in [
        (&two, 1.0, Fault::Count),
        (&other, 1.0, Fault::Stale),
        (&page, f64::NAN, Fault::Value),
    ] {
        let found = by_picture(&ByTrim::No, ratio, page.page(), second.page(), &|| false);
        assert_eq!(found, Err(fault));
    }
}
