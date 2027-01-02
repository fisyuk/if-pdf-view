





use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ifpdf_view_document::Document;
use ifpdf_view_document::testing::{inks_pdf, layers_pdf};
use ifpdf_view_drawing::{
    Composite, DrawError, InkKind, Look, OVER, OwnColor, PageBoxes, PlatesRequest, Region, Render,
    ShownInks, TILE_SIDE, Tile, TileCache, TileStore, ViewImage, WideColor, testing,
};
use ifpdf_view_host::InkClass;
use ifpdf_view_marks::ask::PageState;
use ifpdf_view_qc::Marks;
use serde_json::{Value, json};

use super::inks::{Latch, PANTONE, TestHost, defined, opened, points, sourced_bench};
use super::layers::on_layer;
use super::{A4, Bench, Folder, Kind, Session, Stub, WindowId, a4_ground, pdf};
use crate::inks::DisplayColor;
use crate::panels::lines;
use crate::view::{DrawState, Marking};
use crate::{
    Around, BREAK, COVERAGE, Check, CheckGroup, CheckSpec, Content, Error, Extension, FLEXO, GAUGE,
    Icon, InfoState, Invocation, Language, MARK_PICKER, MISREGISTRATION, MarkColor, OVERLAP,
    Overlay, PanelView, Prepare, Pressure, QUALITY, Registrar, RestOrder, Shape, Style, Text,
    ToolView,
};

/// The plates of page 1 by `testing::value`'s index: Cyan, Magenta, Yellow, Black, "PANTONE
/// 485 C", "Die cut".
pub(super) const ALL: [usize; 6] = [0, 1, 2, 3, 4, 5];
const BLACK: usize = 3;
const DIE_CUT: usize = 5;

/// The brute force: whether page 1's raster pixel (x, y) is over `limit` percent with the
/// plates `counted`.
fn is_over(limit: u32, counted: &[usize], x: u32, y: u32) -> bool {
    let values = counted.iter().map(|index| testing::value(1, *index, x, y));
    100 * values.map(u32::from).sum::<u32>() > 255 * limit
}

/// The raster pixels of a region, row by row.
fn places(r: Region) -> impl Iterator<Item = (u32, u32)> {
    (r.y..r.y + r.height).flat_map(move |y| (r.x..r.x + r.width).map(move |x| (x, y)))
}

/// The stub's square of plate `index`.
fn square(index: usize) -> Region {
    Region {
        x: 16,
        y: 16 + 32 * (index as u32 - 3),
        width: 24,
        height: 24,
    }
}

fn dimmed(pixel: [u8; 3]) -> [u8; 3] {
    pixel.map(|c| 128 + c / 2)
}

/// The unmarked image's bytes as a marking makes them: the places over `limit` in `color`, the
/// others as `fade` makes them.
fn marked_by(
    plain: &ViewImage,
    limit: u32,
    counted: &[usize],
    color: [u8; 3],
    fade: impl Fn([u8; 3]) -> [u8; 3],
) -> Vec<u8> {
    let mut out = plain.rgba.clone();
    let pixels = out.as_chunks_mut::<4>().0.iter_mut();
    for (pixel, (x, y)) in pixels.zip(places(plain.region)) {
        let [r, g, b, a] = *pixel;
        let [r, g, b] = if is_over(limit, counted, x, y) {
            color
        } else {
            fade([r, g, b])
        };
        *pixel = [r, g, b, a];
    }
    out
}

/// The unmarked image's bytes as the marking makes them.
pub(super) fn marked(plain: &ViewImage, limit: u32, counted: &[usize]) -> Vec<u8> {
    marked_by(plain, limit, counted, OVER, dimmed)
}

pub(super) fn shown(bench: &Bench) -> Arc<ViewImage> {
    Arc::clone(bench.view().shown().expect("an image"))
}

/// The colors of `image` over `region`, row by row.
pub(super) fn colors(image: &ViewImage, region: Region) -> Vec<[u8; 3]> {
    places(region)
        .map(|(x, y)| {
            let row = (y - image.region.y) * image.region.width;
            let at = (row + (x - image.region.x)) as usize * 4;
            [image.rgba[at], image.rgba[at + 1], image.rgba[at + 2]]
        })
        .collect()
}

/// The settings of `check.pick` that set the tool `id` on or off.
pub(super) fn pick(id: &str, on: bool) -> Value {
    json!({ "id": id, "on": on })
}

/// The tool `id` set on or off, drained.
pub(super) fn mark_by(bench: &mut Bench, stub: &Stub, id: &str, on: bool) {
    bench.run("check.pick", pick(id, on));
    bench.drain(stub);
}

/// The marking set on or off, drained.
fn mark(bench: &mut Bench, stub: &Stub, on: bool) {
    mark_by(bench, stub, COVERAGE, on);
}

/// The quality control tool that is on in a window, and its status part in English.
pub(super) fn state(bench: &Bench, window: WindowId) -> (Option<&'static str>, Option<String>) {
    let id = bench.session.check(window).map(|check| check.spec().id);
    let status = bench.session.check_status(window);
    let texts = bench.registrar.text_tables();
    (
        id,
        status.map(|text| lines(texts, &Content::Label(text)).concat()),
    )
}

/// What a window's composites are marked with.
fn marking(view: &crate::View) -> Option<&Marking> {
    view.treatment.as_deref()?.marking.as_ref()
}

/// The lines of a window's Quality Control section, in English, without the repeat's: its icon and
/// its settings.
pub(super) fn section(bench: &Bench, window: WindowId) -> Vec<String> {
    let mut lines = bench.panel(window, QUALITY);
    let (icon, settings) = repeat_at(bench, window);
    lines.truncate(lines.len() - settings);
    lines.drain(icon - 1..=icon);
    lines
}

/// the repeat's lines: its icon, the palette's last, in a group
/// of its own; while it is on, its settings, the section's last, after a hairline under a tool's.
fn repeat_lines(bench: &Bench, window: WindowId) -> Vec<String> {
    let lines = bench.panel(window, QUALITY);
    let (icon, settings) = repeat_at(bench, window);
    let mut repeat = vec![lines[icon].clone()];
    repeat.extend_from_slice(&lines[lines.len() - settings..]);
    repeat
}

/// Where the repeat's icon stands in the section's lines, and how many of its last lines are the
/// repeat's settings.
fn repeat_at(bench: &Bench, window: WindowId) -> (usize, usize) {
    let lines = bench.panel(window, QUALITY);
    let on = bench.session.view(window).is_some_and(crate::View::repeats);
    let icon = if on {
        "<*> Simulate Seamless Print"
    } else {
        "<-> Simulate Seamless Print"
    };
    let at = lines.iter().position(|line| line == icon);
    let at = at.unwrap_or_else(|| panic!("the icon: {lines:?}"));
    assert_eq!(lines[at - 1], "Simulate", "a group of its own");
    let tool = bench.session.check(window).is_some();
    let technical = bench.session.view(window).is_some_and(|view| {
        let inks = view.inks();
        (inks.list().iter()).any(|ink| inks.kind(&ink.name) == InkKind::Technical)
    });
    // Repeat by, Copies, Staggered cut (off) and its note where the document has no technical ink,
    // Plate trim, Overhang and the seam lines' two.
    let settings = match (on, tool, technical) {
        (false, _, _) => 0,
        (true, false, true) => 7,
        (true, true, true) => 8,
        (true, false, false) => 8,
        (true, true, false) => 9,
    };
    let first = lines.len() - settings;
    assert!(first > at, "{lines:?}");
    if on {
        assert!(lines[first + usize::from(tool)].starts_with("Repeat by: "));
        assert_eq!(
            lines[first] == "----",
            tool,
            "a hairline under a tool's settings"
        );
    }
    (at, settings)
}

/// Highlight Break's Fading as its extension keeps it.
fn break_fading(bench: &Bench) -> u32 {
    let kept = bench
        .session
        .start_arrangement()
        .extension_settings
        .get(BREAK);
    ifpdf_view_marks::BreakSettings::read(kept.unwrap_or(&Value::Null))
        .look
        .fading
}

/// The look a tool's extension gives the core's mark pass in the bench's window.
fn marks_look(bench: &Bench, id: &str) -> Look {
    let check = bench.session.checks().find(|check| check.spec().id == id);
    let part = check.expect(id).treatment(&bench.session, bench.window).0;
    part.marking.expect("a marking").look
}

/// The note under the limit: what the view's resolution can show.
fn note(bench: &Bench) -> String {
    let ppi = bench.view().ppi();
    format!("At view resolution, {ppi} ppi; places under two pixels may show only on zooming in.")
}

/// the marking and its limit compose again and draw no plate; a setting that changes
/// nothing starts no job; marked or not, a route of pans makes the same calls.
#[test]
fn a_marking_draws_no_plates() {
    let folder = Folder::new("19-t-l3");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    points(&mut bench);
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    let w = bench.window;
    let plates = stub.calls();
    let step = |bench: &mut Bench, id: &str, settings: Value, composes: bool| {
        let at = format!("{id} {settings}");
        bench.run(id, settings);
        bench.session.poll(&bench.jobs);
        for kind in [Kind::Plates, Kind::Ground, Kind::Meter] {
            assert!(bench.session.stops(w, kind).is_empty(), "{at}: {kind:?}");
        }
        let composing = !bench.session.stops(w, Kind::Composite).is_empty();
        assert_eq!(composing, composes, "{at}: a composite job");
        assert_eq!(bench.session.busy(), composes, "{at}: another job");
        bench.drain(&stub);
        assert_eq!(stub.calls(), plates, "{at}: a plates call");
    };
    step(&mut bench, "check.pick", pick(COVERAGE, true), true);
    step(&mut bench, "meter.limit", json!({ "percent": 340 }), true);
    step(&mut bench, "meter.limit", json!({ "percent": 340 }), false);
    let composites = stub.composites();
    bench.run("view.pan", json!({ "dx": -5.0, "dy": -5.0 }));
    bench.drain(&stub);
    assert_eq!(
        (stub.calls(), stub.composites()),
        (plates, composites),
        "a pan inside"
    );
    step(&mut bench, "check.pick", pick(COVERAGE, false), true);
    step(&mut bench, "meter.limit", json!({ "percent": 200 }), false);

    // with the page's sums in use nothing the marking alone goes by, no move and no
    // other tool checks the page again. What its plates or its counted inks go by does: until then
    // the view's tiles mark.
    bench
        .session
        .set_check_blocks(TILE_SIDE, [1 << 20, 1 << 24]);
    bench.run("meter.ppi", json!({ "ppi": MEASURED }));
    bench.run("coverage.measured", json!({ "on": true }));
    bench.run("check.pick", pick(COVERAGE, true));
    bench.drain(&stub);
    let checked = |bench: &Bench| (sums(bench), check_state(bench, w));
    assert_eq!(checked(&bench), (true, PageState::Shown));
    let calls = |ppi: u32| {
        let calls = (0..stub.calls()).map(|index| stub.call(index));
        calls
            .filter(|(page, at, _)| (*page, *at) == (1, ppi))
            .count()
    };
    let checks = calls(MEASURED);
    assert_eq!(checks, BLOCKS);
    bench.run("meter.limit", json!({ "percent": 320 }));
    assert_eq!(
        check_state(&bench, w),
        PageState::Wait,
        "the former limit's marks"
    );
    for (id, settings) in [
        ("coverage.color", json!({ "color": "blue" })),
        ("coverage.fading", json!({ "percent": 20 })),
        ("view.zoom.set", json!({ "scale": 4.0 })),
        ("view.zoom.set", json!({ "scale": 2.0 })),
        ("view.page.next", json!({})),
        ("view.page.previous", json!({})),
        ("check.pick", pick(COVERAGE, false)),
        ("check.pick", pick(COVERAGE, true)),
    ] {
        bench.run(id, settings);
        bench.drain(&stub);
        assert_eq!(calls(MEASURED), checks, "{id}: a call of the check");
    }
    assert_eq!(checked(&bench), (true, PageState::Shown));
    let anew = |bench: &mut Bench, at: &str, ppi: u32| {
        let from = calls(ppi);
        bench.session.poll(&bench.jobs);
        assert!(!sums(bench), "{at}: the view's tiles mark");
        bench.drain(&stub);
        assert_eq!(calls(ppi), from + BLOCKS, "{at}: asked anew");
        assert_eq!(checked(bench), (true, PageState::Shown), "{at}");
    };
    bench.run("ink.kind", json!({ "ink": "Die cut", "kind": "technical" }));
    anew(&mut bench, "an ink made Technical", MEASURED);
    bench.run("meter.ppi", json!({ "ppi": 73 }));
    anew(&mut bench, "another resolution", 73);
    bench.open(&folder.file("layers.pdf", &layers_pdf()));
    bench.drain(&stub);
    on_layer(&mut bench, "layer.visible", "Artwork", Some(false)).expect("the layer hides");
    anew(&mut bench, "a layer hidden", 73);
    bench.run("coverage.measured", json!({ "on": false }));
    bench.run("check.pick", pick(COVERAGE, false));
    bench.drain(&stub);

    // The route: the plates calls (page, ppi, region, `max_k`) and the composites.
    let route = |on: bool| {
        let stub = Stub::inks();
        let mut bench = Bench::new(stub.clone(), 2);
        bench.session.set_rough(false);
        points(&mut bench);
        bench.run("app.piece", json!({ "size": "512" }));
        bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
        bench.open(&folder.file("inks.pdf", &inks_pdf()));
        bench.drain(&stub);
        bench.run("view.zoom.set", json!({ "scale": 8.0 }));
        bench.drain(&stub);
        if on {
            mark(&mut bench, &stub, true);
        }
        let (calls, composites) = (stub.calls(), stub.composites());
        for dy in [-1500.0, 1500.0] {
            bench.run("view.pan", json!({ "dy": dy }));
            bench.drain(&stub);
        }
        let calls: Vec<_> = (calls..stub.calls())
            .map(|index| (stub.call(index), stub.max_k(index)))
            .collect();
        (calls, stub.composites() - composites)
    };
    let (off, on) = (route(false), route(true));
    assert!(!off.0.is_empty(), "new cells are drawn");
    assert_eq!(off, on, "marked, the route's calls");
}



#[test]
fn the_marked_picture() {
    let folder = Folder::new("19-t-l4");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    points(&mut bench);
    let first = shown(&bench);
    let check = |bench: &mut Bench, at: &str, counted: &[usize]| {
        mark(bench, &stub, false);
        let plain = shown(bench);
        mark(bench, &stub, true);
        let image = shown(bench);
        assert_eq!(image.region, plain.region, "{at}");
        assert!(image.rgba == marked(&plain, 300, counted), "{at}");
        image
    };
    let image = check(&mut bench, "(a) as opened", &ALL);
    for index in [BLACK, 4, DIE_CUT] {
        let square = colors(&image, square(index));
        assert!(square.iter().all(|c| *c == OVER), "(a) plate {index}");
    }
    let over = colors(&image, image.region);
    let over = over.iter().filter(|c| **c == OVER).count();
    assert_eq!(over, 3 * 24 * 24, "(a) nothing else");

    let kind = |kind: &str, ink: &str| json!({ "ink": ink, "kind": kind });
    bench.run("ink.kind", kind("opaque", PANTONE));
    check(&mut bench, "(b) opaque", &ALL);
    bench.run("ink.kind", kind("normal", PANTONE));

    bench.run(
        "substrate.color.rgb",
        json!({ "r": 190, "g": 150, "b": 105 }),
    );
    check(&mut bench, "(c) on kraft", &ALL);
    bench.run("substrate.reset", json!({}));

    bench.run("ink.visible", json!({ "ink": "Cyan", "on": false }));
    check(&mut bench, "(d) Cyan hidden", &ALL);
    bench.run("ink.all", json!({}));

    bench.run("ink.kind", kind("technical", "Die cut"));
    let image = check(&mut bench, "(e) Die cut Technical", &ALL[..DIE_CUT]);
    let square = colors(&image, square(DIE_CUT));
    assert!(!square.contains(&OVER), "(e) its square");
    bench.run("ink.kind", kind("normal", "Die cut"));

    bench.run("ink.alone", json!({ "ink": "Cyan" }));
    bench.run("ink.black", json!({ "on": true }));
    check(&mut bench, "(f) Cyan alone in black", &ALL);
    bench.run("ink.black", json!({ "on": false }));
    bench.run("ink.all", json!({}));

    mark(&mut bench, &stub, false);
    assert!(*shown(&bench) == *first, "(g) off: the first image");
}

/// the marks' color and Fading of Total ink coverage. At the defaults, the picture is
/// today's (red, half strength). At Fading 0 only the marked places differ from the picture with
/// the tool off, and they take the color chosen; at 100 every other place is white. A change
/// asks for no plates.
#[test]
fn the_look_of_the_marks() {
    let folder = Folder::new("143-t-f1");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    points(&mut bench);
    mark(&mut bench, &stub, false);
    let plain = shown(&bench);
    mark(&mut bench, &stub, true);
    assert!(
        shown(&bench).rgba == marked(&plain, 300, &ALL),
        "the defaults"
    );
    let calls = stub.calls();
    for color in &MarkColor::READY[..4] {
        for (fading, white) in [(0, false), (100, true)] {
            bench.run("coverage.color", json!({ "color": color.name() }));
            bench.run("coverage.fading", json!({ "percent": fading }));
            bench.drain(&stub);
            let fade = |pixel: [u8; 3]| if white { [255; 3] } else { pixel };
            let want = marked_by(&plain, 300, &ALL, color.rgb(), fade);
            let at = format!("{} at Fading {fading}", color.name());
            assert!(shown(&bench).rgba == want, "{at}");
        }
    }
    assert_eq!(stub.calls(), calls, "no plates are asked");
}

/// Every picture of the window not yet in `seen` holds at each pixel the marks' color or no
/// channel under the least the artwork left around them has; it joins `seen`.
pub(super) fn see_marked(
    bench: &Bench,
    seen: &mut Vec<Arc<ViewImage>>,
    (color, least): ([u8; 3], u8),
    at: &str,
) {
    for picture in bench.session.pictures(bench.window) {
        if seen.iter().any(|old| Arc::ptr_eq(old, &picture)) {
            continue;
        }
        let dark = picture
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .position(|[r, g, b, _]| [*r, *g, *b] != color && *r.min(g).min(b) < least);
        assert_eq!(
            dark,
            None,
            "{at}: a picture at {} ppi, k {}, {:?} has an unmarked pixel",
            picture.ppi,
            picture.k(),
            picture.region
        );
        seen.push(picture);
    }
}

/// With the tool `id` on, zoomed in and panned to a place not drawn, every picture that comes
/// is marked, as [`see_marked`] tells; the pictures and the view's ppi.
pub(super) fn every_picture(
    folder: &str,
    id: &str,
    marks: ([u8; 3], u8),
) -> (Vec<Arc<ViewImage>>, u32) {
    let folder = Folder::new(folder);
    let stub = Stub::known(Stub {
        numbered: false,
        ..Arc::into_inner(Stub::new(A4, true)).unwrap()
    });
    let mut bench = opened(&stub, &folder);
    // The sharp tile of the window's mode is of k 4.
    bench.run("view.smoothing.set", json!({ "mode": "4x4" }));
    bench.drain(&stub);
    points(&mut bench);
    mark_by(&mut bench, &stub, id, true);
    let mut seen = Vec::new();
    // Step by step: one call's gate opened a poll.
    let mut settle = |bench: &mut Bench, at: &str| {
        let mut next = 0;
        // The guard alone: the end is the idleness that `Wait::polled` fails at.
        let start = crate::hang_tests::start();
        loop {
            bench.session.poll(&bench.jobs);
            see_marked(bench, &mut seen, marks, at);
            if !bench.session.busy() {
                return;
            }
            if next < stub.calls() {
                stub.open(next);
                next += 1;
            }
            start.check("the jobs end");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    settle(&mut bench, "the zoom");
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    settle(&mut bench, "the pan");
    let ppi = bench.view().ppi();
    (seen, ppi)
}

/// Total ink coverage's marks: their color, and the least of a dimmed channel.
pub(super) const COVERED: ([u8; 3], u8) = (OVER, 128);



#[test]
fn every_picture_is_marked() {
    let (seen, ppi) = every_picture("19-t-l4h", COVERAGE, COVERED);
    for (ppi, k, what) in [
        (a4_ground(), 1, "the ground"),
        (ppi, 1, "a quick tile"),
        (ppi, 4, "a sharp tile"),
    ] {
        let is = |picture: &Arc<ViewImage>| (picture.ppi, picture.k()) == (ppi, k);
        assert!(seen.iter().any(is), "{what} was seen");
    }
}


#[test]
fn kept_composites_go_with_the_switch() {
    let folder = Folder::new("19-t-l4i");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    points(&mut bench);
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    bench.drain(&stub);
    mark(&mut bench, &stub, true);
    bench.run("view.pan", json!({ "dy": 1500.0 }));
    bench.drain(&stub);
    see_marked(&bench, &mut Vec::new(), COVERED, "the pan back");
}

/// the open picker's trial is drawn under the marks, once dimmed: in its color, at the
/// ink's own color over a display color, and after Cancel.
#[test]
fn a_trial_is_drawn_under_the_marks() {
    const LIMIT: u32 = 350;
    let folder = Folder::new("19-t-l5");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    points(&mut bench);
    let w = bench.window;
    bench.run("ink.kind", json!({ "ink": PANTONE, "kind": "opaque" }));
    bench.run("meter.limit", json!({ "percent": LIMIT }));
    // The limit crosses the tried ink's square, so a mask of other planes or rows shows.
    let count = |index: usize| {
        let over = |(x, y): &(u32, u32)| is_over(LIMIT, &ALL, *x, *y);
        places(square(index)).filter(over).count()
    };
    assert_eq!([BLACK, 4, DIE_CUT].map(count), [576, 300, 0]);

    let tried = |bench: &mut Bench, on: bool, color: [u8; 3]| {
        mark(bench, &stub, on);
        let before = shown(bench);
        bench.session.trial_start(w, PANTONE);
        bench.session.trial_color(w, DisplayColor::Rgb(color));
        bench.drain(&stub);
        let image = shown(bench);
        bench.session.trial_end(w);
        bench.drain(&stub);
        assert!(*shown(bench) == *before, "Cancel, the marking {on}");
        (before, image)
    };
    let color = [0, 100, 200];
    let (_, plain) = tried(&mut bench, false, color);
    let (_, image) = tried(&mut bench, true, color);
    assert!(image.region.width > TILE_SIDE, "wider than a tile");
    assert!(image.rgba == marked(&plain, LIMIT, &ALL), "the trial");
    let square = colors(&image, square(4));
    let of = |color: [u8; 3]| square.iter().filter(|c| **c == color).count();
    assert_eq!([of(OVER), of(dimmed(color))], [300, 276], "its square");

    // The ink's own color over a display color set before.
    let own = bench.view().inks().find(PANTONE).expect("listed").swatch;
    let own = own.expect("a swatch");
    bench.run(
        "ink.color.rgb",
        json!({ "ink": PANTONE, "r": 10, "g": 200, "b": 30 }),
    );
    let (before, plain) = tried(&mut bench, false, own);
    assert!(*plain != *before, "its own color, not the one set");
    let (_, image) = tried(&mut bench, true, own);
    assert!(image.rgba == marked(&plain, LIMIT, &ALL), "its own color");
}

/// a kind that comes from the host to a hidden ink changes the marks with no command.
#[test]
fn a_hidden_inks_kind_from_the_host_changes_the_marks() {
    let folder = Folder::new("19-t-l6a");
    let stub = Stub::inks();
    let host = Arc::new(TestHost {
        gate: Arc::new(Latch::default()),
        inks: Some(vec![defined("Die cut", InkClass::Technical, None, None)]),
    });
    let mut bench = sourced_bench(stub.clone(), Some(host.clone()), &folder);
    let w = bench.window;
    bench.run("check.pick", pick(COVERAGE, true));
    let square_is = |session: &Session, over: bool| {
        let image = session.view(w).and_then(|view| view.shown()).cloned();
        image.is_some_and(|image| {
            let square = colors(&image, square(DIE_CUT));
            square.iter().all(|c| (*c == OVER) == over)
        })
    };
    // Listed, then hidden: the command needs the ink.
    bench.poll_until(|s| {
        s.view(w)
            .is_some_and(|view| view.inks().find("Die cut").is_some())
    });
    bench.run("ink.visible", json!({ "ink": "Die cut", "on": false }));
    bench.poll_until(|s| s.on_screen(w) && square_is(s, true));
    host.gate.open();
    bench.poll_until(|s| square_is(s, false));
}

/// the tool that is on is a window's, kept across its pages and openings,
/// with its part of the status line; the limit is clamped; the section's lines.
/// so the second tool, Highlight Break; its settings are the application's, clamped, and
/// leave Total ink coverage's picture as it was. so Highlight Overprints.
#[test]
fn the_marking_is_the_windows() {
    let folder = Folder::new("19-t-l6b");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    points(&mut bench);
    let (w, other) = (bench.window, bench.session.open_window());
    let on = |limit: u32| {
        (
            Some(COVERAGE),
            Some(format!("Total ink coverage over {limit} %")),
        )
    };
    let switch = || json!({ "id": COVERAGE });
    assert_eq!(state(&bench, w), (None, None), "none at the opening");
    let off = section(&bench, w);
    assert_eq!(
        off,
        [
            "Find",
            "<-> Total ink coverage",
            "<-> Highlight break",
            "<-> Barcodes",
            "<-> Highlight overprints",
            "Simulate",
            "<-> Simulate Flexo",
            "<-> Simulate Misregistration",
        ]
    );

    bench.run("check.pick", switch());
    // Over a picture not yet checked, its status says so, as Highlight Break's does.
    let wait = Some("Total ink coverage: not checked yet".to_string());
    assert_eq!(state(&bench, w), (Some(COVERAGE), wait), "not checked yet");
    bench.drain(&stub);
    assert_eq!(state(&bench, w), on(300));
    assert_eq!(state(&bench, other), (None, None), "the other window");
    assert_eq!(section(&bench, other), off, "the other window's section");
    let settings = |limit: u32| format!("Total ink coverage over [{limit}] %");
    assert_eq!(
        section(&bench, w),
        [
            "Find",
            "<*> Total ink coverage",
            "<-> Highlight break",
            "<-> Barcodes",
            "<-> Highlight overprints",
            "Simulate",
            "<-> Simulate Flexo",
            "<-> Simulate Misregistration",
            &settings(300),
            &format!("(i) {}", note(&bench)),
            "[ ] At Inkspector resolution, 300 ppi",
            "Mark in: Red",
            "Fading [50] %",
        ]
    );

    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    assert_eq!(state(&bench, w), on(300), "another page");
    bench.open(&folder.0.join("inks.pdf"));
    bench.drain(&stub);
    assert_eq!((bench.view().page(), state(&bench, w)), (1, on(300)));

    for (asked, limit) in [(-5, 0), (900, 500)] {
        bench.run("meter.limit", json!({ "percent": asked }));
        bench.drain(&stub);
        assert_eq!(state(&bench, w), on(limit));
        assert!(section(&bench, w).contains(&settings(limit)), "{limit}");
    }
    bench.run("check.pick", switch());
    assert_eq!(state(&bench, w), (None, None), "switched back");

    bench.run("meter.limit", json!({ "percent": 300 }));
    mark(&mut bench, &stub, true);
    let covered = shown(&bench);
    // The dot stands with each ink marked, so the other window has a document too.
    let path = folder.0.join("inks.pdf");
    bench.run_in(other, "file.open", json!({ "path": path }));
    bench.run_in(other, "check.pick", pick(BREAK, true));
    mark_by(&mut bench, &stub, BREAK, true);
    let dot = |bench: &Bench, window: WindowId| {
        let marking = marking(bench.session.view(window)?)?;
        match &marking.marks {
            Marks::Weak(weak) => weak.inks.first().and_then(|(_, dot)| *dot),
            Marks::Over(_) | Marks::Overlap(_) | Marks::Differ(_) => None,
        }
    };
    let weak = |bench: &Bench, shows: &str| {
        // Under 0.8 % no sample is weaker: that the page is clean says nothing.
        let status = match shows {
            "0" | "0.4" | "0.5" => "Highlight break: nothing to mark under 0.8 %".to_string(),
            _ => format!("Highlight break under {shows} %"),
        };
        assert_eq!(state(bench, w), (Some(BREAK), Some(status)));
        let mut lines = section(bench, w);
        lines.retain(|line| !line.starts_with("(i) "));
        assert_eq!(
            lines,
            [
                "Find",
                "<-> Total ink coverage",
                "<*> Highlight break",
                "<-> Barcodes",
                "<-> Highlight overprints",
                "Simulate",
                "<-> Simulate Flexo",
                "<-> Simulate Misregistration",
                &format!("Highlight break under [{shows}] %"),
                "Mark in: Red",
                "Fading [75] %",
            ]
        );
    };
    weak(&bench, "2");
    assert_eq!(dot(&bench, w), Some(5));
    for (asked, shows, sample) in [
        (1.5, "1.5", 3),
        (2.0, "2", 5),
        (0.8, "0.8", 2),
        (0.5, "0.5", 1),
        (0.1, "0.4", 1),
        (60.0, "50", 127),
        (0.0, "0", 0),
        (-1.0, "0", 0),
    ] {
        bench.run("check.dot", json!({ "percent": asked }));
        assert_eq!(dot(&bench, w), Some(sample), "{asked}");
        assert_eq!(dot(&bench, other), Some(sample), "{asked}, the other");
        bench.drain(&stub);
        weak(&bench, shows);
    }
    let calls = stub.calls();
    bench.run("break.color", json!({ "color": "blue" }));
    bench.run("break.fading", json!({ "percent": 100 }));
    bench.drain(&stub);
    assert_eq!(stub.calls(), calls, "no plates for a look");
    let look = marking(bench.view()).expect("marked").look;
    assert_eq!((look.color(255), look.artwork), (Some([0, 70, 255]), 0));
    mark(&mut bench, &stub, true);
    assert!(*shown(&bench) == *covered, "Total ink coverage's own look");

    // Each tool's own: Total ink coverage's look set now leaves Highlight Break's as it is.
    bench.run("coverage.color", json!({ "color": "green" }));
    bench.run("coverage.fading", json!({ "percent": 20 }));
    let looks = [w, other].map(|window| {
        let view = bench.session.view(window).expect("a view");
        let look = marking(view).expect("marked").look;
        (look.color(255).expect("a color"), look.artwork)
    });
    assert_eq!(looks, [([0, 150, 0], 80), ([0, 70, 255], 0)]);
    the_prints_settings(&mut bench, &stub, other);
    the_shifts_settings(&mut bench, &stub);
    the_overlaps_settings(&mut bench, &stub, &folder, other);
    the_repeats_settings(&mut bench, &stub, other);
}

/// Simulate Seamless Print beside the window's tool: its lines, its status of
/// the picture shown, and what is refused.
fn the_repeats_settings(bench: &mut Bench, stub: &Stub, other: WindowId) {
    let w = bench.window;
    let says = |bench: &Bench| {
        let status = bench.session.repeat_status(w)?;
        let texts = bench.registrar.text_tables();
        Some(lines(texts, &Content::Label(status)).concat())
    };
    assert_eq!(says(bench), None);
    let refused = bench.try_run("repeat.lines", json!({ "on": false }));
    assert_eq!(refused.expect_err("off").code, "repeat.off");
    assert!(bench.session.seam_lines(), "the setting as it was");

    bench.run("repeat.on", json!({}));
    assert_eq!(
        says(bench).as_deref(),
        Some("Simulate Seamless Print: not shown yet")
    );
    let by_trim = Some("Simulate Seamless Print: by trim box");
    for tool in [COVERAGE, BREAK, OVERLAP] {
        mark_by(bench, stub, tool, true);
        let (id, status) = state(bench, w);
        assert!(id == Some(tool) && status.is_some(), "{status:?}");
        assert_eq!(says(bench).as_deref(), by_trim, "{tool}");
        let of_tool = section(bench, w);
        assert!(of_tool.contains(&"Fading [40] %".to_string()) || tool != OVERLAP);
    }
    let sizes = "Repeat by: (Trim box) 203.91 × 291.04 mm, Bleed box 209.90 × 297.04 mm, \
                 -Crop box- not in the file, Media box 209.90 × 297.04 mm, Custom drag the sides, By ink…";
    assert_eq!(
        repeat_lines(bench, w),
        [
            "<*> Simulate Seamless Print",
            "----",
            sizes,
            "Copies: (All around), Above and below, Left and right",
            "[ -] Staggered cut",
            "No technical ink: mark the die line's ink Technical in the Inks panel.",
            "[ ] Plate trim",
            "[ ] Overhang",
            "[x] Seam lines",
            "Seam lines: Red"
        ]
    );
    assert_eq!(
        repeat_lines(bench, other),
        ["<-> Simulate Seamless Print"],
        "the other window"
    );
    mark_by(bench, stub, OVERLAP, false);
    assert_eq!(state(bench, w), (None, None));
    assert_eq!(says(bench).as_deref(), by_trim, "with no tool");
    assert_eq!(
        repeat_lines(bench, w)[1],
        sizes,
        "under the icons, no hairline"
    );
    let refused = bench.try_run("repeat.by", json!({ "frame": "crop" }));
    assert_eq!(refused.expect_err("gray").code, "repeat.frame");
    assert_eq!(says(bench).as_deref(), by_trim, "the former");
    bench.run("repeat.on", json!({}));
    bench.drain(stub);
    assert_eq!(says(bench), None);
    assert_eq!(repeat_lines(bench, w), ["<-> Simulate Seamless Print"]);
}

/// Highlight Overprints in the window, Highlight Break in `other`: the lines,
/// the note the tip of Fading; a look of its own, Fading clamped; with one ink shown the status
/// says why nothing is marked, but waits while a file just opened lists no ink yet.
fn the_overlaps_settings(bench: &mut Bench, stub: &Stub, folder: &Folder, other: WindowId) {
    let w = bench.window;
    let says = |bench: &Bench, status: &str| {
        assert_eq!(state(bench, w), (Some(OVERLAP), Some(status.to_string())));
    };
    let look = |bench: &Bench, window: WindowId| {
        let look = marking(bench.session.view(window).expect("a view"));
        let look = look.expect("marked").look;
        (look.color(255).expect("a color"), look.artwork)
    };
    mark_by(bench, stub, OVERLAP, true);
    says(bench, "Highlight overprints");
    assert_eq!(look(bench, w), ([220, 0, 0], 25));
    let note = format!(
        "(i) Checked at view resolution, {} ppi, without edge smoothing. A line one pixel wide \
         may be only the line where overprinting shapes meet or a narrow gap between them: zoom \
         in, and \
         an overlap grows wider. Measure its width there with Tape Measure. Inside an image a \
         strip thinner than a pixel may be missed: zoom in to be sure. Ink under 0.4 % does not \
         count.",
        bench.view().ppi()
    );
    assert_eq!(
        section(bench, w),
        [
            "Find",
            "<-> Total ink coverage",
            "<-> Highlight break",
            "<-> Barcodes",
            "<*> Highlight overprints",
            "Simulate",
            "<-> Simulate Flexo",
            "<-> Simulate Misregistration",
            "Highlight overprints",
            "-",
            "  (o) Do not highlight these places",
            "  Mark in: Red",
            "  Any number of inks",
            "-",
            "  [Add a number of inks]",
            "  Add a number of inks",
            "Fading [75] %",
            &note,
        ]
    );

    bench.run("overlap.color", json!({ "color": "magenta" }));
    for (asked, fading, left) in [(130, 100, 0), (-5, 0, 100), (40, 40, 60)] {
        bench.run("overlap.fading", json!({ "percent": asked }));
        assert_eq!(look(bench, w), ([230, 0, 200], left), "{asked}");
        let line = format!("Fading [{fading}] %");
        assert!(section(bench, w).contains(&line), "{asked}");
    }
    assert_eq!(look(bench, other), ([0, 70, 255], 0), "Highlight Break's");
    mark(bench, stub, true);
    assert_eq!(look(bench, w), ([0, 150, 0], 80), "Total ink coverage's");
    mark_by(bench, stub, OVERLAP, true);
    the_list_of_numbers(bench, stub, other, &note);

    bench.run("ink.alone", json!({ "ink": "Cyan" }));
    bench.drain(stub);
    says(bench, "Highlight overprints: fewer than 2 inks shown");
    let before = bench.view().document();
    bench.open(&folder.file("layers.pdf", &layers_pdf()));
    bench.poll_until(|s| s.view(w).is_some_and(|view| view.document() != before));
    let document = bench.view().document().expect("the other file");
    let information = bench.session.file_info(document);
    assert_eq!(information, Some(&InfoState::Reading), "read later");
    says(bench, "Highlight overprints: not checked yet");
    bench.drain(stub);
    says(bench, "Highlight overprints");
}

/// the list of Highlight Overprints, seven inks shown, "Any" in magenta: its
/// lines, the status and the note after each command; no command draws a plate, and one that alters
/// no color of the look composes nothing; what is refused changes nothing, and the next command
/// done ends its message; the list is every window's; in Russian each number has its form.
fn the_list_of_numbers(bench: &mut Bench, stub: &Stub, other: WindowId, note: &str) {
    let w = bench.window;
    // A row as it was asked for: its number, "" for "Any", its color, its eye.
    type Row<'a> = (&'a str, &'a str, bool);
    let listed = |rows: &[Row<'_>]| -> Vec<String> {
        let mut lines = Vec::new();
        for (inks, color, on) in rows {
            let eye = if *on {
                "  (o) Do not highlight these places"
            } else {
                "  (/) Highlight these places"
            };
            lines.extend([
                "-".to_string(),
                eye.to_string(),
                format!("  Mark in: {color}"),
            ]);
            if inks.is_empty() {
                lines.push("  Any number of inks".to_string());
            } else {
                lines.push(format!("  Number of inks [{inks}] inks"));
                lines.push("  [Remove this number]".to_string());
            }
        }
        lines
    };
    let list = |bench: &Bench, window: WindowId| -> Vec<String> {
        let lines = section(bench, window).into_iter();
        let mut lines: Vec<String> = lines.skip_while(|line| line != "-").collect();
        let add = lines.iter().position(|line| line.contains("[Add a number"));
        lines.truncate(add.expect("the line that adds") - 1);
        lines
    };
    let says = |bench: &Bench| state(bench, w).1.expect("a status");
    let asked = match &marking(bench.view()).expect("marked").marks {
        Marks::Overlap(what) => what.inks.len(),
        _ => 0,
    };
    assert_eq!(asked, 7, "the inks shown");

    let (plain, few) = ("", ": fewer than 9 inks shown");
    let closed = ": every row in its list is hidden";
    let plates = stub.calls();
    let free = "#7426cf";
    let any: Row<'_> = ("", "Magenta", true);
    let hidden: Row<'_> = ("", "Magenta", false);
    // The command, its settings, whether it composes, the rows and the status after it.
    let table: Vec<(&str, Value, bool, Vec<Row<'_>>, &str)> = vec![
        (
            "add",
            json!({}),
            true,
            vec![any, ("2", "Blue", true)],
            plain,
        ),
        (
            "add",
            json!({ "inks": " 04+", "color": "orange" }),
            true,
            vec![any, ("2", "Blue", true), ("4+", "Orange", true)],
            plain,
        ),
        (
            "number",
            json!({ "inks": "2", "to": "9" }),
            true,
            vec![any, ("9", "Blue", true), ("4+", "Orange", true)],
            plain,
        ),
        (
            "number",
            json!({ "inks": "9", "to": " 09 " }),
            false,
            vec![any, ("9", "Blue", true), ("4+", "Orange", true)],
            plain,
        ),
        (
            "color",
            json!({ "color": "#7426CF", "inks": "9" }),
            true,
            vec![any, ("9", free, true), ("4+", "Orange", true)],
            plain,
        ),
        (
            "show",
            json!({ "inks": "4+" }),
            true,
            vec![any, ("9", free, true), ("4+", "Orange", false)],
            plain,
        ),
        (
            "color",
            json!({ "color": "#FF8C00", "inks": "4+" }),
            false,
            vec![any, ("9", free, true), ("4+", "Orange", false)],
            plain,
        ),
        (
            "color",
            json!({ "color": "brown", "inks": "4+" }),
            false,
            vec![any, ("9", free, true), ("4+", "Brown", false)],
            plain,
        ),
        (
            "show",
            json!({}),
            true,
            vec![hidden, ("9", free, true), ("4+", "Brown", false)],
            few,
        ),
        (
            "show",
            json!({ "inks": "9", "on": false }),
            true,
            vec![hidden, ("9", free, false), ("4+", "Brown", false)],
            closed,
        ),
        // A number that is there: no second row, its eye open.
        (
            "add",
            json!({ "inks": "4+" }),
            true,
            vec![hidden, ("9", free, false), ("4+", "Brown", true)],
            plain,
        ),
        (
            "remove",
            json!({ "inks": "4+" }),
            true,
            vec![hidden, ("9", free, false)],
            closed,
        ),
        (
            "color",
            json!({ "color": free }),
            false,
            vec![("", free, false), ("9", free, false)],
            closed,
        ),
        (
            "show",
            json!({ "on": true }),
            true,
            vec![("", free, true), ("9", free, false)],
            plain,
        ),
        (
            "color",
            json!({ "color": "magenta" }),
            true,
            vec![any, ("9", free, false)],
            plain,
        ),
    ];
    for (id, settings, composes, rows, status) in table {
        let at = format!("overlap.{id} {settings}");
        let composites = stub.composites();
        bench.run(&format!("overlap.{id}"), settings);
        bench.session.poll(&bench.jobs);
        for kind in [Kind::Plates, Kind::Ground, Kind::Meter] {
            assert!(bench.session.stops(w, kind).is_empty(), "{at}: {kind:?}");
        }
        assert_eq!(bench.session.busy(), composes, "{at}: a composite");
        bench.drain(stub);
        assert_eq!(stub.composites() > composites, composes, "{at}");
        assert_eq!(stub.calls(), plates, "{at}: a plates call");
        assert_eq!(list(bench, w), listed(&rows), "{at}");
        assert_eq!(says(bench), format!("Highlight overprints{status}"), "{at}");
        let told = section(bench, w).pop().expect("the note");
        let more = told.strip_prefix(note).expect("the note of any number");
        assert!(more.starts_with(" A pixel counts the ink"), "{at}: {more}");
    }

    bench.run("overlap.add", json!({ "inks": "4+" }));
    let rows = list(bench, w);
    let mut refused: Vec<(&str, Value, &str, Option<&str>)> = vec![
        (
            "number",
            json!({ "inks": "9", "to": "4+" }),
            "overlap.twice",
            Some("4+"),
        ),
        (
            "number",
            json!({ "inks": "7", "to": "8" }),
            "overlap.none",
            Some("7"),
        ),
        (
            "color",
            json!({ "color": "red", "inks": "7" }),
            "overlap.none",
            Some("7"),
        ),
        ("show", json!({ "inks": "9+" }), "overlap.none", Some("9+")),
        ("remove", json!({ "inks": "7" }), "overlap.none", Some("7")),
    ];
    let words = [
        "0", "1", "1+", "1000", "99999999", "four", "+4", "4++", "3.5", "-3",
    ];
    for to in words {
        let settings = json!({ "inks": "9", "to": to });
        refused.push(("number", settings, "overlap.inks", None));
    }
    refused.push(("add", json!({ "inks": "1" }), "overlap.inks", None));
    for (id, settings, code, inks) in refused {
        let at = format!("overlap.{id} {settings}");
        let error = bench.try_run(&format!("overlap.{id}"), settings);
        let error = error.expect_err(&at);
        assert_eq!((error.code, error.get("inks")), (code, inks), "{at}");
        bench.session.refuse(w, error);
        assert_eq!(bench.message(), Some(code), "{at}: the reason stays");
        assert_eq!(list(bench, w), rows, "{at}: nothing changed");
        bench.run("overlap.number", json!({ "inks": "9", "to": "9" }));
        assert_eq!(bench.message(), None, "{at}: the next command drops it");
    }
    for color in ["violet", "#12345", "#12345g", "Orange", ""] {
        let error = bench.try_run("overlap.color", json!({ "color": color }));
        let code = error.expect_err(color).code;
        assert_eq!(code, "command.settings", "{color}: refused by the settings");
    }

    bench.run_in(other, "check.pick", pick(OVERLAP, true));
    assert_eq!(list(bench, other), rows, "every window's");
    bench.run_in(other, "check.pick", pick(BREAK, true));

    // In Russian the number picks the form of the word for inks; "4+" takes the default one.
    let russian = |bench: &Bench, text: &Text| {
        let Text::Message { key, args } = text else {
            panic!("a text with its number: {text:?}");
        };
        let texts = bench.registrar.text_tables();
        texts.get(&Language::RUSSIAN, key, args).expect("a text")
    };
    bench.run("overlap.show", json!({ "on": false }));
    bench.run("overlap.number", json!({ "inks": "4+", "to": "21" }));
    bench.drain(stub);
    let few = bench.session.check_status(w).expect("a status");
    assert_eq!(russian(bench, &few), "Оверпринт: показано меньше 21 краски");
    bench.run("overlap.number", json!({ "inks": "21", "to": "4+" }));
    bench.run("overlap.number", json!({ "inks": "9", "to": "3" }));
    let check = bench.session.check(w).expect("the tool");
    let settings = check.settings(&PanelView::new(&bench.session, w));
    let Some(Content::List(rows)) = settings.get(1) else {
        panic!("the list: {settings:?}");
    };
    let cells = rows.iter().flat_map(|row| match row {
        Content::Row { items, .. } => items.as_slice(),
        _ => &[],
    });
    let units = cells.filter_map(|cell| match cell {
        Content::Count { value, unit, .. } => Some((value.as_str(), russian(bench, unit))),
        _ => None,
    });
    let want = [("3", "краски"), ("4+", "красок")].map(|(inks, unit)| (inks, unit.to_string()));
    assert_eq!(units.collect::<Vec<_>>(), want);
    bench.run("overlap.show", json!({ "on": true }));

    bench.run("overlap.remove", json!({ "inks": "4+" }));
    bench.run("overlap.remove", json!({ "inks": "3" }));
    bench.drain(stub);
    assert_eq!(list(bench, w), listed(&[any]));
    assert_eq!(
        section(bench, w).pop().as_deref(),
        Some(note),
        "\"Any\" alone"
    );
}

/// Simulate Flexo in the window, Highlight Break in `other`: the lines of its
/// settings at every order of the three numbers, the minimum dot one with Highlight Break's; a
/// number that does not fit is refused, the former kept; the graph folded keeps its part.
fn the_prints_settings(bench: &mut Bench, stub: &Stub, other: WindowId) {
    let w = bench.window;
    bench.run("check.dot", json!({ "percent": 2 }));
    mark_by(bench, stub, FLEXO, true);
    // The numbers as their fields show them, a disabled one as (-5-), then the graph's lines.
    let lines = |[dot, prints, range]: [&str; 3], graph: &[&str]| -> Vec<String> {
        let note = "(i) Roughly how the highlights will print; not a proof. An ink printed by \
                    offset loses its highlights here too. Shown without edge smoothing. Not for \
                    files already screened (halftoned). Take the curve of the printing itself, \
                    not the one that corrects the plates.";
        let palette = [
            "Find",
            "<-> Total ink coverage",
            "<-> Highlight break",
            "<-> Barcodes",
            "<-> Highlight overprints",
            "Simulate",
            "<*> Simulate Flexo",
            "<-> Simulate Misregistration",
            "Simulate Flexo",
            "[Load Curve…]",
            "no curve loaded",
            "[ -] Compensated plates",
        ];
        (palette.map(String::from).into_iter())
            .chain([
                format!("Minimum dot {dot} %"),
                note.to_string(),
                format!("[x-] Prints at {prints} %"),
                format!("Gain up to {range} %"),
            ])
            .chain(graph.iter().map(|line| line.to_string()))
            .chain(["Holds for every printing ink shown.".to_string()])
            .collect()
    };
    let name = "  / Ink on the print by ink in the file, 0 to";
    let [light, whole] = [("0–20 %", 20), ("0–100 %", 100)].map(|(part, most)| {
        [
            "v Graph".into(),
            format!("  Graph: ({part})"),
            format!("{name} {most}"),
        ]
    });
    let light: Vec<&str> = light.iter().map(String::as_str).collect();
    let whole: Vec<&str> = whole.iter().map(String::as_str).collect();
    let says = |bench: &Bench, numbers: &str| {
        let status = Some(format!("Simulate Flexo: {numbers}"));
        assert_eq!(state(bench, w), (Some(FLEXO), status));
    };
    for (dot, fields, status) in [
        (
            2.0,
            ["[2]", "[5]", "[50]"],
            "numbers, minimum dot 2 %, prints at 5 %",
        ),
        (
            6.0,
            ["[6]", "[6]", "[50]"],
            "numbers, minimum dot 6 %, prints at 6 %",
        ),
        (
            2.0,
            ["[2]", "[5]", "[50]"],
            "numbers, minimum dot 2 %, prints at 5 %",
        ),
        (0.0, ["[0]", "(-5-)", "(-50-)"], "no minimum dot"),
        (
            50.0,
            ["[50]", "(-50-)", "[50]"],
            "numbers, minimum dot 50 %, prints at 50 %",
        ),
        (
            2.0,
            ["[2]", "[5]", "[50]"],
            "numbers, minimum dot 2 %, prints at 5 %",
        ),
    ] {
        bench.run("check.dot", json!({ "percent": dot }));
        bench.drain(stub);
        assert_eq!(section(bench, w), lines(fields, &light), "at {dot}");
        let shared = format!("Highlight break under {} %", fields[0]);
        assert!(section(bench, other).contains(&shared), "{dot}, the other");
        says(bench, status);
    }

    // What a window shows when a command is refused: the reason, until a number fits.
    let refused = |bench: &mut Bench, id: &str, percent: f64| {
        let error = bench.try_run(id, json!({ "percent": percent }));
        let error = error.expect_err("out of order");
        bench.session.refuse(w, error.clone());
        let limits = ["least", "most"].map(|name| error.get(name).map(str::to_string));
        (error.code, limits)
    };
    let of = |least: &str, most: Option<&str>| [Some(least.to_string()), most.map(String::from)];
    let before = shown(bench);
    for (id, percent, limits) in [
        ("flexo.prints", 1.9, of("2", Some("49.9"))),
        ("flexo.prints", 50.0, of("2", Some("49.9"))),
        ("flexo.range", 5.0, of("5.1", None)),
        ("flexo.range", 100.1, of("5.1", None)),
    ] {
        assert_eq!(refused(bench, id, percent), (id, limits), "{percent}");
        bench.drain(stub);
        assert_eq!(bench.message(), Some(id), "the reason stays");
        assert_eq!(section(bench, w), lines(["[2]", "[5]", "[50]"], &light));
        assert!(Arc::ptr_eq(&shown(bench), &before), "the former picture");
    }
    bench.run("flexo.prints", json!({ "percent": 5 }));
    assert_eq!(bench.message(), None, "a good number drops it");

    bench.run("check.dot", json!({ "percent": 50 }));
    let none = [None, None];
    assert_eq!(refused(bench, "flexo.prints", 50.0), ("flexo.none", none));
    let limits = of("50.1", None);
    assert_eq!(refused(bench, "flexo.range", 50.0), ("flexo.range", limits));
    bench.run("flexo.range", json!({ "percent": 60 }));
    assert_eq!(section(bench, w), lines(["[50]", "[50]", "[60]"], &light));

    bench.run("flexo.graph", json!({ "whole": true }));
    assert_eq!(section(bench, w), lines(["[50]", "[50]", "[60]"], &whole));
    bench.run("flexo.graph", json!({ "open": false }));
    let folded = lines(["[50]", "[50]", "[60]"], &["> Graph"]);
    assert_eq!(section(bench, w), folded);
    mark_by(bench, stub, FLEXO, false);
    mark_by(bench, stub, BREAK, true);
    mark_by(bench, stub, FLEXO, true);
    assert_eq!(section(bench, w), folded, "no setting is lost");
    bench.run("flexo.graph", json!({ "open": true }));
    assert_eq!(section(bench, w), lines(["[50]", "[50]", "[60]"], &whole));
}

/// Simulate Misregistration in the window: its lines with the hint of each
/// case, its status in three forms, in the window's unit; every tool's numbers stand while another
/// is on; a distance out of 0 to 10 mm is refused, the former one, its picture and the reason
/// staying until a good one.
fn the_shifts_settings(bench: &mut Bench, stub: &Stub) {
    let w = bench.window;
    let says = |bench: &Bench, status: &str| {
        let status = format!("Simulate Misregistration: {status}");
        assert_eq!(state(bench, w), (Some(MISREGISTRATION), Some(status)));
    };
    let lines = |apart: &str, between: &str, hint: &str| -> Vec<String> {
        let palette = [
            "Find",
            "<-> Total ink coverage",
            "<-> Highlight break",
            "<-> Barcodes",
            "<-> Highlight overprints",
            "Simulate",
            "<-> Simulate Flexo",
            "<*> Simulate Misregistration",
            "Simulate Misregistration",
        ];
        let between = format!("Between two inks: a tolerance of {between} here.");
        let apart = format!("Misregistration up to {apart}");
        let own = [&apart, &between, "[Shift Again]", "try about ten", hint];
        palette.into_iter().chain(own).map(String::from).collect()
    };
    let metric =
        |apart: &str, hint: &str| lines(&format!("[{apart}] mm"), "±0.1 mm per ink is 0.2", hint);
    let small = "At this zoom the shift is under a pixel: zoom in where two inks meet.";
    let measure = "Measure a trap with Tape Measure.";
    let one = "One ink is shown: it has nothing to part from.";

    mark_by(bench, stub, FLEXO, true);
    let prints = section(bench, w);
    mark_by(bench, stub, MISREGISTRATION, true);
    assert_eq!(section(bench, w), metric("0.2", small), "at Fit");
    says(bench, "up to 0.20 mm, under a pixel at this zoom");
    bench.run("misregistration.apart", json!({ "apart": 4 }));
    assert_eq!(section(bench, w), metric("4", measure));
    says(bench, "not shown yet");
    bench.drain(stub);
    says(bench, "up to 4.00 mm");
    mark_by(bench, stub, FLEXO, true);
    assert_eq!(section(bench, w), prints, "Flexo's numbers");
    mark_by(bench, stub, MISREGISTRATION, true);
    assert_eq!(section(bench, w), metric("4", measure), "its own");
    bench.run("ink.alone", json!({ "ink": "Cyan" }));
    bench.drain(stub);
    assert_eq!(section(bench, w), metric("4", one));
    bench.run("ink.all", json!({}));
    bench.drain(stub);

    let before = shown(bench);
    for (apart, units, most) in [
        (10.01, "mm", "10"),
        (-0.1, "mm", "10"),
        (0.3938, "in", "0.3937"),
    ] {
        let asked = json!({ "apart": apart, "units": units });
        let error = bench.try_run("misregistration.apart", asked);
        let error = error.expect_err("out of the bounds");
        let said = ["most", "unit"].map(|name| error.get(name).map(str::to_string));
        assert_eq!(said, [Some(most.to_string()), Some(units.to_string())]);
        bench.session.refuse(w, error);
        bench.drain(stub);
        assert_eq!(bench.message(), Some("misregistration.apart"), "{apart}");
        assert_eq!(section(bench, w), metric("4", measure), "{apart}");
        assert!(Arc::ptr_eq(&shown(bench), &before), "{apart}: the picture");
    }
    bench.run("view.units", json!({ "unit": "in" }));
    bench.run(
        "misregistration.apart",
        json!({ "apart": 0.0080, "units": "in" }),
    );
    assert_eq!(bench.message(), None, "a good number drops it");
    bench.drain(stub);
    says(bench, "up to 0.0080 in, under a pixel at this zoom");
    bench.run(
        "misregistration.apart",
        json!({ "apart": 0.1, "units": "in" }),
    );
    bench.drain(stub);
    says(bench, "up to 0.1000 in");
    let inches = lines("[0.1] in", "±0.004 in per ink is 0.008", measure);
    assert_eq!(section(bench, w), inches);
    bench.run("view.units", json!({ "unit": "mm" }));
    bench.drain(stub);
}


struct Stubs;

struct StubCheck(CheckSpec);

impl Check for StubCheck {
    fn spec(&self) -> CheckSpec {
        self.0
    }

    fn settings(&self, _: &PanelView<'_>) -> Vec<Content> {
        vec![Content::Note(Text::Plain(format!(
            "{}: settings",
            self.0.id
        )))]
    }

    fn status(&self, _: &PanelView<'_>) -> Text {
        Text::Plain(format!("{}: status", self.0.id))
    }
}

impl Extension for Stubs {
    fn name(&self) -> &'static str {
        "stubs"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        for (id, group) in [
            ("test.print", CheckGroup::Simulate),
            ("test.thin", CheckGroup::Find),
        ] {
            let icon = Icon("M4 4H20V20H4Z");
            r.check(Arc::new(StubCheck(CheckSpec { id, group, icon })))?;
        }
        r.texts(
            Language::ENGLISH,
            "check-test-print = Test print\ncheck-test-thin = Test thin\n",
        )
    }
}

/// at most one quality control tool is on. The palette's order is by
/// group, whatever the order of registration; a tool picked takes the former's place in the
/// section, in the status line and on the page; `on: false` for a tool that is not on and an
/// unknown id change nothing; without `on` a tool is switched.
#[test]
fn one_check_at_a_time() {
    let folder = Folder::new("135-t-q1");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    (bench.registrar.add(&Stubs)).expect("the stubs register");
    points(&mut bench);
    let w = bench.window;
    let plain = shown(&bench);
    // The palette with the tool `on` on, then `below`.
    let drawn = |on: &str, below: &[String]| -> Vec<String> {
        let item = |name: &str| format!("<{}> {name}", if name == on { "*" } else { "-" });
        let palette = [
            "Find".to_string(),
            item("Total ink coverage"),
            item("Highlight break"),
            item("Barcodes"),
            item("Highlight overprints"),
            item("Test thin"),
            "Simulate".to_string(),
            item("Simulate Flexo"),
            item("Simulate Misregistration"),
            item("Test print"),
        ];
        palette.into_iter().chain(below.iter().cloned()).collect()
    };
    assert_eq!(state(&bench, w), (None, None), "none on at the start");
    assert_eq!(section(&bench, w), drawn("", &[]));

    let picked = |bench: &mut Bench, settings: Value| {
        bench.run("check.pick", settings);
        bench.drain(&stub);
    };
    picked(&mut bench, pick(COVERAGE, true));
    let below = [
        "Total ink coverage over [300] %",
        &format!("(i) {}", note(&bench)),
        "[ ] At Inkspector resolution, 300 ppi",
        "Mark in: Red",
        "Fading [50] %",
    ]
    .map(String::from);
    assert_eq!(section(&bench, w), drawn("Total ink coverage", &below));
    assert!(*shown(&bench) != *plain, "the places are marked");

    let thin = (Some("test.thin"), Some("test.thin: status".to_string()));
    picked(&mut bench, pick("test.thin", true));
    assert_eq!(state(&bench, w), thin, "in the former's place");
    let below = ["test.thin: settings"].map(String::from);
    assert_eq!(section(&bench, w), drawn("Test thin", &below));
    assert!(*shown(&bench) == *plain, "the former's marks are gone");

    picked(&mut bench, pick(COVERAGE, false));
    assert_eq!(state(&bench, w), thin, "off for a tool that is not on");

    let switch = json!({ "id": "test.thin" });
    picked(&mut bench, switch.clone());
    assert_eq!(state(&bench, w), (None, None), "switched off");
    picked(&mut bench, switch);
    assert_eq!(state(&bench, w), thin, "switched on");

    let unknown = bench.try_run("check.pick", pick("test.nobody", true));
    let error = unknown.expect_err("an id nobody registered");
    assert_eq!(
        (error.code, error.get("id")),
        ("check.unknown", Some("test.nobody"))
    );
    assert_eq!(state(&bench, w), thin, "after the refusal");
}

/// the color of each tool's marks set by its picker's run, a color of the
/// user's own, then a ready one: its picker gives it back under the tool's own name, and the
/// tool's look takes its bytes: the coverage's composite, the break's look, the gauge's band, the
/// seam lines and the layout's faults.
#[test]
fn a_mark_color_of_any_tool() {
    let folder = Folder::new("164-t-p2");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    points(&mut bench);
    mark(&mut bench, &stub, false);
    let plain = shown(&bench);
    mark(&mut bench, &stub, true);
    let w = bench.window;
    bench.run("tool.pick", json!({ "id": GAUGE }));
    let band = json!({ "page": 1, "from_x": 100.0, "from_y": 400.0, "to_x": 100.0, "to_y": 380.0 });
    bench.run("gauge.set", band);
    let tools = [
        ("coverage.color", "Total Ink Coverage"),
        ("break.color", "Highlight Break"),
        ("gauge.color", "Size Gauge"),
        ("repeat.color", "Simulate Seamless Print: Seam Lines"),
    ];
    for color in [MarkColor::new([0x74, 0x26, 0xcf]), MarkColor::READY[4]] {
        let rgb = color.rgb();
        for (id, title) in tools {
            let command = Invocation {
                id: id.to_string(),
                settings: json!({}),
            };
            let pick = bench.session.mark_pick(&command).expect(id);
            let run = pick.run(color);
            bench.run(&run.id, run.settings);
            let pick = bench.session.mark_pick(&command).expect(id);
            let texts = bench.registrar.text_tables();
            let named = lines(texts, &Content::Label(pick.title)).concat();
            assert_eq!((pick.color, named.as_str()), (color, title), "{id}");
        }
        let at = color.name();
        bench.drain(&stub);
        let want = marked_by(&plain, 300, &ALL, rgb, dimmed);
        assert!(shown(&bench).rgba == want, "{at}: the coverage's marks");
        let artwork = crate::session::quality::artwork(break_fading(&bench));
        let look = Look::one(rgb, artwork);
        assert_eq!(marks_look(&bench, BREAK), look, "{at}: the break's");
        let tool = bench.registrar.make_tool(GAUGE).expect("the gauge");
        let mut out = Overlay::default();
        tool.overlay(&ToolView::new(&bench.session, w), &mut out);
        let style = out.marks.iter().find_map(|mark| match mark.shape {
            Shape::Band { .. } => Some(mark.style),
            _ => None,
        });
        assert_eq!(style, Some(Style::Color(rgb)), "{at}: the gauge's band");
        bench.run("repeat.on", json!({ "on": true }));
        assert_eq!(bench.session.seams(w), Some(rgb), "{at}: the seam lines");
        let effect = bench.session.repeat_effect(bench.view());
        let faults = effect.expect("the repeat in effect").repeat.faults;
        assert_eq!(faults, Some(rgb), "{at}: the layout's faults");
        bench.run("repeat.on", json!({ "on": false }));
    }
}

/// The swatches of marks' colors in a content, each the swatch's color and its run: every option
/// of a [`Content::Colors`]. Every option of a `Colors` is one; a `Colors` of more options than one
/// is told.
fn swatches(content: &Content, out: &mut Vec<([u8; 3], Invocation)>) {
    let mut walk = |one: &Content| swatches(one, out);
    match content {
        Content::Colors {
            before, options, ..
        } => {
            assert_eq!(options.len(), 1, "one swatch: {options:?}");
            let (_, rgb, run) = &options[0];
            assert_eq!(run.id, MARK_PICKER, "the swatch opens the picker");
            if let Some(before) = before {
                walk(before);
            }
            out.push((*rgb, run.clone()));
        }
        Content::List(items)
        | Content::Row { items, .. }
        | Content::Sortable { rows: items, .. } => {
            items.iter().for_each(walk);
        }
        Content::Line(first, second) => {
            walk(first);
            walk(second);
        }
        Content::Bar {
            needed,
            last,
            under,
        } => {
            needed
                .iter()
                .chain(last.as_deref())
                .chain(under)
                .for_each(walk);
        }
        Content::Group { side, content, .. } => {
            side.as_deref()
                .into_iter()
                .chain([&**content])
                .for_each(walk);
        }
        Content::Tipped {
            remove: Some(remove),
            ..
        } => walk(remove),
        Content::Setting { control, .. } => walk(control),
        Content::Tree(nodes) => {
            for node in nodes {
                walk(&node.content);
                walk(&Content::Tree(node.children.clone()));
            }
        }
        _ => {}
    }
}

/// with a document,
/// each Quality Control tool on in turn with Simulate Seamless Print, then each tool in hand, every
/// mark's color in the sections and in the bar is one swatch opening the picker, whose color is the
/// swatch's; none runs a color's command itself; each of the five colors is met.
#[test]
fn every_mark_color_is_one_swatch() {
    let folder = Folder::new("164-t-p1");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    (bench.registrar)
        .give_points(&mut bench.session)
        .expect("View's points hold");
    let w = bench.window;
    let colors = [
        "coverage.color",
        "break.color",
        "gauge.color",
        "repeat.color",
        "overlap.color",
    ];
    let mut met = Vec::new();
    let mut seen = |bench: &Bench, contents: Vec<Content>| {
        let mut found = Vec::new();
        for content in &contents {
            swatches(content, &mut found);
        }
        for (rgb, run) in found {
            let command = Invocation {
                id: run.settings["id"]
                    .as_str()
                    .expect("the command")
                    .to_string(),
                settings: run.settings["settings"].clone(),
            };
            let pick = bench.session.mark_pick(&command);
            let pick = pick.unwrap_or_else(|| panic!("a picker for {command:?}"));
            assert_eq!(pick.color.rgb(), rgb, "{command:?}: the swatch's color");
            met.push(command.id);
        }
    };
    let sections = |bench: &Bench| -> Vec<Content> {
        let panels = bench.registrar.panels();
        let content = |(_, panel): (_, &dyn crate::Panel)| {
            let id = panel.spec().id;
            panel.content(&PanelView::new(&bench.session, w).of(id))
        };
        panels.map(content).collect()
    };
    bench.run("repeat.on", json!({ "on": true }));
    let checks: Vec<&str> = bench.session.checks().map(|c| c.spec().id).collect();
    for id in checks {
        bench.run("check.pick", pick(id, true));
        seen(&bench, sections(&bench));
    }
    // Align by Points needs a second file linked with this one, and Rotate to Angle a page that is not
    // repeated; the strips of both have no color.
    let tools = bench.registrar.tools().map(|(_, spec)| spec.id);
    let tools: Vec<&str> = tools
        .filter(|id| {
            ![crate::LINK_POINTS, crate::TURN_TO]
                .map(|of| of.as_str())
                .contains(id)
        })
        .collect();
    for id in tools {
        bench.run("tool.pick", json!({ "id": id }));
        let tool = bench.registrar.make_tool(id).expect("the tool");
        let bar = tool.options(&ToolView::new(&bench.session, w));
        seen(&bench, bar.into_iter().collect());
    }
    met.sort();
    met.dedup();
    let mut all = colors.map(String::from).to_vec();
    all.sort();
    assert_eq!(met, all, "each color is met");
}

/// `marks_settings_from_before`: a session whose
/// store, read after the extensions registered as the application reads it, holds the keys Total
/// ink coverage, Highlight Break and Highlight Overprints kept before they became extensions, each
/// off its default, shows the old values and keeps only the extensions' entries.
#[test]
fn marks_settings_from_before() {
    let folder = Folder::new("82-marks-before");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    // The extensions registered first, then the store read, as the application starts.
    points(&mut bench);
    let w = bench.window;
    let mut stored: Value =
        serde_json::from_str(&crate::Arrangement::defaults(&[]).to_json()).expect("the defaults");
    let rows = json!([{ "inks": "3", "color": "magenta", "on": false }]);
    for (key, value) in [
        ("coverage_color", json!("blue")),
        ("coverage_fading", json!(20)),
        ("coverage_limit", json!(280)),
        ("break_color", json!("green")),
        ("break_fading", json!(40)),
        ("overlap_color", json!("#7426cf")),
        ("overlap_fading", json!(60)),
        ("overlap_any", json!(false)),
        ("overlap_inks", rows.clone()),
    ] {
        stored[key] = value;
    }
    let read = crate::Arrangement::from_json(&stored.to_string()).expect("the old form");
    bench.session.set_start_arrangement(read);

    let artwork = crate::session::quality::artwork;
    let [_, green, blue, magenta, ..] = MarkColor::READY.map(MarkColor::rgb);
    assert_eq!(marks_look(&bench, COVERAGE), Look::one(blue, artwork(20)));
    assert_eq!(marks_look(&bench, BREAK), Look::one(green, artwork(40)));
    // "Any" off and the one row hidden: nothing is marked, and Fading is kept.
    let none = Look::table([None; 256], artwork(60));
    assert_eq!(marks_look(&bench, OVERLAP), none, "Highlight Overprints");
    let picked = |bench: &Bench, settings: Value| {
        let command = Invocation {
            id: "overlap.color".to_string(),
            settings,
        };
        bench
            .session
            .mark_pick(&command)
            .map(|pick| pick.color.rgb())
    };
    assert_eq!(picked(&bench, json!({})), Some([0x74, 0x26, 0xcf]), "Any's");
    assert_eq!(
        picked(&bench, json!({ "inks": "3" })),
        Some(magenta),
        "the row's"
    );
    bench.run("check.pick", pick(COVERAGE, true));
    bench.drain(&stub);
    let limit = "Total ink coverage over [280] %".to_string();
    assert!(section(&bench, w).contains(&limit), "the limit");

    let kept: Value =
        serde_json::from_str(&bench.session.start_arrangement().to_json()).expect("the store");
    let entries = json!({
        "view.coverage": { "color": "blue", "fading": 20, "limit": 280 },
        "view.break": { "color": "green", "fading": 40 },
        "view.overlap": { "color": "#7426cf", "fading": 60, "any": false, "inks": rows },
    });
    assert_eq!(
        kept["extension_settings"], entries,
        "the extensions' entries"
    );
    for (key, _) in stored.as_object().expect("an object") {
        let old = key.starts_with("coverage_")
            || key.starts_with("break_")
            || key.starts_with("overlap_");
        assert!(
            !(old && kept.get(key).is_some()),
            "{key}: never written again"
        );
    }

    // the check of the whole page is in the entry while it is on, a new limit keeps
    // it, and it is read back.
    let coverage = |bench: &Bench| {
        let kept: Value =
            serde_json::from_str(&bench.session.start_arrangement().to_json()).expect("the store");
        kept["extension_settings"]["view.coverage"].clone()
    };
    bench.run("coverage.measured", json!({ "on": true }));
    bench.run("meter.limit", json!({ "percent": 270 }));
    let on = json!({ "color": "blue", "fading": 20, "limit": 270, "measured": true });
    assert_eq!(coverage(&bench), on, "the check on");
    assert!(ifpdf_view_marks::CoverageSettings::read(&on).measured);
    bench.run("coverage.measured", json!({}));
    let off = json!({ "color": "blue", "fading": 20, "limit": 270 });
    assert_eq!(coverage(&bench), off, "switched off");
}



const MEASURED: u32 = 72;
const BLOCKS: usize = 12;
/// The strip's column of the page at the measurement's ppi.
const STRIP: u32 = 301;

/// `stub`'s pages in one light tint, but for a strip one pixel wide, over every limit, in the
/// plates of the measurement's ppi alone: at any other it is lost in what surrounds it. The call of
/// the block `fails` fails.
struct Strip {
    stub: Arc<Stub>,
    fails: Mutex<Option<Region>>,
}

impl Render for Strip {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        let mut tiles = self.stub.plates(document, request)?;
        let measured = request.ppi == MEASURED;
        if measured && *self.fails.lock().unwrap() == Some(request.region) {
            return Err(DrawError::Refused {
                code: "draw.page",
                message: "the block fails".into(),
            });
        }
        for tile in &mut tiles {
            let columns = tile.region.x..tile.region.x + tile.region.width;
            let row: Vec<u8> = columns
                .map(|x| if measured && x == STRIP { 255 } else { 10 })
                .collect();
            for plate in &mut tile.plates {
                plate.samples = row.repeat(tile.region.height as usize).into();
            }
        }
        Ok(tiles)
    }

    fn composite(
        &self,
        d: &Document,
        tile: &Tile,
        i: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.stub.composite(d, tile, i)
    }

    fn tints(&self, d: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.stub.tints(d, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        self.stub.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.stub.to_lab(color)
    }

    fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        self.stub.size(d, page)
    }

    fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.stub.raster(d, page, ppi)
    }

    fn boxes(&self, d: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        self.stub.boxes(d, page)
    }
}

/// A bench of three pages of [`Strip`] at Fit, the tool on by the view's tiles, drained, the
/// stub's gates closed after it; the check's blocks one tile a side, nothing of it begun.
fn strip_bench(name: &str) -> (Bench, Arc<Stub>, Arc<Strip>, Folder) {
    let folder = Folder::new(name);
    let stub = super::breaks::gated();
    let strip = Arc::new(Strip {
        stub: Arc::clone(&stub),
        fails: Mutex::default(),
    });
    let mut bench = Bench::new(Arc::clone(&strip) as Arc<dyn Render>, 4);
    points(&mut bench);
    (bench.session).set_prepare_memory(3 * crate::PREPARE_CALL_BYTES);
    (bench.session).set_check_blocks(TILE_SIDE, [1 << 20, 1 << 24]);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.run("meter.ppi", json!({ "ppi": MEASURED }));
    bench.open(&folder.file("a.pdf", &pdf(&[[595, 842]; 3])));
    bench.drain(&stub);
    // A call stopped comes back as stopped.
    stub.mode.store(5, Ordering::SeqCst);
    mark(&mut bench, &stub, true);
    (bench, stub, strip, folder)
}

/// Whether the window's marking reads a page's sums.
fn sums(bench: &Bench) -> bool {
    marking(bench.view()).is_some_and(|marking| match &marking.marks {
        Marks::Over(over) => over.sums.is_some(),
        Marks::Weak(_) | Marks::Overlap(_) | Marks::Differ(_) => false,
    })
}

/// What the core tells the tool of the check of a window's page.
fn check_state(bench: &Bench, window: WindowId) -> PageState {
    let check = bench.session.page_check(window);
    check.expect("the setting is on").state
}

/// The calls of the check so far, by index: those of a block of one tile at the measurement's ppi.
fn blocks(stub: &Stub) -> Vec<usize> {
    let block = |index: &usize| {
        let (_, ppi, region) = stub.call(*index);
        ppi == MEASURED && region.width <= TILE_SIDE && region.height <= TILE_SIDE
    };
    (0..stub.calls()).filter(block).collect()
}

/// The calls of the check whose gates are shut and that were not stopped.
fn flying(stub: &Stub) -> Vec<usize> {
    let mut calls = blocks(stub);
    calls.retain(|index| stub.shut(*index) && !stub.canceled(*index));
    calls
}

/// Polls, every other call let go, until `count` calls of the check stand at their gates and nothing
/// else runs; `look` after each poll.
fn check_flies(bench: &mut Bench, stub: &Stub, count: usize, mut look: impl FnMut(&Bench)) {
    let mut start = crate::hang_tests::start();
    loop {
        // Counted first: a call of the check that comes between the two is not taken for another's.
        let calls = stub.calls();
        let blocks = flying(stub);
        for index in (0..calls).filter(|index| !blocks.contains(index)) {
            stub.open(index);
        }
        stub.open_composites();
        bench.session.poll(&bench.jobs);
        look(bench);
        let alone = bench
            .session
            .running
            .iter()
            .all(|job| job.kind == Kind::Coverage);
        if alone && bench.session.running.len() == count && flying(stub).len() == count {
            return;
        }
        start.polled(&bench.session, "the calls of the check fly");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// An unmarked picture as the tool marks it: faded, and with the page's `sums` red where a pixel
/// holds a part of the strip.
fn stripped(bare: &ViewImage, sums: bool) -> Vec<u8> {
    let (p, q) = (bare.ppi, MEASURED);
    let holds = |x: u32| sums && x * q / p <= STRIP && STRIP < ((x + 1) * q).div_ceil(p);
    let mut out = bare.rgba.clone();
    let pixels = out.as_chunks_mut::<4>().0.iter_mut();
    for ([r, g, b, _], (x, _)) in pixels.zip(places(bare.region)) {
        [*r, *g, *b] = if holds(x) { OVER } else { dimmed([*r, *g, *b]) };
    }
    out
}

/// a strip the view's tiles lose is marked once the whole page is checked, all
/// at once: at every poll the picture is the one with the setting off or the one of the sums, and the
/// words say "checked" of the second alone. The poll that takes the last block starts it. The strip
/// stays marked at a zoom under and over the measurement's ppi, as the Inkspector reads it there.
#[test]
fn a_page_is_marked_at_the_measurement_resolution() {
    let (mut bench, stub, _strip, _folder) = strip_bench("19-p3-t2");
    let w = bench.window;
    let tiles = shown(&bench);
    mark(&mut bench, &stub, false);
    let bare = shown(&bench);
    mark(&mut bench, &stub, true);
    let (off, on) = (stripped(&bare, false), stripped(&bare, true));
    assert!(
        tiles.rgba == off && off != on,
        "the view's tiles lose the strip"
    );

    let words = |bench: &Bench| state(bench, w).1.expect("a status");
    let done = "Total ink coverage over 300 % at 72 ppi";
    let look = |bench: &Bench| {
        let image = shown(bench);
        let checked = words(bench) == done;
        assert_eq!(check_state(bench, w) == PageState::Shown, checked);
        assert!(
            image.rgba == if checked { &on[..] } else { &off[..] },
            "{}",
            words(bench)
        );
        checked
    };
    bench.run("coverage.measured", json!({}));
    for left in (1..=BLOCKS).rev() {
        check_flies(&mut bench, &stub, left.min(3), |bench| {
            assert!(!look(bench))
        });
        let percent = (BLOCKS - left) * 100 / BLOCKS;
        let want = format!("Total ink coverage over 300 %: checking at 72 ppi, {percent} %");
        assert_eq!(words(&bench), want);
        stub.composites_gated.store(left == 1, Ordering::SeqCst);
        bench.release(&stub, flying(&stub)[0]);
        assert!(!look(&bench), "{left} left");
    }
    assert!(sums(&bench), "in use at once");
    let composites = bench.session.stops(w, Kind::Composite);
    assert_eq!(composites.len(), 1, "one poll starts the composite");
    stub.composites_gated.store(false, Ordering::SeqCst);
    let mut start = crate::hang_tests::start();
    while !look(&bench) {
        stub.open_composites();
        bench.session.poll(&bench.jobs);
        if look(&bench) {
            break;
        }
        start.polled(&bench.session, "the marks of the sums come");
    }
    bench.drain(&stub);

    let calls = blocks(&stub).len();
    for (scale, over) in [(0.8, false), (2.0, true)] {
        bench.run("view.zoom.set", json!({ "scale": scale }));
        mark(&mut bench, &stub, false);
        let bare = shown(&bench);
        assert!(bare.ppi != MEASURED && (bare.ppi > MEASURED) == over);
        mark(&mut bench, &stub, true);
        let want = stripped(&bare, true);
        assert!(want != stripped(&bare, false), "the strip is on the screen");
        assert!(shown(&bench).rgba == want, "at {} ppi", bare.ppi);
        assert_eq!(check_state(&bench, w), PageState::Shown);
    }
    assert_eq!(blocks(&stub).len(), calls, "no zoom checks again");

    for (left, over) in [(STRIP - 4, true), (STRIP + 4, false)] {
        let area = json!({ "page": 1, "left": left, "right": left + 8, "bottom": 400, "top": 420 });
        bench.run("meter.area", area);
        bench.drain(&stub);
        let read = bench.view().meter().readings[0].total_max;
        assert_eq!(100 * read > 255 * 300, over, "an area from {left}: {read}");
    }
}

/// Polls, opening every gate, until the map and the level ahead's second level ask; each engine call
/// from now on by the kind of the job that made it, told by its ppi: `c` the check's, at the first of the
/// three, `L` the first level's, `n` the next one's; `r` the ring's, `s` a search's, `m` the map's.
/// `then` after each poll.
fn calls_at_rest(
    bench: &mut Bench,
    stub: &Stub,
    [checked, low, high]: [u32; 3],
    mut then: impl FnMut(&mut Bench),
) -> String {
    let (w, from) = (bench.window, stub.calls());
    let mut labels = String::new();
    let mut start = crate::hang_tests::start();
    while !(labels.contains('m') && labels.contains('n')) {
        // Before the poll: it alone lets an ended job go, and a call whose gate opened in the last
        // round may have ended its job since.
        let runs = |kind: Kind| !bench.session.stops(w, kind).is_empty();
        while from + labels.len() < stub.calls() {
            let (_, ppi, _) = stub.call(from + labels.len());
            labels.push(match ppi {
                _ if ppi == checked && runs(Kind::Coverage) => 'c',
                _ if ppi == low && runs(Kind::Prepare) => 'L',
                _ if ppi == high && runs(Kind::Prepare) => 'n',
                _ if runs(Kind::Around) => 'r',
                _ if runs(Kind::Search) => 's',
                _ if runs(Kind::Map) => 'm',
                _ => '?',
            });
        }
        bench.session.poll(&bench.jobs);
        then(bench);
        // Kinds that wait for each other leave no job and no wake.
        start.polled(&bench.session, "the map and the next level come");
        stub.open_all();
        stub.open_composites();
        std::thread::sleep(Duration::from_millis(1));
    }
    labels
}

/// The kinds of `labels` in the order each comes first.
fn firsts(labels: &str) -> String {
    let mut firsts = String::new();
    for kind in labels.chars() {
        if !firsts.contains(kind) {
            firsts.push(kind);
        }
    }
    firsts
}

/// the order of the work at rest. With a search that comes due once the level `L` is drawn: `L`,
/// the ring, the check, the search, the map, the next level, the ring's last piece ended before the
/// check's first call. With one due from the start: the check, the search, `L`, the ring. With none,
/// which would hold the map itself, the map still comes after the check. As many of the check's calls
/// at once as the level has, and every kind ends.
#[test]
fn the_check_comes_in_its_order() {
    // Whether a search comes, and whether from the start.
    for (search, want) in [
        (Some(false), "Lrcsmn"),
        (Some(true), "csLrmn"),
        (None, "Lrc"),
    ] {
        let name = format!("19-p3-t3-{want}");
        let (mut bench, stub, _strip, folder) = strip_bench(&name);
        let trial = crate::session::counting::Trial::open("shop.tiles", "tiles");
        (bench.registrar.guest_module(Arc::new(trial.maker()))).unwrap();
        bench.registrar.give_points(&mut bench.session).unwrap();
        let w = bench.window;
        // The view stands under `L`, 144 ppi, and shows a part of the page, a ring around it. Fit is
        // over 36 ppi, half of 100 %, or `L` were 100 %: 440 / 842 of 72 ppi is 37.
        let checked = 100;
        bench.run("meter.ppi", json!({ "ppi": checked }));
        let store = TileStore::open(&folder.0.join("tiles"), 1 << 30).unwrap();
        (bench.session).set_tile_cache(TileCache::new(1 << 30, Some(store)));
        bench.session.set_area(w, 440.0, 440.0, 1.0);
        bench.run("view.zoom.set", json!({ "scale": 1.9 }));
        bench.drain(&stub);
        let (low, high) = Session::level_ppis(bench.view()).expect("levels");
        assert!(bench.view().ppi() < low && low != checked && high != checked);
        bench.session.set_prepare_blocks(1, 3);
        bench.session.set_prepare(Prepare::Rest);
        bench.session.set_around(Around::One);
        bench.session.set_rest_order(RestOrder::Sharp);
        bench.session.set_map(true);
        bench.run("coverage.measured", json!({ "on": true }));
        let mut to_come = search;
        let mut ask = |bench: &mut Bench| {
            let drawn = bench.view().prepare.done.contains(&(1, low));
            if to_come.is_some_and(|first| first || drawn) {
                to_come = None;
                bench.run("tiles.read", json!({}));
            }
        };
        ask(&mut bench);
        let mut most = 0;
        let labels = calls_at_rest(&mut bench, &stub, [checked, low, high], |bench| {
            ask(bench);
            most = most.max(bench.session.stops(w, Kind::Coverage).len());
        });
        // With no search between them the marks of the check are made while the next level starts, and
        // the map waits for them.
        assert!(firsts(&labels).starts_with(want), "{want}: {labels}");
        let count = |kind: char| labels.matches(kind).count();
        assert!(count('r') >= 2, "a ring of pieces: {labels}");
        assert_eq!((most, count('c')), (3, 20), "the page's blocks: {labels}");
        let last = |kind: char| labels.rfind(kind);
        let after = if search.is_some() { 's' } else { 'm' };
        assert!(last('c') < labels.find(after), "the check whole: {labels}");
        if search != Some(true) {
            assert!(last('r') < labels.find('c'), "the ring whole: {labels}");
        }
        assert_eq!(check_state(&bench, w), PageState::Shown);
        bench.session.set_prepare(Prepare::Off);
        bench.drain(&stub);
    }
}

/// a rest over since the last poll wakes for the check.
#[test]
fn a_rest_over_since_the_last_poll_wakes_for_the_check() {
    let (mut bench, stub, _strip, _folder) = strip_bench("rest-over-check");
    bench.session.set_rest(Duration::from_secs(3600));
    bench.run("coverage.measured", json!({ "on": true }));
    bench.drain(&stub);
    let begun = crate::Session::check_flying;
    super::a_rest_unseen_wakes(&mut bench.session, &bench.jobs, begun);
    bench.drain(&stub);
}

/// a pan, a zoom, a page change, an area read by the Inkspector and an opening in another window
/// each stop the check's calls at their poll; none starts before the rest, before the area is read or
/// while the opening runs, and no block that landed is asked again. A page whole during a move is in
/// use at the rest alone, by one poll the session wakes for.
#[test]
fn the_check_gives_way_to_every_move() {
    let (mut bench, stub, _strip, folder) = strip_bench("19-p3-t4");
    let w = bench.window;
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    bench.run("coverage.measured", json!({ "on": true }));
    let other = bench.session.open_window();
    bench.session.set_area(other, 200.0, 200.0, 1.0);
    let second = folder.file("b.pdf", &pdf(&[[595, 842]]));
    let area = json!({ "page": 1, "left": 200, "right": 320, "bottom": 400, "top": 420 });
    let place = |index: usize| (stub.call(index).0, stub.call(index).2);
    // The blocks landed, each with the calls there were then.
    let mut landed = Vec::new();
    let mut land = |bench: &mut Bench| {
        let first = flying(&stub)[0];
        bench.release(&stub, first);
        // The poll that took it may have started the next one.
        landed.push((place(first), first + 1));
    };
    for (id, settings) in [
        ("view.pan", json!({ "dx": -9.0, "dy": -9.0 })),
        ("view.zoom.set", json!({ "scale": 1.8 })),
        ("view.page.next", json!({})),
        ("view.page.previous", json!({})),
        ("meter.area", area),
        ("file.open", json!({ "path": second.to_str().unwrap() })),
    ] {
        check_flies(&mut bench, &stub, 3, |_| ());
        land(&mut bench);
        check_flies(&mut bench, &stub, 3, |_| ());
        let (flew, asked) = (flying(&stub), blocks(&stub).len());
        // What an opening or a reading waits for ends when this test says; of a move, the rest.
        let kind = match id {
            "meter.area" => Some(Kind::Meter),
            "file.open" => Some(Kind::Opening),
            _ => None,
        };
        let mut held = Vec::new();
        if kind == Some(Kind::Opening) {
            // Every place of the readings' lane, before the opening asks for one.
            held = bench.hold_readings();
        } else if kind.is_none() {
            bench.session.set_rest(Duration::from_secs(100));
        }
        let window = if held.is_empty() { w } else { other };
        bench.run_in(window, id, settings);
        bench.session.poll(&bench.jobs);
        assert!(!bench.session.check_flying(), "{id}: let go");
        let stopped = flew.iter().all(|index| stub.canceled(*index));
        assert!(stopped, "{id}: stopped");
        flew.iter().for_each(|index| stub.open(*index));
        // The guard alone: a held job runs until the ten polls are counted.
        let start = crate::hang_tests::start();
        let mut polls = 0;
        while polls < 10 {
            bench.session.poll(&bench.jobs);
            let calls = blocks(&stub).len();
            let none = !bench.session.check_flying() && calls == asked;
            assert!(none, "{id}: a call that did not wait");
            // Once those stopped have ended, nothing but what was asked holds the next ones.
            polls += usize::from(bench.session.stops(w, Kind::Coverage).is_empty());
            start.check(id);
            std::thread::sleep(Duration::from_millis(1));
        }
        if let Some(kind) = kind {
            assert!(!bench.session.stops(window, kind).is_empty(), "{id} runs");
        }
        drop(held);
        bench.session.set_rest(Duration::ZERO);
    }
    // The page whole after a pan: its last call, stopped, still brings its block. Five of page 1 have
    // landed, one of page 2.
    let mut left = BLOCKS - 5;
    check_flies(&mut bench, &stub, 3, |_| ());
    while left > 1 {
        land(&mut bench);
        left -= 1;
        check_flies(&mut bench, &stub, left.min(3), |_| ());
    }
    stub.mode.store(0, Ordering::SeqCst);
    // Nothing else wakes the session at its rest: no search of the second window, no work ahead.
    bench.session.close_window(other);
    bench.session.set_prepare(Prepare::Off);
    bench.session.set_around(Around::Off);
    bench.session.set_map(false);
    bench.session.set_rest(Duration::from_secs(100));
    let last = flying(&stub)[0];
    bench.run("view.pan", json!({ "dx": 3.0, "dy": 3.0 }));
    bench.session.poll(&bench.jobs);
    bench.release(&stub, last);
    let rest = bench.session.session_rest().expect("a rest");
    assert_eq!(bench.session.wake_at(), Some(rest), "it wakes at the rest");
    bench.session.poll(&bench.jobs);
    let whole = PageState::Checking { percent: 99 };
    assert_eq!((sums(&bench), check_state(&bench, w)), (false, whole));
    assert!(!bench.session.busy(), "the treatment stays until the rest");
    bench.session.set_rest(Duration::ZERO);
    bench.session.poll(&bench.jobs);
    let composites = bench.session.stops(w, Kind::Composite).len();
    assert_eq!((sums(&bench), composites), (true, 1), "in use at the rest");
    bench.drain(&stub);

    for (of, since) in landed {
        let again = blocks(&stub)
            .into_iter()
            .find(|index| *index >= since && place(*index) == of);
        assert_eq!(again, None, "{of:?} landed and was asked again");
    }
}

/// where the view's tiles go on marking: a block failed, for good; Stop Drawing, until the
/// window draws again, also where the page became whole after a pan; Simulate Seamless Print; memory
/// pressure, which lets go of the store and the pages not shown.
#[test]
fn the_check_that_does_not_go_on() {
    let (mut bench, stub, strip, _folder) = strip_bench("19-p3-t6");
    let w = bench.window;
    let tiles = shown(&bench).rgba.clone();
    // A block of page 1 fails.
    let first = Region {
        x: 0,
        y: 0,
        width: TILE_SIDE,
        height: TILE_SIDE,
    };
    *strip.fails.lock().unwrap() = Some(first);
    bench.run("coverage.measured", json!({ "on": true }));
    let mut start = crate::hang_tests::start();
    let checks = |bench: &Bench| {
        matches!(check_state(bench, w), PageState::Checking { .. }) || bench.session.busy()
    };
    while checks(&bench) {
        stub.open_all();
        bench.session.poll(&bench.jobs);
        assert!(blocks(&stub).len() <= BLOCKS, "a block asked again");
        if !checks(&bench) {
            break;
        }
        start.polled(&bench.session, "the check ends");
        std::thread::sleep(Duration::from_millis(1));
    }
    let asked = blocks(&stub).len();
    assert_eq!(check_state(&bench, w), PageState::Not, "a block failed");
    assert!(!sums(&bench) && shown(&bench).rgba == tiles);
    for _ in 0..2 {
        bench.run("view.zoom.in", json!({}));
        bench.drain(&stub);
    }
    assert_eq!(blocks(&stub).len(), asked, "never asked again");
    assert_eq!(check_state(&bench, w), PageState::Not);
    *strip.fails.lock().unwrap() = None;

    // Stop Drawing, with two blocks of page 2 landed.
    let calls = |page: usize| {
        let calls = blocks(&stub).into_iter();
        calls.filter(|index| stub.call(*index).0 == page).count()
    };
    let quiet = |bench: &mut Bench, at: &str| {
        let from = stub.calls();
        // What flew before ends first, however slow the machine.
        bench.drain(&stub);
        for _ in 0..10 {
            stub.open_all();
            bench.session.poll(&bench.jobs);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(stub.calls(), from, "{at}: a call");
        assert!(!bench.session.busy(), "{at}: a job");
    };
    bench.run("view.page.next", json!({}));
    check_flies(&mut bench, &stub, 3, |_| ());
    for _ in 0..2 {
        bench.release(&stub, flying(&stub)[0]);
        check_flies(&mut bench, &stub, 3, |_| ());
    }
    let flew = flying(&stub);
    bench.run("view.draw.stop", json!({}));
    assert!(flew.iter().all(|index| stub.canceled(*index)), "stopped");
    quiet(&mut bench, "stopped");
    assert_eq!(check_state(&bench, w), PageState::Not, "stopped");
    bench.run("view.zoom.in", json!({}));
    check_flies(&mut bench, &stub, 3, |_| ());
    assert_eq!(calls(2), 5 + 3, "the two landed are not asked again");

    // The last block lands after a pan, and the drawing is stopped before the rest.
    for left in (2..=BLOCKS - 2).rev() {
        bench.release(&stub, flying(&stub)[0]);
        check_flies(&mut bench, &stub, (left - 1).min(3), |_| ());
    }
    stub.mode.store(0, Ordering::SeqCst);
    let last = flying(&stub)[0];
    bench.session.set_rest(Duration::from_secs(100));
    bench.run("view.pan", json!({ "dx": -3.0, "dy": -3.0 }));
    bench.session.poll(&bench.jobs);
    bench.run("view.draw.stop", json!({}));
    bench.release(&stub, last);
    bench.session.set_rest(Duration::ZERO);
    quiet(&mut bench, "stopped with the page whole");
    assert_eq!(*bench.view().state(), DrawState::Stopped);
    assert_eq!(
        (sums(&bench), check_state(&bench, w)),
        (false, PageState::Not)
    );
    stub.mode.store(5, Ordering::SeqCst);
    bench.run("view.zoom.in", json!({}));
    bench.drain(&stub);
    assert_eq!(
        (sums(&bench), check_state(&bench, w)),
        (true, PageState::Shown)
    );

    // Simulate Seamless Print, with a block of page 3 landed.
    bench.run("view.page.next", json!({}));
    check_flies(&mut bench, &stub, 3, |_| ());
    bench.release(&stub, flying(&stub)[0]);
    bench.run("repeat.on", json!({ "on": true }));
    bench.session.poll(&bench.jobs);
    assert!(!bench.session.check_flying(), "repeated: let go");
    bench.drain(&stub);
    let asked = calls(3);
    quiet(&mut bench, "repeated");
    assert_eq!(
        (sums(&bench), check_state(&bench, w)),
        (false, PageState::Repeat)
    );
    bench.run("repeat.on", json!({ "on": false }));
    check_flies(&mut bench, &stub, 3, |_| ());
    assert_eq!(calls(3), asked + 3, "on from the blocks there are");

    // Memory pressure: page 2 whole, page 3 with a block.
    let held = |bench: &Bench| {
        let (pages, store) = bench.session.check_held();
        let pages = pages.iter().filter(|page| page.2 > 0);
        (pages.map(|page| page.0).collect::<Vec<_>>(), store)
    };
    assert_eq!(held(&bench), (vec![2, 3], true));
    bench.session.on_pressure(Pressure::Warning);
    assert_eq!(held(&bench), (vec![3], false), "the page shown stays");
    bench.drain(&stub);
    quiet(&mut bench, "under pressure");
    assert_eq!(check_state(&bench, w), PageState::Not, "under pressure");
    let asked = calls(3);
    bench.session.on_pressure(Pressure::Normal);
    bench.drain(&stub);
    assert_eq!(calls(3) - asked, BLOCKS - 1, "on from the block there is");
    assert_eq!(check_state(&bench, w), PageState::Shown);
}

/// the pages checked stay within their bounds, the one longest unseen going first and never the
/// one shown; a page over its own bound has larger cells; with the setting off, or the document
/// closed, all goes, and by the same poll the view's tiles mark.
#[test]
fn the_pages_checked_stay_within_their_bounds() {
    let (mut bench, stub, _strip, _folder) = strip_bench("19-p3-t7");
    let w = bench.window;
    let page = 2 * 595 * 842;
    bench
        .session
        .set_check_blocks(TILE_SIDE, [page, 2 * page + 9]);
    bench.run("coverage.measured", json!({ "on": true }));
    bench.drain(&stub);
    let held = |bench: &Bench| {
        let (pages, _) = bench.session.check_held();
        pages.iter().map(|page| page.0).collect::<Vec<_>>()
    };
    let mut seen = vec![held(&bench)];
    for _ in 0..2 {
        bench.run("view.page.next", json!({}));
        bench.drain(&stub);
        seen.push(held(&bench));
        assert_eq!(check_state(&bench, w), PageState::Shown);
    }
    assert_eq!(seen, [vec![1], vec![1, 2], vec![2, 3]], "the first is gone");

    let most = page / 5;
    bench.session.set_check_blocks(TILE_SIDE, [most, 1]);
    bench.run("view.page.first", json!({}));
    bench.drain(&stub);
    let (pages, _) = bench.session.check_held();
    let &[(1, cell, bytes)] = &pages[..] else {
        panic!("the page shown alone stays: {pages:?}");
    };
    assert!(cell > 1 && bytes <= most, "cells of {cell}: {bytes} bytes");
    assert_eq!(
        (sums(&bench), check_state(&bench, w)),
        (true, PageState::Shown)
    );

    bench.run("coverage.measured", json!({ "on": false }));
    bench.session.poll(&bench.jobs);
    assert!(held(&bench).is_empty() && !sums(&bench), "all is gone");
    let composites = bench.session.stops(w, Kind::Composite).len();
    assert_eq!(composites, 1, "one poll starts the composite");
    bench.run("coverage.measured", json!({ "on": true }));
    bench.drain(&stub);
    assert_eq!(held(&bench), [1]);
    bench.session.close_window(w);
    assert_eq!(bench.session.check_held(), (Vec::new(), false), "closed");
}
