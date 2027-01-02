



use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use ifpdf_view_document::Tilt;
use ifpdf_view_document::testing::{
    SEAMLESS_PAGE, SEAMLESS_QUARTERS, SEAMLESS_STEP, SEAMLESS_TRIM, SEAMLESS_WEAK, seamless_pdf,
};
use ifpdf_view_drawing::{
    EngineRender, GROUND_PIXELS, PageBoxes, Region, TileCache, TileStore, ViewImage, tile_cells,
};
use ifpdf_view_qc::Apart;
use serde_json::json;

use super::breaks::settle;
use super::inks::points;
use super::over::{colors, pick, shown};
use super::{Bench, Folder, STUB_BOXES, Stub, pdf, shown as stub_box};
use crate::arrangement::OwnFrame;
use crate::session::Kind;
use crate::view::Need;
use crate::{
    Arrangement, BREAK, Content, Error, FLEXO, MISREGISTRATION, OWN_FRAMES, RepeatBox, Zoom,
};

const PAPER: [u8; 3] = [255; 3];

/// How far the copies overlap on each axis: the frame's side less the step.
fn overlap(repeat: &ifpdf_view_drawing::Repeat) -> [f64; 2] {
    let [left, top, right, bottom] = repeat.frame;
    let [x, y] = repeat.step;
    [right - left - x, bottom - top - y]
}
/// The frame's edges cut the pixels here: a solid shows light at them, and "Out" shows through.
const PPI: u32 = 410;

/// `seamless_pdf()` in a window of `width` × `height` under 2 × 2.
fn seamless(name: &str, [width, height]: [f64; 2]) -> (Bench, Folder) {
    let folder = Folder::new(name);
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    points(&mut bench);
    bench.run("view.smoothing.set", json!({ "mode": "2x2" }));
    bench.session.set_area(bench.window, width, height, 1.0);
    bench.open(&folder.file("seamless.pdf", &seamless_pdf()));
    settle(&mut bench);
    (bench, folder)
}

/// The window at `ppi`, its middle on `at`, mm from the page's top left.
fn look(bench: &mut Bench, at: [f32; 2], ppi: u32) {
    let scale = f64::from(ppi) / 72.0;
    bench.run("view.zoom.set", json!({ "scale": scale }));
    let point = at.map(|mm| f64::from(mm) / 25.4 * 72.0);
    let [x, y] = bench.view().area_point(point).expect("a page");
    let [middle, level] = bench.view().center();
    let by = [middle - x, level - y];
    bench.run("view.pan", json!({ "dx": by[0], "dy": by[1] }));
    settle(bench);
    assert_eq!(bench.view().ppi(), ppi);
}

/// The middle of the trim box, mm.
fn middle() -> [f32; 2] {
    let [left, top, right, bottom] = SEAMLESS_TRIM;
    [(left + right) / 2.0, (top + bottom) / 2.0]
}

/// One ink alone in black.
fn alone(bench: &mut Bench, ink: &str) -> Arc<ViewImage> {
    bench.run("ink.alone", json!({ "ink": ink }));
    bench.run("ink.black", json!({ "on": true }));
    settle(bench);
    shown(bench)
}

/// What of the image shown the window shows, the image of the window's ppi.
fn in_sight(bench: &Bench) -> Region {
    let image = shown(bench);
    let view = bench.view();
    assert_eq!(image.ppi, view.ppi());
    let field = view.field(image.sheet, image.ppi);
    let visible = view.visible(&field, image.ppi).expect("the stage in sight");
    assert!(crate::view::contains(image.region, visible));
    visible
}

/// Where a place of the page in mm stands in an image, in pixels: the page stands on the sheet's
/// bottom row.
fn on(image: &ViewImage, [x, y]: [f32; 2]) -> [f64; 2] {
    let per = f64::from(image.ppi) / 25.4;
    let from_top = f64::from(image.sheet.1) - f64::from(SEAMLESS_PAGE[1] - y) * per;
    let [left, top] = image.corner.map(|side| side as f64);
    [f64::from(x) * per - left, from_top - top]
}

/// The color of the pixel under a place.
fn color_at(image: &ViewImage, at: [f32; 2]) -> [u8; 3] {
    let [x, y] = on(image, at).map(|at| at.floor() as u32);
    let one = Region {
        x,
        y,
        width: 1,
        height: 1,
    };
    colors(image, one)[0]
}




#[test]
fn the_artwork_meets_itself() {
    let (mut bench, _folder) = seamless("142-t-y2a", [1100.0, 760.0]);
    bench.run("repeat.on", json!({ "on": true }));
    // On, the frame is whole in the window, with a quarter of its neighbors at least.
    let [left, top, right, bottom] = SEAMLESS_TRIM.map(|mm| f64::from(mm) / 25.4 * 72.0);
    let (wide, high) = (right - left, bottom - top);
    let [x, y] = bench.view().page_point([0.0, 0.0]).expect("a page");
    let [x1, y1] = bench.view().page_point([1100.0, 760.0]).expect("a page");
    assert_eq!(bench.view().zoom(), Zoom::Fit);
    for (seen, side) in [
        (left - x, wide),
        (x1 - right, wide),
        (top - y, high),
        (y1 - bottom, high),
    ] {
        assert!(seen >= side / 4.0 - 1e-3, "{seen} of {side}");
    }

    look(&mut bench, middle(), PPI);
    let cyan = alone(&mut bench, "Cyan");
    let all = in_sight(&bench);
    let full = color_at(&cyan, middle());
    assert_ne!(full, PAPER);
    let light = colors(&cyan, all)
        .iter()
        .filter(|one| **one != full)
        .count();
    let out = alone(&mut bench, "Out");
    let seen = colors(&out, all)
        .iter()
        .filter(|one| **one != PAPER)
        .count();
    assert_eq!(
        (light, seen),
        (0, 0),
        "pixels of the solid that are not full, and of what lies outside the frame"
    );

    // Of the four copies that meet at a corner the one down and to the right of it has its top left
    // corner there, and so on round.
    let ways = [[1.0, 1.0], [-1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]];
    let [left, top, right, bottom] = SEAMLESS_TRIM;
    for (ink, own) in SEAMLESS_QUARTERS.iter().zip(ways) {
        let image = alone(&mut bench, ink);
        for [x, y] in [[left, top], [right, top], [left, bottom], [right, bottom]] {
            for way in ways {
                let at = |far: f32| {
                    let far = far / 2f32.sqrt();
                    color_at(&image, [x + way[0] * far, y + way[1] * far]) != PAPER
                };
                assert_eq!(at(1.2), way == own, "{ink} at {x}, {y} towards {way:?}");
                assert!(!at(1.8), "{ink} past its radius at {x}, {y}");
            }
        }
    }

    let image = alone(&mut bench, "Step");
    let [_, above, ..] = SEAMLESS_STEP[0];
    let first = |x: f32| {
        let [column, row] = on(&image, [x, above - 2.0]).map(|at| at.floor() as u32);
        let down = Region {
            x: column,
            y: row,
            width: 1,
            height: 100,
        };
        let inked = colors(&image, down).iter().position(|one| *one != PAPER);
        inked.expect("the bar") as i32
    };
    for seam in [left, right] {
        let step = first(seam - 1.0) - first(seam + 1.0);
        assert!((step - 16).abs() <= 1, "a step of {step} pixels at {seam}");
    }
}


#[test]
fn a_copy_looks_as_the_artwork_does() {
    let (mut bench, _folder) = seamless("142-t-y2b", [1000.0, 680.0]);
    for tool in [BREAK, FLEXO] {
        let weak = |image: &ViewImage| {
            let [left, top, right, bottom] = SEAMLESS_WEAK;
            color_at(image, [(left + right) / 2.0, (top + bottom) / 2.0])
        };
        look(&mut bench, middle(), PPI);
        let plain = weak(&shown(&bench));
        bench.run("check.pick", pick(tool, true));
        settle(&mut bench);
        let one = shown(&bench);
        assert_ne!(weak(&one), plain, "{tool} has something to show");
        bench.run("repeat.on", json!({ "on": true }));
        look(&mut bench, middle(), PPI);
        let copies = shown(&bench);
        // The pixels wholly inside the frame, less the outermost.
        let [left, top, right, bottom] = SEAMLESS_TRIM;
        let inner = |image: &ViewImage| {
            let [x, y] = on(image, [left, top]).map(|at| at.ceil() as u32 + 1);
            let [x1, y1] = on(image, [right, bottom]).map(|at| at.floor() as u32 - 1);
            Region {
                x,
                y,
                width: x1 - x,
                height: y1 - y,
            }
        };
        let (of, from) = (inner(&copies), inner(&one));
        assert_eq!((of.width, of.height), (from.width, from.height));
        assert!(colors(&copies, of) == colors(&one, from), "{tool}");
        bench.run("repeat.on", json!({ "on": false }));
        bench.run("check.pick", pick(tool, false));
        settle(&mut bench);
    }
}



#[test]
fn a_shift_opens_no_strip() {
    const FINE: u32 = 820;
    let (mut bench, _folder) = seamless("142-t-y2c", [480.0, 320.0]);
    let document = ifpdf_view_document::sha256(&seamless_pdf());
    // Only an ink that goes right reads past the left end.
    let goes_right = |seed: &u32| {
        let apart = Apart {
            microns: 2000,
            document,
            seed: *seed,
            tilt: Tilt::NONE,
        };
        apart.offset("Cyan", FINE)[0] > 0
    };
    let seed = (0..20).find(goes_right).expect("one way of twenty");
    bench.run("ink.alone", json!({ "ink": "Cyan" }));
    bench.run("ink.visible", json!({ "ink": "Yellow", "on": true }));
    bench.run("repeat.on", json!({ "on": true }));
    // Where four copies meet.
    let [left, top, ..] = SEAMLESS_TRIM;
    look(&mut bench, [left, top], PPI);
    let full = color_at(&shown(&bench), [left + 2.0, top + 2.0]);
    bench.run("misregistration.apart", json!({ "apart": 2 }));
    bench.run("misregistration.again", json!({ "seed": seed }));
    bench.run("check.pick", pick(MISREGISTRATION, true));
    settle(&mut bench);
    let part = |bench: &Bench| {
        let of = colors(&shown(bench), in_sight(bench));
        of.iter().filter(|one| **one != full).count()
    };
    assert_eq!(part(&bench), 0, "pixels without both inks at the corner");
    look(&mut bench, middle(), FINE);
    bench.run("view.pan", json!({ "dx": 1e6, "dy": 0 }));
    settle(&mut bench);
    assert_eq!(in_sight(&bench).x, 0, "the stage's left end");
    assert_eq!(part(&bench), 0, "pixels without both inks at the end");
}

/// another box and back, an own frame and File's Box, a page with no trim
/// box, and off: the picture, the zoom and the place of before. At a fixed zoom another page comes with the corner where four
/// copies meet in the window's middle, and off on another page than it went on gives Fit.
///
#[test]
fn the_frame_goes_and_comes_back() {
    let (mut bench, _folder) = seamless("142-t-y2d", [700.0, 480.0]);
    look(&mut bench, [30.0, 20.0], 300);
    let place = |bench: &Bench| {
        let view = bench.view();
        (view.page(), view.zoom(), view.scale(), view.origin())
    };
    let (stood, before) = (place(&bench), shown(&bench));
    bench.run("repeat.on", json!({}));
    settle(&mut bench);
    let first = shown(&bench);
    // An own frame, the trim box less 1 mm, then File's Box.
    let mm = 72.0 / 25.4;
    let height = f64::from(SEAMLESS_PAGE[1]) * mm;
    let [l, t, r, b] = SEAMLESS_TRIM.map(|side| f64::from(side) * mm);
    let own = [l + mm, t + mm, r - mm, b - mm];
    let rect = json!({ "page": 1, "left": own[0], "bottom": height - own[3], "right": own[2],
        "top": height - own[1] });
    bench.run("repeat.own", json!({ "rect": rect }));
    settle(&mut bench);
    let shown_frame = |bench: &Bench| {
        let treatment = bench.view().shown_treatment.clone();
        treatment
            .and_then(|treatment| treatment.repeat.clone())
            .map(|repeat| repeat.frame)
    };
    let frame = shown_frame(&bench).expect("a picture of the repeat");
    // The engine's page height is an f32's: the rows come back within 1e-5 pt.
    let near = frame
        .iter()
        .zip(own)
        .all(|(is, should)| (is - should).abs() < 1e-4);
    assert!(
        near,
        "the picture's frame is the own one: {frame:?}, {own:?}"
    );
    assert!(*shown(&bench) != *first, "the own frame's picture");
    let status = Content::Label(bench.session.repeat_status(bench.window).expect("a status"));
    let says = crate::panels::lines(bench.registrar.text_tables(), &status).concat();
    assert_eq!(says, "Simulate Seamless Print: by own frame");
    bench.run("repeat.by", json!({ "frame": "trim" }));
    settle(&mut bench);
    assert!(*shown(&bench) == *first, "File's Box: the first picture");
    bench.run("repeat.by", json!({ "frame": "media" }));
    settle(&mut bench);
    let sides = SEAMLESS_PAGE.map(|mm| f64::from(mm) / 25.4 * 72.0);
    let whole = |bench: &Bench| {
        let [left, top, right, bottom] = bench.view().stage().expect("a stage");
        let [width, height] = sides;
        let of = [
            (left, -width),
            (top, -height),
            (right, 2.0 * width),
            (bottom, 2.0 * height),
        ];
        of.iter().all(|(is, should)| (is - should).abs() < 1e-3)
    };
    assert!(whole(&bench), "the sheet's copies");
    assert!(*shown(&bench) != *first);
    bench.run("repeat.by", json!({ "frame": "trim" }));
    settle(&mut bench);
    assert!(*shown(&bench) == *first, "the first picture again");
    assert!(!whole(&bench));
    bench.run("view.page.next", json!({}));
    settle(&mut bench);
    assert!(whole(&bench), "page 2 has no trim box");
    assert!(shown(&bench).region.width > 0 && bench.view().page() == 2);
    bench.run("view.page.previous", json!({}));
    bench.run("repeat.on", json!({}));
    settle(&mut bench);
    let (now, stood) = (place(&bench), stood);
    assert_eq!((now.0, now.1, now.2), (stood.0, stood.1, stood.2));
    let off = [now.3[0] - stood.3[0], now.3[1] - stood.3[1]];
    assert!(off.iter().all(|by| by.abs() < 1e-6), "{now:?}, {stood:?}");
    assert!(*shown(&bench) == *before, "the picture of before");

    bench.run("repeat.on", json!({}));
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.run("view.page.next", json!({}));
    settle(&mut bench);
    let view = bench.view();
    let in_the_middle = view.page_point(view.center()).expect("a page");
    let [left, top, ..] = view.frame().expect("a frame");
    for (is, should) in in_the_middle.into_iter().zip([left, top]) {
        assert!((is - should).abs() < 1e-6, "{in_the_middle:?}");
    }
    bench.run("repeat.on", json!({}));
    assert_eq!((bench.view().page(), bench.view().zoom()), (2, Zoom::Fit));
}

/// Simulate Seamless Print switched off while in use: the frame goes with the sides it
/// gave the pointer, and the zoom, the place and the picture of before come back, as by
/// `repeat.on`, which is refused by then; on again, the window repeats nothing by itself.
#[test]
fn an_extension_off_ends_the_repeat() {
    let (mut bench, _folder) = seamless("182-seamless-off", [700.0, 480.0]);
    points(&mut bench);
    look(&mut bench, [30.0, 20.0], 300);
    settle(&mut bench);
    let w = bench.window;
    let place = |bench: &Bench| {
        let view = bench.view();
        (view.page(), view.zoom(), view.scale(), view.origin())
    };
    let (stood, before) = (place(&bench), shown(&bench));
    bench.run("repeat.on", json!({ "on": true }));
    bench.run("repeat.by", json!({ "frame": "custom" }));
    settle(&mut bench);
    let effect = bench.session.repeat_effect(bench.view()).expect("a page");
    let [left, top, _, bottom] = effect.repeat.frame;
    let side = (bench.view().area_point([left, f64::midpoint(top, bottom)])).expect("in sight");
    assert!(bench.session.side_at(w, side).is_some(), "a side to take");

    let switch = |on: bool| json!({ "id": "view.seamless", "on": on });
    bench.run("app.extension", switch(false));
    assert!(!bench.view().repeats());
    settle(&mut bench);
    assert_eq!(bench.session.side_at(w, side), None);
    assert!(!bench.session.side_press(w, side), "the tool's press");
    let now = place(&bench);
    assert_eq!((now.0, now.1, now.2), (stood.0, stood.1, stood.2));
    let off = [now.3[0] - stood.3[0], now.3[1] - stood.3[1]];
    assert!(off.iter().all(|by| by.abs() < 1e-6), "{now:?}, {stood:?}");
    assert!(*shown(&bench) == *before, "the picture of before");
    let refused = bench.try_run("repeat.on", json!({})).unwrap_err();
    assert_eq!(refused.code, "extension.off");
    bench.run("app.extension", switch(true));
    assert!(!bench.view().repeats(), "on again");
}

/// The gated stub's page of `page` mm with a trim box of `trim` mm in a window of `area`, one
/// engine call for all a part misses, opened at Fit to Window and drained. No wait for a rest: what
/// is asked hangs on the clock nowhere.
fn boxed(
    name: &str,
    page: [f32; 2],
    trim: [f32; 4],
    [wide, high]: [f64; 2],
) -> (Bench, Arc<Stub>, Folder) {
    let point = |mm: f32| f64::from(mm) / 25.4 * 72.0;
    let [width, height] = page.map(point);
    let whole = [0.0, 0.0, width, height];
    let folder = Folder::new(name);
    let stub = Stub::known(Stub {
        boxes: PageBoxes {
            media: stub_box(true, whole),
            crop: stub_box(false, whole),
            bleed: stub_box(false, whole),
            trim: stub_box(true, trim.map(point)),
            shown: stub_box(false, whole).rect,
            device: [1.0, 0.0, 0.0, -1.0, 0.0, height],
            ..STUB_BOXES
        },
        ..Arc::into_inner(Stub::new([width, height], true)).unwrap()
    });
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_rest(Duration::ZERO);
    bench.session.set_area(bench.window, wide, high, 1.0);
    bench.open(&folder.file("a.pdf", &pdf(&[[595, 842]])));
    let w = bench.window;
    bench.poll_until(|s| s.view(w).and_then(|v| v.document()).is_some());
    bench.drain(&stub);
    (bench, stub, folder)
}

/// The window's middle moved to `by` pixels from the point `at` of the page, at 4608 ppi.
fn stand(bench: &mut Bench, at: [f64; 2], by: [f64; 2]) {
    bench.run("view.zoom.set", json!({ "scale": DEEP / 72 }));
    let [x, y] = bench.view().area_point(at).expect("a page");
    let [middle, level] = bench.view().center();
    let to = [middle - by[0] - x, level - by[1] - y];
    bench.run("view.pan", json!({ "dx": to[0], "dy": to[1] }));
    assert_eq!(bench.view().ppi(), DEEP);
}

const DEEP: u32 = 4608;
const WINDOW: [f64; 2] = [1600.0, 1000.0];

/// The top left corner of the trim box in the view's points.
fn corner() -> [f64; 2] {
    let [left, top, ..] = SEAMLESS_TRIM.map(|mm| f64::from(mm) / 25.4 * 72.0);
    [left, top]
}

/// What the window asks now.
fn need(bench: &Bench) -> Need {
    let view = bench.view();
    let held = view.held.as_ref().map(|held| &held.need);
    (view.in_flight.as_ref().or(held)).expect("a need").clone()
}

/// What of the stub's page the window shows now, whatever was asked last, and the raster it is of.
fn sight(bench: &Bench) -> (Region, (u32, u32)) {
    let view = bench.view();
    let ppi = view.ppi();
    let sides = view.page_size().expect("a page");
    let [width, height] = sides.map(|side| (side * f64::from(ppi) / 72.0).ceil() as u32);
    let field = view.field((width, height), ppi);
    let visible = view.visible(&field, ppi).expect("the stage in sight");
    (visible, field.raster)
}

/// The stub's calls from `from` on at `ppi` and k 1: the cells of each one's box.
fn boxes_of(stub: &Stub, from: usize, ppi: u32, sheet: (u32, u32)) -> Vec<Vec<(u32, u32)>> {
    (from..stub.calls())
        .filter(|index| stub.call(*index).1 == ppi && stub.max_k(*index) == 1)
        .map(|index| tile_cells(stub.call(index).2, sheet).unwrap())
        .collect()
}

/// over a corner, where a view reads four places of the page far apart, the cell in the
/// window's middle comes first, each place is a call of its own, and no call asks what lies between.
#[test]
fn a_corner_is_four_calls() {
    let (mut bench, stub, _folder) = boxed("142-t-y3a", SEAMLESS_PAGE, SEAMLESS_TRIM, WINDOW);
    bench.run("repeat.on", json!({ "on": true }));
    bench.drain(&stub);
    let from = stub.calls();
    stand(&mut bench, corner(), [0.0, 0.0]);
    // The calls held one by one, to the end of the quick pass.
    let mut index = from;
    let w = bench.window;
    loop {
        bench.poll_until(|session| stub.calls() > index || !session.busy());
        if stub.calls() == index || stub.max_k(index) > 1 {
            break;
        }
        bench.release(&stub, index);
        index += 1;
    }
    let need = need(&bench);
    let cells: HashSet<(u32, u32)> = need.cells().into_iter().collect();
    let quick = boxes_of(&stub, from, DEEP, need.field.sheet);
    let visible = need.visible;
    let pixel = Region {
        x: visible.x + visible.width / 2,
        y: visible.y + visible.height / 2,
        width: 1,
        height: 1,
    };
    let middle = need.field.cells(pixel, 0)[0];
    assert!(quick[0].contains(&middle), "{middle:?} in {:?}", quick[0]);
    assert_eq!(quick.len(), 4, "{quick:?}");
    for asked in &quick {
        assert!(asked.iter().all(|cell| cells.contains(cell)), "{asked:?}");
    }
    bench.drain(&stub);
    let held = bench.view().held.as_ref().expect("the need held");
    assert_eq!((held.tiles.len(), cells.len()), (120, 120));
    assert!(bench.session.covered(w));
}

/// a drag over a corner asks as often as one over the middle of a larger page, and nothing of
/// the window stays without a picture on the way.
#[test]
fn a_drag_over_a_corner_lags_nowhere() {
    // A need's sides go by the margin alone, so a small window asks as often.
    let window = [480.0, 320.0];
    let (mut bench, stub, _folder) = boxed("142-t-y3b", SEAMLESS_PAGE, SEAMLESS_TRIM, window);
    bench.session.set_rough(false);
    bench.run("repeat.on", json!({ "on": true }));
    bench.drain(&stub);
    let from = stub.calls();
    stand(&mut bench, corner(), [-2000.0, -1700.0]);
    bench.drain(&stub);
    let (start, _) = sight(&bench);
    let page = [500.0, 400.0];
    let (mut plain, other, _other) =
        boxed("142-t-y3b-plain", page, [1.0, 1.0, 499.0, 399.0], window);
    plain.session.set_rough(false);
    stand(
        &mut plain,
        page.map(|mm| f64::from(mm) / 25.4 * 36.0),
        [0.0, 0.0],
    );
    // To the same phase on the grid the needs' sides stand on, before anything is asked there.
    let (at, _) = sight(&plain);
    let phase = |to: u32, from: u32| -f64::from((to % 256 + 256 - from % 256) % 256);
    let by = [phase(start.x, at.x), phase(start.y, at.y)];
    plain.run("view.pan", json!({ "dx": by[0], "dy": by[1] }));
    let (at, _) = sight(&plain);
    assert_eq!((at.x % 256, at.y % 256), (start.x % 256, start.y % 256));
    plain.drain(&other);

    let mut asked = [Vec::new(), Vec::new()];
    for step in 0..100 {
        for ((bench, stub), asked) in [(&mut bench, &stub), (&mut plain, &other)]
            .into_iter()
            .zip(&mut asked)
        {
            let before = need(bench).region;
            bench.run("view.pan", json!({ "dx": -24, "dy": -24 }));
            bench.session.poll(&bench.jobs);
            assert!(bench.session.covered(bench.window), "step {step}");
            if need(bench).region != before {
                asked.push(step);
            }
            bench.drain(stub);
        }
    }
    let [seam, page] = &asked;
    assert_eq!(seam, page, "the steps that ask");
    assert_eq!(1 + seam.len(), 7, "needs, with the one the drag begins in");
    let calls = boxes_of(&stub, from, DEEP, need(&bench).field.sheet).len();
    assert!((7..=19).contains(&calls), "{calls} calls");
}

/// at Fit to Window every cell of the frame is in memory once the window is sharp, so a drag
/// to the stage's ends starts no plates job.
#[test]
fn a_drag_at_fit_asks_nothing() {
    let (mut bench, stub, _folder) = boxed("142-t-y3c", SEAMLESS_PAGE, SEAMLESS_TRIM, WINDOW);
    bench.run("repeat.on", json!({ "on": true }));
    bench.drain(&stub);
    assert_eq!(bench.view().zoom(), Zoom::Fit);
    let calls = stub.calls();
    let mut reached = HashSet::new();
    for (way, steps) in [(-1.0, 8), (1.0, 16), (-1.0, 8)] {
        for step in 0..steps {
            bench.run("view.pan", json!({ "dx": way * 100.0, "dy": way * 70.0 }));
            bench.session.poll(&bench.jobs);
            let running = bench
                .session
                .running
                .iter()
                .any(|job| job.kind == Kind::Plates);
            assert!(!running, "a plates job at step {step} of {way}");
            bench.drain(&stub);
            let (seen, raster) = sight(&bench);
            reached.insert((seen.x == 0, seen.x + seen.width == raster.0));
        }
    }
    assert_eq!(stub.calls(), calls);
    assert!(reached.contains(&(true, false)) && reached.contains(&(false, true)));
}

/// at rest over a side seam the ring goes round both parts in sight, on the frame alone.
#[test]
fn the_ring_lies_on_both_sides_of_a_seam() {
    let (mut bench, stub, folder) = boxed("142-t-y3d", SEAMLESS_PAGE, SEAMLESS_TRIM, WINDOW);
    let store = TileStore::open(&folder.0.join("tiles"), 1 << 30).unwrap();
    (bench.session).set_tile_cache(TileCache::new(1 << 30, Some(store)));
    bench.session.set_around(crate::Around::Off);
    bench.run("repeat.on", json!({ "on": true }));
    let [left, top] = corner();
    stand(&mut bench, [left, top + 56.0], [0.0, 0.0]);
    bench.drain(&stub);
    let need = need(&bench);
    let parts = need.field.parts(need.visible, 0);
    assert_eq!(parts.len(), 2, "{parts:?}");
    let from = stub.calls();
    bench.session.set_around(crate::Around::One);
    bench.drain(&stub);
    let ring = boxes_of(&stub, from, DEEP, need.field.sheet);
    let frame: HashSet<(u32, u32)> =
        (need.field.cells(need.field.whole(), 0).into_iter()).collect();
    let middle = need.field.shown().x / 256 + need.field.shown().width / 512;
    let mut sides = [0, 0];
    for asked in &ring {
        assert!(asked.iter().all(|cell| frame.contains(cell)), "{asked:?}");
        let left = asked.iter().filter(|(column, _)| *column < middle).count();
        assert!(left == 0 || left == asked.len(), "two parts: {asked:?}");
        sides[usize::from(left == 0)] += 1;
    }
    assert!(sides.iter().all(|calls| *calls > 0), "{sides:?}");
}

/// the ground of a small label on a large sheet is as sharp as its three by three frames
/// allow, one call for the cells the frame touches.
#[test]
fn the_ground_is_the_labels() {
    let (mut bench, stub, _folder) = boxed(
        "142-t-y3e",
        [1000.0, 700.0],
        [470.0, 330.0, 530.0, 370.0],
        WINDOW,
    );
    let from = stub.calls();
    bench.run("repeat.on", json!({ "on": true }));
    bench.drain(&stub);
    let ground = bench.view().ground.held.as_ref().expect("a ground");
    assert_eq!(ground.ppi, 176);
    let asked = boxes_of(&stub, from, 176, ground.field.sheet);
    let cells = ground.field.cells(ground.field.whole(), 0);
    assert_eq!(asked, [cells]);
}

/// on, off and on again: the ground is of its own stage each time, and within its bound.
#[test]
fn the_ground_is_of_its_stage() {
    let (mut bench, stub, _folder) = boxed("142-t-y3f", SEAMLESS_PAGE, SEAMLESS_TRIM, WINDOW);
    for on in [true, false, true] {
        bench.run("repeat.on", json!({ "on": on }));
        for drained in [false, true] {
            bench.session.poll(&bench.jobs);
            let view = bench.view();
            for image in view.ground.image.iter().chain(view.whole_page_image()) {
                let field = view.field(image.sheet, image.ppi);
                let of = (field.raster, field.corner);
                assert_eq!((image.raster, image.corner), of, "{on}, {drained}");
            }
            let pixels = |image: &ViewImage| u64::from(image.raster.0) * u64::from(image.raster.1);
            let ground = view.ground.image.as_deref().map(pixels);
            assert!(ground.is_none_or(|pixels| pixels <= GROUND_PIXELS));
            assert!(!(on && drained) || ground.is_some());
            bench.drain(&stub);
        }
    }
}

/// the frame in effect: the box chosen where it can be used, else the trim box, the crop box,
/// the media box, else the page; the choice itself stays.
#[test]
fn the_box_in_effect() {
    use RepeatBox::{Bleed, Crop, Media, Trim};
    let (mut bench, stub, _folder) =
        boxed("142-t-y4a", SEAMLESS_PAGE, SEAMLESS_TRIM, [480.0, 320.0]);
    let w = bench.window;
    let sides = bench.view().page_size().expect("a page");
    let page = [0.0, 0.0, sides[0], sides[1]];
    let within = |by: f64| [by, by, sides[0] - by, sides[1] - by];
    let tenth = 0.1 / 25.4 * 72.0;
    let least = 1.0 / 25.4 * 72.0;
    let file = bench.view().boxes.clone().expect("read").expect("boxes");
    let of = |trim: Option<[f64; 4]>, bleed: Option<[f64; 4]>| PageBoxes {
        trim: stub_box(trim.is_some(), trim.unwrap_or(page)),
        bleed: stub_box(bleed.is_some(), bleed.unwrap_or(page)),
        ..file
    };
    let past = |by: f64| [10.0, 10.0, sides[0] + by, 50.0];
    let narrow = |side: f64| [10.0, 10.0, 10.0 + side, 50.0];
    let cropped = |trim: Option<[f64; 4]>| PageBoxes {
        crop: stub_box(true, page),
        ..of(trim, None)
    };
    let (trim, bleed) = (within(20.0), within(10.0));
    for (what, boxes, by, box_in_effect, frame) in [
        ("there", of(Some(trim), Some(bleed)), Trim, Trim, trim),
        ("chosen", of(Some(trim), Some(bleed)), Bleed, Bleed, bleed),
        (
            "absent, the trim box",
            of(Some(trim), None),
            Bleed,
            Trim,
            trim,
        ),
        ("absent, the crop box", cropped(None), Trim, Crop, page),
        ("absent, the media box", of(None, None), Trim, Media, page),
        (
            "past the crop box",
            of(Some(past(tenth * 1.1)), None),
            Trim,
            Media,
            page,
        ),
        (
            "past it by 0.1 mm",
            of(Some(past(tenth * 0.9)), None),
            Trim,
            Trim,
            past(0.0),
        ),
        (
            "under 1 mm",
            of(Some(narrow(least * 0.99)), None),
            Trim,
            Media,
            page,
        ),
        (
            "1 mm",
            of(Some(narrow(least * 1.01)), None),
            Trim,
            Trim,
            narrow(least * 1.01),
        ),
    ] {
        let view = bench.session.views.get_mut(&w).expect("a view");
        view.boxes = Some(Ok(boxes));
        assert_eq!(view.frame_by(by), Some((box_in_effect, frame)), "{what}");
    }
    let view = bench.session.views.get_mut(&w).expect("a view");
    view.boxes = Some(Err(Error::new("info.read")));
    assert_eq!(view.frame_by(Trim), Some((Media, page)), "not read");

    // The choice outlives a page without its box, and a gray one is refused.
    let give = |bench: &mut Bench, boxes: PageBoxes| {
        let view = bench.session.views.get_mut(&w).expect("a view");
        view.boxes = Some(Ok(boxes));
        bench.drain(&stub);
        bench.view().frame()
    };
    assert_eq!(give(&mut bench, of(Some(trim), Some(bleed))), None);
    bench.run("repeat.by", json!({ "frame": "bleed" }));
    bench.run("repeat.on", json!({}));
    // At one zoom, where the ppi asks for no new picture: the new frame alone does.
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    for (bleeds, frame) in [(Some(bleed), bleed), (None, trim), (Some(bleed), bleed)] {
        let given = give(&mut bench, of(Some(trim), bleeds));
        assert_eq!(given, Some(frame));
        assert_eq!(bench.session.repeat_by(), Bleed);
        let image = shown(&bench);
        let field = bench.view().field(image.sheet, image.ppi);
        let (is, should) = ((image.raster, image.corner), (field.raster, field.corner));
        assert_eq!(is, should, "the picture of {frame:?}");
    }
    let before = shown(&bench);
    let refused = bench.try_run("repeat.by", json!({ "frame": "crop" }));
    assert_eq!(refused.expect_err("gray").code, "repeat.frame");
    bench.drain(&stub);
    assert_eq!(bench.session.repeat_by(), Bleed);
    assert_eq!(bench.view().frame(), Some(bleed));
    assert!(Arc::ptr_eq(&shown(&bench), &before), "the former picture");
}

/// the plate trim cuts the box's frame by its amount on each side of the axis set; an amount
/// that leaves an axis under 1 mm on a page cuts nothing there and is refused on it; Overhang lends
/// nothing on an axis the trim cuts, and at most half the side on another.
#[test]
fn the_plate_trim_cuts_the_frame() {
    let mm = 72.0 / 25.4;
    let (mut bench, stub, _folder) =
        boxed("142-t-z2a", SEAMLESS_PAGE, SEAMLESS_TRIM, [480.0, 320.0]);
    bench.run("repeat.on", json!({}));
    // The stub is an argument: the second bench below has its own gates.
    let effect = |bench: &mut Bench, stub: &Stub| {
        bench.drain(stub);
        let view = bench.view();
        let effect = bench.session.repeat_effect(view).expect("a page");
        assert_eq!(
            view.repetition(),
            Some(effect.repeat.clone()),
            "the treatment's"
        );
        effect
    };
    let near = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
    let [left, top, right, bottom] = SEAMLESS_TRIM.map(|v| f64::from(v) * mm);
    for [sides, ends] in [[2.0, 0.0], [0.0, 2.0], [2.0, 2.0]] {
        let amounts = json!({ "on": true, "horizontal": sides, "vertical": ends });
        bench.run("repeat.trim", amounts);
        let [x, y] = [sides * mm, ends * mm];
        let frame = effect(&mut bench, &stub).repeat.frame;
        let cut = [left + x, top + y, right - x, bottom - y];
        assert!(near(frame, cut), "{sides} and {ends}: {frame:?}");
    }
    bench.run("repeat.trim", json!({ "horizontal": 2.0, "vertical": 0.0 }));
    assert!(
        bench.session.plate_trim().is_some(),
        "an amount leaves it on"
    );
    bench.run("repeat.overhang", json!({ "on": true }));
    let lent = effect(&mut bench, &stub);
    let [sideways, upright] = overlap(&lent.repeat);
    assert!(
        sideways == 0.0 && (upright - 2.0 * mm).abs() < 1e-9,
        "{sideways}, {upright}"
    );
    assert_eq!(lent.overhang_why, [Some("repeat-trimmed"), None]);
    bench.run("repeat.trim", json!({}));
    assert_eq!(bench.session.plate_trim(), None, "neither switches");

    // A box of 2.5 mm a side and a trim of 1 mm left and right: 0.5 mm would be left.
    let small = [10.0, 10.0, 12.5, 12.5];
    let (mut bench, stub, _folder) = boxed("142-t-z2b", SEAMLESS_PAGE, small, [480.0, 320.0]);
    bench.run("repeat.on", json!({}));
    let refused = bench.try_run("repeat.trim", json!({ "on": true, "horizontal": 1.0 }));
    assert_eq!(refused.expect_err("too large").code, "repeat.amount");
    bench.session.set_application(|a| {
        a.plate_trim = true;
        a.plate_trim_amounts = [1_000, 0];
        a.overhang = true;
    });
    bench.session.sync_over(bench.window);
    let effect = effect(&mut bench, &stub);
    let side = 2.5 * mm;
    let [left, top, ..] = small.map(|v| f64::from(v) * mm);
    assert!(near(
        effect.repeat.frame,
        [left, top, left + side, top + side]
    ));
    assert_eq!(effect.trim_why, [Some("repeat-too-large"), None]);
    let half = overlap(&effect.repeat).map(|v| (v - side / 2.0).abs() < 1e-9);
    assert_eq!(half, [true; 2], "capped at half the side");
}

/// Custom on an artwork with no own frame is the frame in effect, the trim included; an own
/// frame is Custom's, untrimmed though the trim is on; File's Box is the box chosen before, trimmed
/// again; one under 5 mm or past the crop box is refused and the former stays; the frames are kept
/// for the artwork's bytes, not its path, the last 20.
#[test]
fn the_own_frame_is_kept_for_its_artwork() {
    let mm = 72.0 / 25.4;
    let (mut bench, stub, folder) =
        boxed("142-t-z2c", SEAMLESS_PAGE, SEAMLESS_TRIM, [480.0, 320.0]);
    let effect = |bench: &mut Bench| {
        bench.drain(&stub);
        let view = bench.view();
        let effect = bench.session.repeat_effect(view).expect("a page");
        assert_eq!(
            view.repetition(),
            Some(effect.repeat.clone()),
            "the treatment's"
        );
        effect
    };
    let near = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
    let [left, top, right, bottom] = SEAMLESS_TRIM.map(|v| f64::from(v) * mm);
    let trimmed = [left + 2.0 * mm, top, right - 2.0 * mm, bottom];
    bench.run("repeat.on", json!({}));
    let trim = json!({ "on": true, "horizontal": 2.0, "vertical": 0.0 });
    bench.run("repeat.trim", trim);
    bench.run("repeat.by", json!({ "frame": "custom" }));
    let custom = effect(&mut bench);
    assert_eq!(custom.by, RepeatBox::Custom);
    assert!(
        near(custom.repeat.frame, trimmed),
        "no own frame yet: the trimmed box"
    );

    // The page's default user space runs up from its bottom.
    let height = f64::from(SEAMLESS_PAGE[1]) * mm;
    let rect = |[l, t, r, b]: [f64; 4]| {
        let rect =
            json!({ "page": 1, "left": l, "bottom": height - b, "right": r, "top": height - t });
        json!({ "rect": rect })
    };
    let own = [left + mm, top + mm, right - mm, bottom - mm];
    bench.run("repeat.own", rect(own));
    let kept = effect(&mut bench);
    assert!(kept.by == RepeatBox::Custom && near(kept.repeat.frame, own));
    assert_eq!(kept.trimmed, [false; 2], "the trim not applied");
    assert!(bench.session.plate_trim().is_some(), "though it is on");
    bench.run("repeat.by", json!({ "frame": "trim" }));
    let file = effect(&mut bench);
    assert!(file.by == RepeatBox::Trim && near(file.repeat.frame, trimmed));
    bench.run("repeat.by", json!({ "frame": "custom" }));
    let narrow = [left, top, left + 4.9 * mm, bottom];
    let past = [-0.2 * mm, top, right, bottom];
    for (what, frame) in [("under 5 mm", narrow), ("past the crop box", past)] {
        let refused = bench.try_run("repeat.own", rect(frame));
        assert_eq!(refused.expect_err(what).code, "repeat.own", "{what}");
        assert!(
            near(effect(&mut bench).repeat.frame, own),
            "{what}: the former"
        );
    }

    // A 21st artwork: the first one's frame goes.
    let others: Vec<OwnFrame> = (1..=20)
        .map(|n| OwnFrame {
            document: format!("{n:064x}"),
            page: 0,
            left: 10.0,
            bottom: 10.0,
            right: 100.0,
            top: 100.0,
        })
        .collect();
    bench
        .session
        .set_application(|a| a.own_frames.clone_from(&others));
    bench.run("repeat.own", rect(own));
    let frames = &bench.session.start.own_frames;
    assert_eq!(frames.len(), OWN_FRAMES);
    assert_eq!(
        frames[0].document,
        format!("{:064x}", 2),
        "the first one gone"
    );
    let ours = frames[OWN_FRAMES - 1].document.clone();
    let reopen = |bench: &mut Bench, name: &str, bytes: &[u8]| {
        let w = bench.window;
        let before = bench.view().document();
        bench.open(&folder.file(name, bytes));
        bench.poll_until(|s| {
            s.view(w)
                .and_then(|v| v.document())
                .is_some_and(|d| Some(d) != before)
        });
        bench.run("repeat.on", json!({ "on": true }));
        effect(bench).repeat.frame
    };
    let same = reopen(&mut bench, "b.pdf", &pdf(&[[595, 842]]));
    assert!(
        near(same, own),
        "the same bytes under another path: {same:?}"
    );
    assert_eq!(
        bench.session.start.own_frames.last().unwrap().document,
        ours
    );
    let other = reopen(&mut bench, "c.pdf", &pdf(&[[595, 842], [595, 842]]));
    assert!(near(other, trimmed), "other bytes have none: {other:?}");
}




#[test]
fn custom_takes_a_size_about_its_middle() {
    use ifpdf_view_document::testing::{OVERHANG_PAGE, OVERHANG_TRIM};
    let mm = 72.0 / 25.4;
    let (page, trim) = (
        OVERHANG_PAGE.map(|v| v as f32),
        OVERHANG_TRIM.map(|v| v as f32),
    );
    let (mut bench, stub, _folder) = boxed("142-t-l4a", page, trim, [480.0, 320.0]);
    bench.run("repeat.on", json!({}));
    bench.run("repeat.by", json!({ "frame": "custom" }));
    let frame = |bench: &mut Bench| {
        bench.drain(&stub);
        let effect = bench.session.repeat_effect(bench.view()).expect("a page");
        effect.repeat.frame
    };
    let near = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
    let [left, top, right, bottom] = OVERHANG_TRIM.map(|v| v * mm);
    assert!(
        near(frame(&mut bench), [left, top, right, bottom]),
        "the box"
    );
    let middle = f64::midpoint(left, right);
    let sized = [middle - 25.0 * mm, top, middle + 25.0 * mm, bottom];
    bench.run("repeat.size", json!({ "width": 50.0, "units": "mm" }));
    let got = frame(&mut bench);
    assert!(near(got, sized), "{got:?} for {sized:?}");
    let kept = bench.session.start.own_frames.last().expect("stored");
    assert!((kept.left - sized[0]).abs() < 1e-6 && (kept.right - sized[2]).abs() < 1e-6);
    assert!(bench.session.repeat_own(), "Custom chosen");
    for (what, size) in [
        ("under 5 mm", json!({ "height": 4.0 })),
        ("past the page", json!({ "width": 90.0 })),
        ("not over 0", json!({ "width": -40.0, "units": "mm" })),
    ] {
        let refused = bench.try_run("repeat.size", size);
        assert_eq!(refused.expect_err(what).code, "repeat.own", "{what}");
        assert!(near(frame(&mut bench), sized), "{what}: the frame kept");
    }
}

/// Overhang by axis, at most half the frame's side, none on the axis that does not repeat;
/// the bounds of both amounts on a page of 120 × 120 mm.
#[test]
fn the_overhang_in_effect_and_the_bounds() {
    let mm = 72.0 / 25.4;
    let (mut bench, stub, _folder) =
        boxed("142-t-z2d", SEAMLESS_PAGE, SEAMLESS_TRIM, [480.0, 320.0]);
    let lent = |bench: &mut Bench| {
        bench.drain(&stub);
        let effect = bench.session.repeat_effect(bench.view()).expect("a page");
        assert_eq!(bench.view().repetition(), Some(effect.repeat.clone()));
        (overlap(&effect.repeat), effect.overhang_why)
    };
    bench.run("repeat.on", json!({}));
    let amounts = json!({ "on": true, "horizontal": 25.0, "vertical": 25.0 });
    bench.run("repeat.overhang", amounts);
    // The trim box is 60 × 40 mm: 25 mm across, down half its height.
    let [_, top, _, bottom] = SEAMLESS_TRIM.map(|v| f64::from(v) * mm);
    let half = (bottom - top) / 2.0;
    let ([x, y], why) = lent(&mut bench);
    assert!(
        (x - 25.0 * mm).abs() < 1e-9 && (y - half).abs() < 1e-9,
        "{x}, {y}"
    );
    assert_eq!(why, [None; 2]);
    bench.run("repeat.copies", json!({ "copies": "vertical" }));
    let ([x, y], why) = lent(&mut bench);
    assert!(x == 0.0 && (y - half).abs() < 1e-9, "{x}, {y}");
    assert_eq!(why, [Some("repeat-one-way"), None]);

    let (mut bench, _stub, _folder) = boxed(
        "142-t-z2e",
        [120.0, 120.0],
        [5.0, 5.0, 115.0, 115.0],
        [480.0, 320.0],
    );
    bench.run("repeat.on", json!({}));
    let trim: fn(&Arrangement) -> [u32; 2] = |a| a.plate_trim_amounts;
    let overhang: fn(&Arrangement) -> [u32; 2] = |a| a.overhang_amounts;
    for (id, stored) in [("repeat.trim", trim), ("repeat.overhang", overhang)] {
        for taken in [0.0, 1.0, 50.0] {
            bench.run(id, json!({ "horizontal": taken, "vertical": taken }));
            let microns = (taken * 1000.0) as u32;
            assert_eq!(stored(&bench.session.start), [microns; 2], "{id} {taken}");
        }
        for refused in [0.5, 50.1] {
            let error = bench.try_run(id, json!({ "horizontal": refused }));
            assert_eq!(
                error.expect_err("out").code,
                "repeat.amount",
                "{id} {refused}"
            );
        }
        bench.run(id, json!({ "horizontal": 0.0625, "units": "in" }));
        assert_eq!(stored(&bench.session.start)[0], 1588, "{id}");
    }
}

/// "Above and below": the stage is the frame across and three along, Fit shows 1.5 frames
/// along with the frame's middle in the window's, the seam lines are the level ones, and a tape end
/// past the stage across is refused.
#[test]
fn above_and_below_only() {
    let mm = 72.0 / 25.4;
    let (mut bench, stub, _folder) =
        boxed("142-t-z2f", SEAMLESS_PAGE, SEAMLESS_TRIM, [480.0, 320.0]);
    bench.run("repeat.on", json!({}));
    bench.run("repeat.copies", json!({ "copies": "vertical" }));
    bench.drain(&stub);
    let [left, top, right, bottom] = SEAMLESS_TRIM.map(|v| f64::from(v) * mm);
    let high = bottom - top;
    let stage = bench.view().stage().expect("a stage");
    let should = [left, top - high, right, bottom + high];
    let near = stage.iter().zip(should).all(|(a, b)| (a - b).abs() < 1e-9);
    assert!(near, "{stage:?}");
    let view = bench.view();
    // The window's height holds 1.5 frames, by a whole ppi; its width the frame.
    let scale = view.scale();
    let fits = (scale - super::whole(320.0 / (1.5 * high), 1.0)).abs() < 1e-9
        && scale * (right - left) <= 480.0;
    assert!(fits, "{scale}");
    let middle = [f64::midpoint(left, right), f64::midpoint(top, bottom)];
    let at = view.area_point(middle).expect("a page");
    let center = view.center();
    assert!(
        (at[0] - center[0]).hypot(at[1] - center[1]) < 1e-6,
        "{at:?}"
    );
    let w = bench.window;
    // The level lines alone, at the frame's top and bottom: none upright, the copies not beside.
    let [upright, level] = bench.session.seam_places(w).expect("the lines");
    assert!(upright.is_empty(), "{upright:?}");
    let near = level.len() == 2
        && level
            .iter()
            .zip([top, bottom])
            .all(|(a, b)| (a - b).abs() < 1e-9);
    assert!(near, "{level:?}");
    // A tape end past the frame across is past the stage; one on the copy above is not.
    let height = f64::from(SEAMLESS_PAGE[1]) * mm;
    let set = |[x, y]: [f64; 2]| {
        let [from_x, from_y] = [middle[0], height - middle[1]];
        json!({ "page": 1, "from_x": from_x, "from_y": from_y, "to_x": x, "to_y": height - y })
    };
    let refused = bench.try_run("tape.set", set([left - 2.0 * mm, middle[1]]));
    assert_eq!(refused.expect_err("across").code, "tape.outside");
    let above = bench.try_run("tape.set", set([middle[0], top - 2.0 * mm]));
    above.expect("on the copy above");
}

/// the status names the frame, the plate trim, Overhang and the copies of the picture shown.
#[test]
fn the_status_names_the_settings() {
    let (mut bench, stub, _folder) =
        boxed("142-t-z2g", SEAMLESS_PAGE, SEAMLESS_TRIM, [480.0, 320.0]);
    let w = bench.window;
    let says = |bench: &Bench| {
        let status = Content::Label(bench.session.repeat_status(w)?);
        Some(crate::panels::lines(bench.registrar.text_tables(), &status).concat())
    };
    bench.run("repeat.on", json!({}));
    bench.drain(&stub);
    let trim = json!({ "on": true, "horizontal": 2.0, "vertical": 0.0 });
    let rows = [
        ("repeat.trim", trim, true, "trim box, plate trim"),
        (
            "repeat.overhang",
            json!({ "on": true }),
            true,
            "trim box, plate trim, overhang",
        ),
        (
            "repeat.copies",
            json!({ "copies": "vertical" }),
            true,
            "trim box, plate trim, overhang, above and below only",
        ),
        (
            "repeat.copies",
            json!({ "copies": "horizontal" }),
            true,
            "trim box, plate trim, left and right only",
        ),
        (
            "repeat.by",
            json!({ "frame": "custom" }),
            false,
            "own frame, plate trim, left and right only",
        ),
    ];
    for (id, settings, waits, then) in rows {
        bench.run(id, settings);
        if waits {
            let wait = Some("Simulate Seamless Print: not shown yet");
            assert_eq!(says(&bench).as_deref(), wait, "{id} {then}");
        }
        bench.drain(&stub);
        let status = format!("Simulate Seamless Print: by {then}");
        assert_eq!(says(&bench), Some(status), "{id}");
    }
}

/// `overhang_pdf()` under 2 × 2 in a window of 900 × 600, the repeat on, Overhang at 2 mm on both
/// axes, the middle of the trim box in the window's at 127 ppi: the stage whole in sight.
fn overhung(name: &str) -> (Bench, Folder) {
    use ifpdf_view_document::testing::{OVERHANG_TRIM, overhang_pdf};
    let folder = Folder::new(name);
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    points(&mut bench);
    bench.run("view.smoothing.set", json!({ "mode": "2x2" }));
    bench.session.set_area(bench.window, 900.0, 600.0, 1.0);
    bench.open(&folder.file("overhang.pdf", &overhang_pdf()));
    settle(&mut bench);
    bench.run("repeat.on", json!({}));
    let lend = json!({ "on": true, "horizontal": 2.0, "vertical": 2.0 });
    bench.run("repeat.overhang", lend);
    let [left, top, right, bottom] = OVERHANG_TRIM;
    let middle = [f64::midpoint(left, right), f64::midpoint(top, bottom)];
    look(&mut bench, middle.map(|mm| mm as f32), 127);
    (bench, folder)
}







#[test]
fn a_neighbor_fills_the_notch() {
    use ifpdf_view_document::testing::{OVERHANG_PAGE, OVERHANG_TRIM};
    let (mut bench, _folder) = overhung("142-t-z3a");
    let [left, top, right, bottom] = OVERHANG_TRIM;
    let mm = 72.0 / 25.4;
    let height = OVERHANG_PAGE[1] * mm;
    let own = json!({ "page": 1, "left": left * mm, "bottom": height - (bottom + 1.5) * mm,
        "right": (right + 4.0) * mm, "top": height - top * mm });
    bench.run("repeat.own", json!({ "rect": own }));
    let lend = json!({ "on": true, "horizontal": 4.0, "vertical": 1.5 });
    bench.run("repeat.overhang", lend);
    bench.run("repeat.faults", json!({ "on": false }));
    settle(&mut bench);
    let middle = [f64::midpoint(left, right), f64::midpoint(top, bottom)];
    assert!(bench.view().frame().is_some(), "the frame");
    let per = 127.0 / 25.4;
    // The image's pixel of a place in mm: the page stands on the sheet's bottom row.
    let pixel = |image: &ViewImage, [x, y]: [f64; 2]| {
        let from_top = f64::from(image.sheet.1) - (OVERHANG_PAGE[1] - y) * per;
        [
            x * per - image.corner[0] as f64,
            from_top - image.corner[1] as f64,
        ]
    };
    let frame = |image: &ViewImage| {
        let [x, y] = pixel(image, [left, top]).map(|at| at.round() as u32);
        let region = Region {
            x,
            y,
            width: ((right - left) * per).round() as u32,
            height: ((bottom - top) * per).round() as u32,
        };
        (region, colors(image, region))
    };
    // The middle of a pixel of the frame in mm.
    let place = |i: u32, j: u32| {
        let at = |from: f64, n: u32| from + (f64::from(n) + 0.5) / per;
        [at(left, i), at(top, j)]
    };
    let two = 2.0 / per;
    let by_hole = |[x, y]: [f64; 2]| {
        let corner = x < left + 2.0 + two && y < top + 2.0 + two;
        let quarter = top + (bottom - top) / 4.0;
        corner || (x - left).hypot(y - quarter) < 2.5 + two
    };
    let notch = |[x, y]: [f64; 2]| {
        let inner = 1.5 - two;
        (x - left).hypot(y - middle[1]) < inner || (x - middle[0]).hypot(y - top) < inner
    };
    // At 4 × 4 the copy above's frame ends on the middle of the top notch's deepest row: the row
    // is both copies', or one copy alone leaves it light.
    for mode in ["2x2", "4x4"] {
        bench.run("view.smoothing.set", json!({ "mode": mode }));
        let image = if mode == "2x2" {
            alone(&mut bench, "Cyan")
        } else {
            settle(&mut bench);
            shown(&bench)
        };
        let (region, colors) = frame(&image);
        let light: Vec<(u32, u32, [u8; 3])> = (0..region.height)
            .flat_map(|j| (0..region.width).map(move |i| (i, j)))
            .zip(&colors)
            .filter(|&((i, j), color)| !by_hole(place(i, j)) && color.iter().any(|c| *c > 2))
            .map(|((i, j), color)| (i, j, *color))
            .collect();
        assert!(
            light.is_empty(),
            "{mode}: {} light: {:?}",
            light.len(),
            &light[..light.len().min(12)]
        );
    }
    bench.run("repeat.overhang", json!({ "on": false }));
    settle(&mut bench);
    let image = shown(&bench);
    let (region, colors) = frame(&image);
    let empty = (0..region.height)
        .flat_map(|j| (0..region.width).map(move |i| (i, j)))
        .zip(&colors)
        .filter(|&((i, j), _)| notch(place(i, j)))
        .all(|(_, color)| color.iter().all(|c| *c >= 253));
    assert!(empty, "off: the notches hold none");
}

/// `staggered_pdf()` under 2 × 2 in a window of `width` × `height`, the repeat on by the trim box.
fn staggered(name: &str, [width, height]: [f64; 2]) -> (Bench, Folder) {
    use ifpdf_view_document::testing::staggered_pdf;
    let folder = Folder::new(name);
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    points(&mut bench);
    bench.run("view.smoothing.set", json!({ "mode": "2x2" }));
    bench.session.set_area(bench.window, width, height, 1.0);
    bench.open(&folder.file("staggered.pdf", &staggered_pdf()));
    settle(&mut bench);
    bench.run("repeat.on", json!({}));
    settle(&mut bench);
    (bench, folder)
}





#[test]
fn the_faults_and_the_lines_switch_apart() {
    let (mut bench, stub, _folder) =
        boxed("142-t-w1", SEAMLESS_PAGE, SEAMLESS_TRIM, [480.0, 320.0]);
    let w = bench.window;
    let refused = bench.try_run("repeat.faults", json!({ "on": false }));
    assert_eq!(refused.expect_err("off").code, "repeat.off");
    assert!(bench.session.layout_faults(), "unchanged while off");
    bench.run("repeat.on", json!({}));
    bench.run("repeat.overhang", json!({ "on": true }));
    bench.drain(&stub);
    let plates = stub.calls();
    let checked = |bench: &Bench, id: &str| {
        let registry = bench.registrar.registry();
        registry.checked(id, &bench.session, w)
    };
    for (id, composes) in [("repeat.faults", true), ("repeat.lines", false)] {
        for on in [false, true] {
            bench.run(id, json!({ "on": on }));
            bench.session.poll(&bench.jobs);
            assert!(
                bench.session.stops(w, Kind::Plates).is_empty(),
                "{id} {on}: no plates job"
            );
            let composite = !bench.session.stops(w, Kind::Composite).is_empty();
            assert_eq!(composite, composes, "{id} {on}: a composite job");
            let want = if id == "repeat.faults" {
                [on, true]
            } else {
                [true, on]
            };
            let have = ["repeat.faults", "repeat.lines"].map(|one| checked(&bench, one));
            assert_eq!(have, want.map(Some), "{id} {on}: the checks");
            bench.drain(&stub);
        }
    }
    assert_eq!(stub.calls(), plates, "the toggles render nothing");
}

/// The status line of the window, in English.
fn status_of(bench: &Bench) -> Option<String> {
    let status = Content::Label(bench.session.repeat_status(bench.window)?);
    Some(crate::panels::lines(bench.registrar.text_tables(), &status).concat())
}

/// one lattice in the session. Overhang moves the copies: the step, the stage, a
/// point's home and the seam lines go by it, and the status says so; on the side the plate trim
/// cuts the step is the trimmed side; under the staggered cut Overhang moves the copies and the
/// trim alone gives way.
#[test]
fn the_copies_stand_a_step_apart() {
    use ifpdf_view_document::testing::{OVERHANG_TRIM, overhang_pdf};
    let mm = 72.0 / 25.4;
    // The rows come into the view's points through the page's rounded height.
    let near = |a: f64, b: f64| (a - b).abs() < 1e-4;
    let all_near =
        |a: &[f64], b: &[f64]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| near(*a, *b));
    let folder = Folder::new("142-t-l2");
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    points(&mut bench);
    bench.session.set_area(bench.window, 900.0, 600.0, 1.0);
    bench.open(&folder.file("overhang.pdf", &overhang_pdf()));
    settle(&mut bench);
    bench.run("repeat.on", json!({}));
    let lend = json!({ "on": true, "horizontal": 2.0, "vertical": 3.0 });
    bench.run("repeat.overhang", lend);
    settle(&mut bench);
    let [l, t, r, b] = OVERHANG_TRIM.map(|v| v * mm);
    let (across, down) = (58.0 * mm, 37.0 * mm);
    let repeat = bench.view().repetition().expect("a repeat");
    assert!(all_near(&repeat.step, &[across, down]), "{:?}", repeat.step);
    let stage = bench.view().stage().expect("a stage");
    let grown = [l - across, t - down, r + across, b + down];
    assert!(all_near(&stage, &grown), "the stage: {stage:?}");
    // 1 mm right of the right neighbor's left edge.
    let at = [l + across + mm, f64::midpoint(t, b)];
    let home = bench.view().home(at);
    assert!(all_near(&home, &[at[0] - across, at[1]]), "{home:?}");
    let places = bench.session.seam_places(bench.window).expect("the lines");
    assert!(
        all_near(&places[0], &[l, l + 2.0 * mm, r - 2.0 * mm, r]),
        "{places:?}"
    );
    assert!(
        all_near(&places[1], &[t, t + 3.0 * mm, b - 3.0 * mm, b]),
        "{places:?}"
    );
    let status = status_of(&bench).expect("a status");
    assert!(status.ends_with(", overhang"), "{status}");

    // The plate trim across: the step there is the trimmed side, Overhang gray.
    let trim = json!({ "on": true, "horizontal": 2.0, "vertical": 0.0 });
    bench.run("repeat.trim", trim);
    settle(&mut bench);
    let effect = bench.session.repeat_effect(bench.view()).expect("a page");
    assert!(
        near(effect.repeat.step[0], r - l - 4.0 * mm),
        "{:?}",
        effect.repeat.step
    );
    assert_eq!(effect.overhang_why, [Some("repeat-trimmed"), None]);

    // Under the staggered cut by "Die cut": the trim not applied, Overhang moves the copies down.
    let (mut bench, _folder) = staggered("142-t-l2b", [480.0, 320.0]);
    bench.run(
        "repeat.trim",
        json!({ "on": true, "horizontal": 2.0, "vertical": 0.0 }),
    );
    let lend = json!({ "on": true, "horizontal": 0.0, "vertical": 2.0 });
    bench.run("repeat.overhang", lend);
    bench.run("repeat.stagger", json!({ "on": true, "ink": "Die cut" }));
    settle(&mut bench);
    let effect = bench.session.repeat_effect(bench.view()).expect("a page");
    assert!(
        near(effect.repeat.step[1], 38.0 * mm),
        "{:?}",
        effect.repeat.step
    );
    assert!(
        effect.repeat.cut.is_some(),
        "the cut in effect: {:?}",
        effect.die
    );
    assert_eq!(effect.trimmed, [false; 2], "the trim not applied");
    assert_eq!(effect.overhang_why, [None; 2], "Overhang's lines shown");
}




#[test]
fn the_staggered_cut_takes_the_place_of_trim_and_overhang() {
    let (mut bench, _folder) = staggered("142-t-s4a", [480.0, 320.0]);
    let w = bench.window;
    // The trim at the sides, Overhang above and below, where nothing trims.
    let trim = json!({ "on": true, "horizontal": 2.0, "vertical": 0.0 });
    bench.run("repeat.trim", trim);
    let lend = json!({ "on": true, "horizontal": 2.0, "vertical": 2.0 });
    bench.run("repeat.overhang", lend);
    settle(&mut bench);
    let effect = |bench: &Bench| bench.session.repeat_effect(bench.view()).expect("a page");
    let both = |effect: &crate::session::repeat::InEffect| {
        effect.trimmed == [true, false] && overlap(&effect.repeat)[1] > 0.0
    };
    let before = effect(&bench);
    assert!(both(&before), "{before:?}");
    assert_eq!(before.repeat.cut, None);
    bench.run("repeat.stagger", json!({ "on": true }));
    settle(&mut bench);
    let on = effect(&bench);
    assert_eq!(bench.view().repetition(), Some(on.repeat.clone()));
    assert!(on.repeat.cut.is_some(), "the cut in effect: {:?}", on.die);
    // the trim alone gives way; Overhang moves the copies under the cut too, 2 mm each way.
    assert_eq!(on.trimmed, [false; 2]);
    let lent = overlap(&on.repeat).map(|v| (v - 2.0 * 72.0 / 25.4).abs() < 1e-9);
    assert_eq!(lent, [true; 2], "{:?}", on.repeat.step);
    let (_, frame) = bench
        .view()
        .frame_by(RepeatBox::Trim)
        .expect("the trim box");
    assert_eq!(on.repeat.frame, frame, "the box's frame untrimmed");
    let status = status_of(&bench).expect("a status");
    assert!(status.ends_with(", staggered cut"), "{status}");
    bench.run("repeat.by", json!({ "frame": "custom" }));
    settle(&mut bench);
    // The middle of the frame's left side, in the area.
    let side = |bench: &Bench| {
        let [left, top, _, bottom] = effect(bench).repeat.frame;
        let side = bench.view().area_point([left, f64::midpoint(top, bottom)]);
        side.expect("the left side in sight")
    };
    let at = side(&bench);
    assert_eq!(bench.session.side_at(w, at), None, "the cut in effect");
    bench.run("repeat.stagger", json!({ "on": false }));
    settle(&mut bench);
    let at = side(&bench);
    assert!(
        bench.session.side_at(w, at).is_some(),
        "off: the side is taken"
    );
    let off = effect(&bench);
    assert!(both(&off), "{off:?}");
    assert_eq!(off.repeat.cut, None);
}



#[test]
fn a_die_refused_or_open_cuts_nothing() {
    let (mut bench, folder) = staggered("142-t-s4b", [480.0, 320.0]);
    let error = bench.try_run("repeat.stagger", json!({ "ink": "Cyan" }));
    assert_eq!(error.expect_err("refused").code, "repeat.die");
    assert!(!bench.session.staggered_cut(), "the former state stays");
    assert_eq!(bench.session.start.die_ink, "", "the former ink stays");
    bench.run("repeat.stagger", json!({ "on": true }));
    bench.run("view.page.go", json!({ "page": 3 }));
    settle(&mut bench);
    let effect = bench.session.repeat_effect(bench.view()).expect("a page");
    let ink = "Die cut".to_string();
    assert_eq!(
        effect.die,
        Some((ink, crate::session::repeat::DieState::Open))
    );
    assert_eq!(effect.repeat.cut, None);
    let status = status_of(&bench).expect("a status");
    assert!(!status.contains("staggered cut"), "{status}");

    bench.open(&folder.file("plain.pdf", &pdf(&[[200, 200]])));
    settle(&mut bench);
    bench.run("repeat.stagger", json!({ "on": false }));
    let error = bench.try_run("repeat.stagger", json!({ "on": true }));
    assert_eq!(error.expect_err("refused").code, "repeat.die-none");
    assert!(!bench.session.staggered_cut(), "the former state stays");
}

/// Staggered cut off: the pass held on the cut is not recomposed before the new one comes, for
/// without its cut its copies would overlap by the die's reach.
#[test]
fn a_pass_on_a_cut_gone_is_not_recomposed() {
    use crate::session::schedule::Parts;
    let (mut bench, _folder) = staggered_cut("142-t-s4f");
    bench.run("repeat.stagger", json!({ "on": false }));
    let view = bench.view();
    let held = view.held.as_ref().expect("the pass on the cut, held");
    assert!(held.need.field.cut().is_some(), "the pass on the cut");
    let parts = Parts::of(view, held);
    assert!(!parts.cells.is_empty());
    assert!(parts.cells.iter().all(|cell| parts.part(cell).is_none()));
}



#[test]
fn a_die_read_is_kept_for_its_page() {
    use crate::session::repeat::{DieDone, DieKey, DieRead};
    let (mut bench, _folder) = staggered("142-t-s4c", [480.0, 320.0]);
    let w = bench.window;
    bench.run("repeat.stagger", json!({ "on": true }));
    settle(&mut bench);
    let cut = bench.view().repetition().and_then(|repeat| repeat.cut);
    let cut = cut.expect("page 1's cut");
    let document = bench.view().document.expect("a document");
    for open in bench.session.documents.values_mut() {
        open.dies.clear();
    }
    bench.run("view.page.go", json!({ "page": 3 }));
    let done = DieDone {
        key: DieKey {
            document,
            page: 1,
            ink: "Die cut".into(),
            shape: true,
        },
        read: DieRead::Read {
            bounds: None,
            cut: Some(Arc::clone(&cut)),
        },
        call: crate::session::timing::CallLog::default(),
    };
    bench.session.apply_die(w, 0, Ok(Box::new(done)));
    settle(&mut bench);
    let on_three = bench.view().repetition().expect("the repeat");
    assert_eq!(on_three.cut, None, "page 1's cut on page 3");
    bench.run("view.page.go", json!({ "page": 1 }));
    bench.session.poll(&bench.jobs);
    assert!(bench.session.die_jobs.is_empty(), "no new job");
    let on_one = bench.view().repetition().expect("the repeat");
    assert_eq!(on_one.cut, Some(cut), "the kept cut");
    settle(&mut bench);
}

/// the reading of a die is in the timing log: one stopped by a page change before a
/// worker took it, and the next page's with its time.
#[test]
fn the_reading_of_a_die_is_logged() {
    use crate::jobs::Job;
    let (mut bench, _folder) = staggered("258-log", [480.0, 320.0]);
    // Both workers of the pool, so that page 1's reading is still waiting as the page changes.
    let held: Vec<_> = (0..2)
        .map(|_| {
            let (hold, held_by) = std::sync::mpsc::channel::<()>();
            let job = Job::new(move |_| {
                let _ = held_by.recv();
                Ok(Box::new(()))
            });
            (hold, bench.jobs.spawn(job))
        })
        .collect();
    bench.run("repeat.stagger", json!({ "on": true }));
    bench.session.poll(&bench.jobs);
    bench.run("view.page.go", json!({ "page": 3 }));
    bench.session.poll(&bench.jobs);
    drop(held);
    settle(&mut bench);
    let events = bench.session.timing().events();
    let of = |name: &str| -> Vec<_> {
        let dies = events.iter().filter(|e| e.text("kind") == Some("die"));
        dies.filter(|e| e.name == name).collect()
    };
    let (jobs, ends) = (of("job"), of("job.end"));
    assert_eq!((jobs.len(), ends.len()), (2, 2), "{jobs:?}, {ends:?}");
    let mut found = jobs.iter().map(|job| {
        let mut end = ends.iter().filter(|end| end.int("id") == job.int("id"));
        let (one, more) = (end.next().expect("its end"), end.next());
        assert!(more.is_none(), "one end each: {ends:?}");
        let time = |key| one.ms(key).is_some();
        (one.text("outcome"), time("stop_ms"), time("job_ms"))
    });
    assert_eq!(found.next(), Some((Some("stopped"), true, false)), "page 1");
    assert_eq!(
        found.next(),
        Some((Some("finished"), false, true)),
        "page 3"
    );
}



#[test]
fn the_staggered_cut_is_stored() {
    let stored: serde_json::Value =
        serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
    for key in ["staggered_cut", "die_ink"] {
        assert!(stored.get(key).is_none(), "{key}");
    }
    let (mut bench, _folder) = staggered("142-t-s4d", [480.0, 320.0]);
    bench.run("repeat.stagger", json!({ "on": true, "ink": "Die cut" }));
    let stored: serde_json::Value = serde_json::from_str(&bench.session.start.to_json()).unwrap();
    assert_eq!(stored.get("staggered_cut"), Some(&json!(true)));
    assert_eq!(stored.get("die_ink"), Some(&json!("Die cut")));
    bench.session.set_marks(|a| a.die_ink = "Lost".into());
    let ink = bench.session.die_ink(bench.view());
    assert_eq!(ink.as_deref(), Some("Die cut"), "the first technical ink");
}

/// `staggered_pdf()` in a window of 900 × 600 at 127 ppi, the trim box's middle in the window's:
/// the stage whole in sight. Staggered cut on by "Die cut", in effect on page 1.
fn staggered_cut(name: &str) -> (Bench, Folder) {
    use ifpdf_view_document::testing::STAGGERED_TRIM;
    let (mut bench, folder) = staggered(name, [900.0, 600.0]);
    bench.run("repeat.stagger", json!({ "on": true, "ink": "Die cut" }));
    let [left, top, right, bottom] = STAGGERED_TRIM;
    let middle = [f64::midpoint(left, right), f64::midpoint(top, bottom)];
    look(&mut bench, middle.map(|mm| mm as f32), 127);
    let cut = bench.view().repetition().and_then(|repeat| repeat.cut);
    assert!(cut.is_some(), "the cut in effect");
    (bench, folder)
}

/// The middle in mm of each pixel of `image` of `staggered_pdf()` in sight, with its color.
fn staggered_places(bench: &Bench, image: &ViewImage) -> Vec<([f64; 2], [u8; 3])> {
    use ifpdf_view_document::testing::STAGGERED_PAGE;
    places_of(bench, image, STAGGERED_PAGE)
}

/// The middle in mm of each pixel of `image` in sight, with its color, on a page of `page` mm.
fn places_of(bench: &Bench, image: &ViewImage, page: [f64; 2]) -> Vec<([f64; 2], [u8; 3])> {
    let per = f64::from(image.ppi) / 25.4;
    let sight = in_sight(bench);
    let place = |i: u32, j: u32| {
        let x = (f64::from(i) + 0.5 + image.corner[0] as f64) / per;
        let y = page[1]
            - (f64::from(image.sheet.1) - (f64::from(j) + 0.5 + image.corner[1] as f64)) / per;
        [x, y]
    };
    let (i0, j0) = (sight.x - image.region.x, sight.y - image.region.y);
    let all = (j0..j0 + sight.height).flat_map(|j| (i0..i0 + sight.width).map(move |i| (i, j)));
    let region = Region {
        x: i0,
        y: j0,
        width: sight.width,
        height: sight.height,
    };
    all.map(|(i, j)| place(i, j))
        .zip(colors(image, region))
        .collect()
}

/// Whether a place in mm lies within `margin` mm of a copy's window, its copies moved by `by` mm.
fn by_a_window([x, y]: [f64; 2], by: [f64; 2], margin: f64) -> bool {
    use ifpdf_view_document::testing::{STAGGERED_TRIM, STAGGERED_WINDOW};
    let [left, top, right, bottom] = STAGGERED_TRIM;
    let [wl, wt, wr, wb] = STAGGERED_WINDOW;
    let (x, y) = (x - by[0], y - by[1]);
    (-2..=2).any(|i| {
        (-2..=2).any(|j| {
            let (dx, dy) = (f64::from(i) * (right - left), f64::from(j) * (bottom - top));
            let across = x > wl + dx - margin && x < wr + dx + margin;
            across && y > wt + dy - margin && y < wb + dy + margin
        })
    })
}



#[test]
fn the_cut_copies_lock_into_each_other() {
    let (mut bench, _folder) = staggered_cut("142-t-s3a");
    let two = 2.0 * 25.4 / 127.0;
    for ink in ["Cyan", "Magenta"] {
        let image = alone(&mut bench, ink);
        let places = staggered_places(&bench, &image);
        let wrong: Vec<_> = (places.iter())
            .filter(|(at, color)| {
                if by_a_window(*at, [0.0; 2], -two) {
                    color.iter().any(|c| *c < 253)
                } else if by_a_window(*at, [0.0; 2], two) {
                    false
                } else if ink == "Cyan" {
                    color.iter().any(|c| *c > 2)
                } else {
                    color.iter().any(|c| *c != 255)
                }
            })
            .collect();
        assert!(
            places.len() > 500_000 && wrong.is_empty(),
            "{ink}: {} of {}: {:?}",
            wrong.len(),
            places.len(),
            &wrong[..wrong.len().min(8)]
        );
    }
}




#[test]
fn each_ink_takes_its_cut_along() {
    use ifpdf_view_document::testing::{STAGGERED_TRIM, staggered_pdf};
    const APART: u32 = 400;
    let (mut bench, _folder) = staggered_cut("142-t-s3b");
    let document = ifpdf_view_document::sha256(&staggered_pdf());
    let apart = |seed: u32| Apart {
        microns: APART,
        document,
        seed,
        tilt: Tilt::NONE,
    };
    let between = |seed: u32| {
        let [cyan, magenta] = ["Cyan", "Magenta"].map(|ink| apart(seed).offset(ink, 127));
        f64::from(cyan[0] - magenta[0]).hypot(f64::from(cyan[1] - magenta[1]))
    };
    let seed = (0..100).find(|seed| between(*seed) >= 2.0);
    let seed = seed.expect("Cyan and Magenta 2 pixels apart");
    let mm = f64::from(APART) / 1000.0;
    bench.run("misregistration.apart", json!({ "apart": mm }));
    bench.run("misregistration.again", json!({ "seed": seed }));
    bench.run("check.pick", pick(MISREGISTRATION, true));
    settle(&mut bench);
    let moved = apart(seed)
        .offset("Cyan", 127)
        .map(|px| f64::from(px) * 25.4 / 127.0);
    let [left, top, right, bottom] = STAGGERED_TRIM;
    let (wide, tall) = (right - left, bottom - top);
    let inner = [
        left - wide + 2.0,
        top - tall + 2.0,
        right + wide - 2.0,
        bottom + tall - 2.0,
    ];
    let two = 2.0 * 25.4 / 127.0;
    for ink in ["Cyan", "Magenta"] {
        let image = alone(&mut bench, ink);
        let places = staggered_places(&bench, &image);
        let checked = (places.iter()).filter(|([x, y], _)| {
            let within = *x > inner[0] && *x < inner[2] && *y > inner[1] && *y < inner[3];
            within && !by_a_window([*x, *y], moved, two)
        });
        let checked: Vec<_> = checked.collect();
        let wrong: Vec<_> = (checked.iter())
            .filter(|(_, color)| {
                if ink == "Cyan" {
                    color.iter().any(|c| *c > 2)
                } else {
                    color.iter().any(|c| *c != 255)
                }
            })
            .collect();
        assert!(
            checked.len() > 300_000 && wrong.is_empty(),
            "{ink}: {} of {}: {:?}",
            wrong.len(),
            checked.len(),
            &wrong[..wrong.len().min(8)]
        );
    }
}



#[test]
fn a_point_reads_the_cut_copy() {
    use ifpdf_view_document::testing::STAGGERED_TRIM;
    let (mut bench, _folder) = staggered_cut("142-t-s3c");
    let read = |bench: &Bench, [x, y]: [f64; 2]| {
        let at = [x, y].map(|mm| mm / 25.4 * 72.0);
        let point = bench.view().from_shown(at).expect("on the page");
        match bench.session.meter_at(bench.window, point) {
            crate::Live::Ready(reading) => reading.sums,
            other => panic!("the tiles are held: {other:?}"),
        }
    };
    let at = [62.0, STAGGERED_TRIM[3] + 0.4];
    let sums = read(&bench, at);
    let magenta = |sums: &std::collections::BTreeMap<String, u64>| sums.get("Magenta").copied();
    assert_eq!(sums.get("Cyan"), Some(&255), "{sums:?}");
    assert_eq!(magenta(&sums).unwrap_or(0), 0, "{sums:?}");
    bench.run("repeat.stagger", json!({ "on": false }));
    settle(&mut bench);
    let off = read(&bench, at);
    assert_eq!(magenta(&off), Some(255), "{off:?}");
}

/// about a corner that cuts the pixels the point under the pointer reads the pixel of
/// the sheet the picture draws there, not its home's.
#[test]
fn a_point_at_a_seam_reads_the_pixel_drawn() {
    let (mut bench, _folder) = seamless("258-seam", [700.0, 480.0]);
    let ppi = 127;
    bench.run("repeat.on", json!({}));
    let corner = [SEAMLESS_TRIM[2], SEAMLESS_TRIM[3]];
    look(&mut bench, corner, ppi);
    let view = bench.view();
    let held = view.held.as_ref().expect("the tiles");
    let (field, sheet) = (held.need.field, held.need.field.sheet);
    let per = f64::from(ppi) / 72.0;
    // The page stands on the sheet's bottom row.
    let down = f64::from(sheet.1) - f64::from(SEAMLESS_PAGE[1]) / 25.4 * 72.0 * per;
    let [column, row] = corner.map(|mm| f64::from(mm) / 25.4 * 72.0 * per);
    let (column, row) = (column.floor() as i64, (row + down).floor() as i64);
    let sample = |ink: &str, [x, y]: [u32; 2]| {
        let cell = tile_cells(one_pixel(x, y), sheet).expect("on the sheet")[0];
        let tile = (held.tiles.iter()).find(|tile| (tile.key.column, tile.key.row) == cell);
        let tile = tile.expect("held");
        let at = (y - tile.region.y) * tile.region.width + (x - tile.region.x);
        tile.plate(ink)
            .map(|plate| u64::from(plate.samples[at as usize]))
    };
    let mut apart = 0;
    for y in row - 6..=row + 6 {
        for x in column - 6..=column + 6 {
            let [left, top] = field.corner;
            let from = |axis: usize, at: i64| field.runs(axis, at, at + 1)[0].from;
            let drawn = [from(0, x - left), from(1, y - top)];
            let at = [(x as f64 + 0.5) / per, (y as f64 + 0.5 - down) / per];
            let home = view.home(at);
            let home = [home[0] * per, home[1] * per + down].map(|side| side.floor() as u32);
            apart += u32::from(home != drawn);
            let point = view.from_shown(at).expect("on the page");
            let crate::Live::Ready(reading) = bench.session.meter_at(bench.window, point) else {
                panic!("the tiles are held at {x}, {y}");
            };
            assert!(!reading.sums.is_empty(), "inks at {x}, {y}");
            for (ink, value) in &reading.sums {
                assert_eq!(Some(*value), sample(ink, drawn), "{ink} at {x}, {y}");
            }
        }
    }
    assert!(apart > 0, "no pixel read elsewhere than at home");
}

/// The pixel `x`, `y` as a region.
fn one_pixel(x: u32, y: u32) -> Region {
    Region {
        x,
        y,
        width: 1,
        height: 1,
    }
}

/// The repeat in effect on the window's page.
fn effect_of(bench: &Bench) -> crate::session::repeat::InEffect {
    bench.session.repeat_effect(bench.view()).expect("a page")
}

/// Whether two pairs of points are one within 1e-4: the rows come into the view's points through
/// the page's rounded height.
fn near_pair(a: [f64; 2], b: [f64; 2]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
}





#[test]
fn the_frame_by_an_ink() {
    use crate::session::repeat::InkState;
    let mm = 72.0 / 25.4;
    let (mut bench, _folder) = staggered("142-t-l5a", [480.0, 320.0]);
    // The die's box, 12, 12, 72 and 60.65 mm from the page's top left (the sample's numbers).
    let die = [12.0, 12.0, 72.0, 60.65].map(|v| v * mm);
    let sides = [60.0 * mm, 48.65 * mm];
    let die_cut = |state: InkState| Some(("Die cut".to_string(), state));
    bench.run("repeat.by", json!({ "frame": "ink" }));
    settle(&mut bench);
    let boxed = effect_of(&bench);
    assert_eq!(boxed.ink, die_cut(InkState::Frame));
    assert_eq!(boxed.by, RepeatBox::Ink);
    let frame = boxed.repeat.frame;
    let [left, top, right, bottom] = frame;
    assert!(
        near_pair([left, top], [die[0], die[1]]) && near_pair([right, bottom], [die[2], die[3]]),
        "{frame:?}"
    );
    assert!(near_pair(boxed.repeat.step, sides), "{boxed:?}");
    assert_eq!(boxed.repeat.cut, None);
    let status = status_of(&bench).expect("a status");
    assert!(status.ends_with(": by Die cut"), "{status}");
    let lend = json!({ "on": true, "horizontal": 0.0, "vertical": 2.0 });
    bench.run("repeat.overhang", lend);
    bench.run("repeat.trim", json!({ "on": true }));
    settle(&mut bench);
    let lent = effect_of(&bench);
    let down = [60.0 * mm, 46.65 * mm];
    assert!(near_pair(lent.repeat.step, down), "{:?}", lent.repeat.step);
    assert_eq!(lent.trimmed, [false; 2], "the plate trim not applied");
    assert_eq!(lent.repeat.frame, frame);
    let kept = |bench: &Bench| -> Vec<(usize, String, bool)> {
        (bench.session.documents.values())
            .flat_map(|open| open.dies.iter())
            .map(|one| (one.page, one.ink.clone(), one.shape))
            .collect()
    };
    assert_eq!(
        kept(&bench),
        [(1, "Die cut".to_string(), false)],
        "the box's reading"
    );

    bench.run("repeat.ink", json!({ "shape": true }));
    settle(&mut bench);
    let shaped = effect_of(&bench);
    assert_eq!(shaped.ink, die_cut(InkState::Shape), "{:?}", kept(&bench));
    assert!(shaped.repeat.cut.is_some(), "the cut in effect");
    assert_eq!(shaped.repeat.frame, frame);
    assert!(
        near_pair(shaped.repeat.step, sides),
        "no Overhang: {:?}",
        shaped.repeat.step
    );
    bench.run("repeat.step", json!({ "height": 40.0, "units": "mm" }));
    settle(&mut bench);
    let forty = [60.0 * mm, 40.0 * mm];
    assert!(near_pair(effect_of(&bench).repeat.step, forty));
    let artwork = ifpdf_view_document::sha256(&ifpdf_view_document::testing::staggered_pdf());
    let artwork: String = artwork.iter().map(|b| format!("{b:02x}")).collect();
    let stored: Vec<(String, usize, f64)> = (bench.session.start.ink_steps.iter())
        .map(|one| (one.document.clone(), one.page, one.height))
        .collect();
    assert_eq!(stored.len(), 1, "{stored:?}");
    assert!(
        stored[0].0 == artwork && stored[0].1 == 0 && (stored[0].2 - 40.0 * mm).abs() < 1e-9,
        "{stored:?}"
    );
    let error = bench.try_run("repeat.step", json!({ "height": 20.0, "units": "mm" }));
    let error = error.expect_err("refused");
    assert_eq!(error.code, "repeat.step");
    // The unit's word is the language's.
    let words = (bench.registrar.text_tables()).error(&crate::Language::RUSSIAN, &error);
    assert!(words.contains(" мм") && !words.contains("mm"), "{words}");
    bench.run("repeat.stagger", json!({ "on": true }));
    settle(&mut bench);
    let both = effect_of(&bench);
    assert_eq!(both.die, None, "no staggered cut");
    assert!(near_pair(both.repeat.step, forty), "{:?}", both.repeat.step);
    assert_eq!(both.ink, die_cut(InkState::Shape));
    // The die's 2400 mm² is over half of 60 × 48.65; the step's area alone would bar it at 2700.
    bench.run("repeat.step", json!({ "height": 90.0, "units": "mm" }));
    settle(&mut bench);
    let long = effect_of(&bench);
    assert_eq!(long.ink, die_cut(InkState::Shape), "no repeat-ink-open");
    assert!(long.repeat.cut.is_some());
    assert!(near_pair(long.repeat.step, [60.0 * mm, 90.0 * mm]));
    let status = status_of(&bench).expect("a status");
    assert!(status.ends_with(": by the shape of Die cut"), "{status}");
}



#[test]
fn an_ink_not_in_effect() {
    use crate::session::repeat::InkState;
    let (mut bench, _folder) = staggered("142-t-l5b", [480.0, 320.0]);
    bench.run("repeat.ink", json!({ "ink": "Die cut", "shape": true }));
    bench.run("view.page.go", json!({ "page": 3 }));
    settle(&mut bench);
    let open = effect_of(&bench);
    assert_eq!(open.ink, Some(("Die cut".to_string(), InkState::Open)));
    assert_eq!(open.repeat.cut, None);
    assert_eq!(open.by, RepeatBox::Ink, "the frame its box");
    let [left, top, right, bottom] = open.repeat.frame;
    assert_eq!(open.repeat.step, [right - left, bottom - top]);
    let error = bench.try_run("repeat.step", json!({ "height": 40.0, "units": "mm" }));
    assert_eq!(error.expect_err("refused").code, "repeat.no-shape");
    assert!(bench.session.start.ink_steps.is_empty(), "no step stored");
    bench.run("view.page.go", json!({ "page": 2 }));
    bench.run("repeat.ink", json!({ "ink": "Cyan" }));
    settle(&mut bench);
    let empty = effect_of(&bench);
    assert_eq!(empty.ink, Some(("Cyan".to_string(), InkState::Empty)));
    let (_, trim) = bench
        .view()
        .frame_by(RepeatBox::Trim)
        .expect("the trim box");
    assert_eq!(empty.repeat.frame, trim);
    let error = bench.try_run("repeat.ink", json!({ "ink": "Nope" }));
    assert_eq!(error.expect_err("refused").code, "repeat.ink");
    assert_eq!(bench.session.start.frame_ink, "Cyan", "the former kept");
}



#[test]
fn the_frame_by_an_ink_is_stored() {
    let stored: serde_json::Value =
        serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
    for key in ["repeat_ink", "frame_ink", "ink_shape", "ink_steps"] {
        assert!(stored.get(key).is_none(), "{key}");
    }
    let (mut bench, _folder) = staggered("142-t-l5c", [480.0, 320.0]);
    bench.run("repeat.ink", json!({ "ink": "Die cut", "shape": true }));
    settle(&mut bench);
    bench.run("repeat.step", json!({ "height": 40.0, "units": "mm" }));
    let stored: serde_json::Value = serde_json::from_str(&bench.session.start.to_json()).unwrap();
    assert_eq!(stored.get("repeat_ink"), Some(&json!(true)));
    assert_eq!(stored.get("frame_ink"), Some(&json!("Die cut")));
    assert_eq!(stored.get("ink_shape"), Some(&json!(true)));
    let steps = stored.get("ink_steps").and_then(|steps| steps.as_array());
    assert_eq!(steps.map(Vec::len), Some(1), "{stored}");
    let read = Arrangement::from_json(&stored.to_string())
        .unwrap()
        .merge(&[]);
    assert_eq!(read.ink_steps, bench.session.start.ink_steps, "read back");
    bench.session.set_marks(|a| a.frame_ink = "Lost".into());
    let ink = bench.session.frame_ink(bench.view());
    assert_eq!(
        ink.as_deref(),
        Some("Die cut"),
        "the list's first, a technical one"
    );
}





#[test]
fn the_shape_shows_its_gaps() {
    use ifpdf_view_document::testing::STAGGERED_TRIM;
    let (mut bench, _folder) = staggered("142-t-l6b", [900.0, 600.0]);
    bench.run("repeat.ink", json!({ "ink": "Die cut", "shape": true }));
    let [left, top, right, bottom] = STAGGERED_TRIM;
    let middle = [f64::midpoint(left, right), f64::midpoint(top, bottom)];
    look(&mut bench, middle.map(|mm| mm as f32), 127);
    let effect = effect_of(&bench);
    assert!(
        effect.repeat.cut.is_some(),
        "the shape in effect: {:?}",
        effect.ink
    );
    let half = bench.session.seam_rgb().map(|c| c + (255 - c) / 2);
    let image = shown(&bench);
    let places = staggered_places(&bench, &image);
    let pixel = 25.4 / 127.0;

    let columns = [(12.0, 31.9, 12.0), (31.9, 52.1, 16.3), (52.1, 72.0, 20.65)];
    let in_gap = |[x, y]: [f64; 2], margin: f64| {
        (-3..=3).any(|i| {
            (-3..=3).any(|j| {
                let (x, y) = (x - f64::from(i) * 60.0, y - f64::from(j) * 48.65);
                (columns.iter()).any(|&(low, high, top)| {
                    x > low + margin
                        && x < high - margin
                        && y > top + 40.0 + margin
                        && y < top + 48.65 - margin
                })
            })
        })
    };
    let gaps = places.iter().filter(|(at, _)| in_gap(*at, pixel)).count();
    let wrong: Vec<_> = (places.iter())
        .filter(|(at, color)| {
            if in_gap(*at, pixel) {
                *color != half
            } else {
                !in_gap(*at, -pixel) && *color == half
            }
        })
        .collect();
    assert!(
        gaps > 10_000 && wrong.is_empty(),
        "{} of {} ({gaps} in the gaps): {:?}",
        wrong.len(),
        places.len(),
        &wrong[..wrong.len().min(8)]
    );
}







#[test]
fn two_neighbors_drawing_deep_are_marked() {
    use ifpdf_view_document::testing::{OVERHANG_PAGE, OVERHANG_TRIM};
    let (mut bench, _folder) = overhung("142-t-l6a");
    let [left, top, right, bottom] = OVERHANG_TRIM;
    let mm = 72.0 / 25.4;
    let height = OVERHANG_PAGE[1] * mm;
    let own = json!({ "page": 1, "left": left * mm, "bottom": height - (bottom + 1.5) * mm,
        "right": (right + 4.0) * mm, "top": height - top * mm });
    bench.run("repeat.own", json!({ "rect": own }));
    let lend = json!({ "on": true, "horizontal": 4.0, "vertical": 1.5 });
    bench.run("repeat.overhang", lend);
    settle(&mut bench);
    let seam = bench.session.seam_rgb();
    let half = seam.map(|c| c + (255 - c) / 2);
    let image = shown(&bench);
    let places = places_of(&bench, &image, OVERHANG_PAGE);
    let grown = 3.0 * 25.4 / 127.0;
    let within = |low: f64, at: f64, high: f64| at >= low - grown && at <= high + grown;


    let expected = |[x, y]: [f64; 2]| {
        let (u, v) = ((x - left).rem_euclid(60.0), (y - top).rem_euclid(40.0));
        [u, u - 60.0].into_iter().any(|u| {
            [v, v - 40.0].into_iter().any(|v| {
                let ring = within(0.0, u, 4.0) && within(2.5, u.hypot(v - 10.0), 4.0);
                ring || (within(0.0, u, 2.0) && within(0.0, v, 1.5))
            })
        })
    };
    let marked: Vec<&([f64; 2], [u8; 3])> = (places.iter())
        .filter(|(_, color)| *color == seam || *color == half)
        .collect();
    let astray: Vec<_> = marked.iter().filter(|(at, _)| !expected(*at)).collect();
    assert!(
        marked.len() >= 50 && astray.is_empty(),
        "{} marked, {} astray: {:?}",
        marked.len(),
        astray.len(),
        &astray[..astray.len().min(8)]
    );
    // Far's middle in the right copy is (72, 22) mm: a point 3.2 mm right of it.
    let at = [right + 3.2, top + 10.0].map(|mm| mm / 25.4 * 72.0);
    let point = bench.view().from_shown(at).expect("on the page");
    let sums = match bench.session.meter_at(bench.window, point) {
        crate::Live::Ready(reading) => reading.sums,
        other => panic!("the tiles are held: {other:?}"),
    };
    assert_eq!(sums.get("Far"), Some(&255), "{sums:?}");
    assert_eq!(sums.get("Cyan"), Some(&255), "{sums:?}");

    // A trial's pictures have the marks too: of a color, then of the ink's own.
    let own = bench.view().inks().own_color("Cyan").0.expect("a swatch");
    bench.run(
        "ink.color.rgb",
        json!({ "ink": "Cyan", "r": 0, "g": 90, "b": 40 }),
    );
    settle(&mut bench);
    let recolored = shown(&bench);
    bench.session.trial_start(bench.window, "Cyan");
    for tried in [[200, 120, 0], own] {
        (bench.session).trial_color(bench.window, crate::DisplayColor::Rgb(tried));
        settle(&mut bench);
        let now = shown(&bench);
        assert!(now.rgba != recolored.rgba, "{tried:?}: another picture");
        let now = places_of(&bench, &now, OVERHANG_PAGE);
        let lost = marked.iter().filter(|place| !now.contains(place)).count();
        assert_eq!(lost, 0, "{tried:?}: of {} marked", marked.len());
    }
}
