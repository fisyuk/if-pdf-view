//! what the tools read of a page shown at an angle is what they read
//! of it upright, and off its slanted edges there is nothing. The rows that need a bench of their own
//! are beside it: `barcode_tool_tests.rs`, `catch_tests.rs`, `omitted_tests.rs`.

use std::sync::Arc;

use ifpdf_view_document::testing::{boxed_pages_pdf, cmyk_profile, fields_pdf, inks_pdf};
use ifpdf_view_document::{Tilt, sha256};
use ifpdf_view_drawing::{EngineRender, Region};
use ifpdf_view_qc::Apart;
use serde_json::{Value, json};

use super::breaks::settle;
use super::gauge::gauge_in;
use super::inks::points;
use super::over::{colors, mark_by, pick};
use super::tape::state;
use super::{Bench, Folder, Stub};
use crate::gauge::along;
use crate::session::originals::Original;
use crate::session::places::part_shown;
use crate::view::{apply, invert};
use crate::{
    Button, COVERAGE, Content, GAUGE, METER, MISREGISTRATION, Mods, Overlay, PageRect,
    PointerEvent, PointerKind, Reply, Shape, SurfacePoint, TAPE, Tool, ToolContext, ToolView,
};

/// The page of [`page`], points.
const SIDES: [f64; 2] = [200.0, 160.0];
/// Its trim box, and its square of whole Cyan: left, bottom, right and top.
const TRIM: [f64; 4] = [20.0, 20.0, 180.0, 140.0];
const SQUARE: [f64; 4] = [60.0, 60.0, 100.0, 100.0];
/// Its level line, from the page past the right edge: its ends' x, its y.
const LINE: ([f64; 2], f64) = ([150.0, 240.0], 100.0);
/// Where its two words of 10 pt begin: on the page, and right of it.
const WORDS: [[f64; 2]; 2] = [[30.0, 30.0], [204.0, 70.0]];

const TURNED: i32 = 30_000;

fn page() -> Vec<u8> {
    let ([left, bottom, right, top], ([from, to], y)) = (SQUARE, LINE);
    let words = WORDS.map(|[x, y]| format!("BT /F1 10 Tf {x} {y} Td (nnn) Tj ET\n"));
    let content = format!(
        "1 0 0 0 k {left} {bottom} {} {} re f\n0 0 0 1 K 1 w {from} {y} m {to} {y} l S\n\
         0 0 0 1 k\n{}",
        right - left,
        top - bottom,
        words.concat()
    );
    let boxes = format!(
        "/MediaBox [0 0 {} {}] /TrimBox [{} {} {} {}]",
        SIDES[0], SIDES[1], TRIM[0], TRIM[1], TRIM[2], TRIM[3]
    );
    let font = "<< /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >>";
    boxed_pages_pdf(&[(boxes, font.to_string(), content.into_bytes())])
}

/// `pdf` by the engine at 300 ppi with the tool `id` in hand, the whole page in the window at any
/// angle.
fn opened(name: &str, pdf: &[u8], id: &str) -> (Bench, Box<dyn Tool>) {
    let folder = Folder::new(name);
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    points(&mut bench);
    bench.session.set_area(bench.window, 1100.0, 1100.0, 1.0);
    bench.open(&folder.file("page.pdf", pdf));
    settle(&mut bench);
    bench.run("view.zoom.set", json!({ "scale": 300.0 / 72.0 }));
    bench.run("tool.pick", json!({ "id": id }));
    settle(&mut bench);
    assert_eq!(bench.view().ppi(), 300);
    let tool = bench.registrar.make_tool(id).expect("the tool");
    (bench, tool)
}

/// The page shown turned by `thousandths` of a degree, all of it read.
fn lean(bench: &mut Bench, thousandths: i32) {
    let tilt = Tilt::of(thousandths).expect("within 45 degrees");
    (bench.session).look(bench.window, None, |orientation, _| (orientation, tilt));
    settle(bench);
    assert_eq!(bench.view().tilt(), tilt);
}

/// The shown point, and the one of the surface, of a point of default user space.
fn shown(bench: &Bench, [x, y]: [f64; 2]) -> [f64; 2] {
    bench.view().shown_point(x, y).expect("the page's boxes")
}

fn surface(bench: &Bench, at: [f64; 2]) -> [f64; 2] {
    bench.view().area_point(shown(bench, at)).expect("a page")
}

/// The point of default user space under one of the surface, on the page or off it.
fn user(bench: &Bench, at: [f64; 2]) -> [f64; 2] {
    let view = bench.view();
    let back = view.device().and_then(invert).expect("the page's boxes");
    apply(back, view.page_point(at).expect("a page"))
}

/// A place of the surface in the upper left corner of the box about the turned page, off the page.
fn corner(bench: &Bench) -> [f64; 2] {
    let at = bench.view().area_point([2.0, 2.0]).expect("a page");
    let [x, y] = user(bench, at);
    assert!(x < 0.0 && (0.0..SIDES[1]).contains(&y), "left of the page");
    at
}

/// An event of the primary button as the shell gives it, and what it runs.
fn send(bench: &mut Bench, tool: &mut dyn Tool, kind: PointerKind, at: [f64; 2]) -> Reply {
    let pressed = matches!(kind, PointerKind::Down | PointerKind::Up);
    let e = PointerEvent {
        kind,
        button: pressed.then_some(Button::Primary),
        mods: Mods::default(),
        surface: SurfacePoint { x: at[0], y: at[1] },
        page: bench.view().user_point(at),
    };
    bench.session.pointer(bench.window, &e);
    let reply = tool.pointer(&mut ToolContext::new(&bench.session, bench.window), &e);
    if let Reply::Run(run) = &reply {
        bench.run(&run.id, run.settings.clone());
    }
    reply
}

fn drag(bench: &mut Bench, tool: &mut dyn Tool, from: [f64; 2], to: [f64; 2]) -> Reply {
    send(bench, tool, PointerKind::Down, from);
    send(bench, tool, PointerKind::Move, to);
    send(bench, tool, PointerKind::Up, to)
}

/// What the tool draws over the page.
fn drawn(bench: &Bench, tool: &dyn Tool) -> Vec<Shape> {
    let mut out = Overlay::default();
    tool.overlay(&ToolView::new(&bench.session, bench.window), &mut out);
    out.marks.into_iter().map(|mark| mark.shape).collect()
}

#[track_caller]
fn near(found: f64, meant: f64, within: f64, what: &str) {
    let off = (found - meant).abs();
    assert!(off <= within, "{what}: {found} for {meant}");
}

/// `meter.point`'s settings at a point of default user space.
fn at([x, y]: [f64; 2]) -> Value {
    json!({ "page": 1, "x": x, "y": y, "add": false })
}

/// An area over the square has the numbers and the two sides it has upright; a corner of the box gives
/// the sampler nothing, and a point set there is refused.
#[test]
fn the_meter_reads_the_upright_page() {
    let (mut bench, mut tool) = opened("askew-meter", &page(), METER);
    let area = json!({ "page": 1, "left": 70, "bottom": 65, "right": 95, "top": 85 });
    let read = |bench: &mut Bench, tool: &dyn Tool| {
        bench.run("meter.area", area.clone());
        settle(bench);
        let popup = tool.popup(&ToolView::new(&bench.session, bench.window));
        let rows = popup.expect("a box").rows;
        let reading = bench.view().meter().readings[0].clone();
        let lines = crate::panels::lines(bench.registrar.text_tables(), &Content::List(vec![rows]));
        (lines, reading)
    };
    let upright = read(&mut bench, tool.as_ref());
    assert!(upright.1.sums["Cyan"] > 0, "{upright:?}");
    lean(&mut bench, TURNED);
    assert_eq!(read(&mut bench, tool.as_ref()), upright);

    bench.run("meter.clear", json!({}));
    let corner = corner(&bench);
    let reply = send(&mut bench, tool.as_mut(), PointerKind::Down, corner);
    assert!(!matches!(reply, Reply::Run(_)), "{reply:?}");
    assert_eq!(bench.view().meter().carried, None);
    let place = surface(&bench, [80.0, 80.0]);
    let reply = send(&mut bench, tool.as_mut(), PointerKind::Down, place);
    assert!(matches!(reply, Reply::Run(_)), "on the page: {reply:?}");
    let outside = bench.try_run("meter.point", at(user(&bench, corner)));
    assert_eq!(outside.expect_err("off the page").code, "meter.outside");
}

/// An object of CMYK that its profile converts has the numbers of the file beside those converted, as
/// it has upright.
#[test]
fn a_converted_object_keeps_its_original() {
    let pdf = fields_pdf(
        &[(&cmyk_profile("Shop"), "")],
        &[&["/P0 cs 0.2 0.4 0.6 0.1 sc"]],
    );
    let (mut bench, _) = opened("askew-original", &pdf, METER);
    let read = |bench: &mut Bench| {
        bench.run("meter.point", at([100.0, 50.0]));
        settle(bench);
        let meter = bench.view().meter();
        let [Original::Told(own)] = &meter.originals[..] else {
            panic!("not converted: {:?}", meter.originals)
        };
        [&meter.readings[0], own].map(|of| (of.sums.clone(), of.total_sum))
    };
    let upright = read(&mut bench);
    assert_ne!(upright[0], upright[1]);
    lean(&mut bench, TURNED);
    assert_eq!(read(&mut bench), upright);
}

/// Total Ink Coverage keeps what it read of the upright page: a step of the angle asks for the turned
/// picture and for nothing else.
#[test]
fn a_check_reads_nothing_anew() {
    let (stub, folder) = (Stub::inks(), Folder::new("askew-coverage"));
    let mut bench = Bench::new(stub.clone(), 2);
    points(&mut bench);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    bench.drain(&stub);
    bench.run("coverage.measured", json!({ "on": true }));
    mark_by(&mut bench, &stub, COVERAGE, true);
    let cells = |bench: &Bench| bench.session.check_cells(bench.window);
    let (upright, from) = (cells(&bench), stub.calls());
    assert!(upright.iter().any(|sum| *sum > 0));
    let tilt = Tilt::of(TURNED).expect("within 45 degrees");
    (bench.session).look(bench.window, None, |orientation, _| (orientation, tilt));
    bench.drain(&stub);
    assert!(stub.calls() > from, "another picture");
    for call in &stub.calls.lock().unwrap()[from..] {
        assert_eq!(call.tilts, [tilt; 2], "a call of the picture");
    }
    assert_eq!(cells(&bench), upright);
}

/// A place that runs past the page's edge has the part of it on the page that it has upright.
#[test]
fn a_place_is_cut_by_the_page() {
    let (mut bench, _) = opened("askew-part", &page(), METER);
    let place = PageRect {
        page: 1,
        left: -30.0,
        bottom: 50.0,
        right: 40.0,
        top: 190.0,
    };
    let part = |bench: &Bench| {
        let part = part_shown(bench.view(), place);
        [part.left, part.bottom, part.right, part.top]
    };
    let meant = [0.0, 50.0, 40.0, SIDES[1]];
    for angle in [0, TURNED] {
        lean(&mut bench, angle);
        for (found, meant) in part(&bench).into_iter().zip(meant) {
            near(found, meant, 1e-6, "a side");
        }
    }
}

/// A press of the Tape Measure off the page begins nothing; an end dragged there stands on the slanted
/// edge, and the line is there still once the page is upright.
#[test]
fn an_end_stays_on_the_page() {
    let (mut bench, mut tool) = opened("askew-tape", &page(), TAPE);
    lean(&mut bench, TURNED);
    let out = corner(&bench);
    let inside = surface(&bench, [40.0, 50.0]);
    for reply in [
        send(&mut bench, tool.as_mut(), PointerKind::Down, out),
        send(&mut bench, tool.as_mut(), PointerKind::Move, inside),
        send(&mut bench, tool.as_mut(), PointerKind::Up, inside),
    ] {
        assert!(!matches!(reply, Reply::Run(_)), "{reply:?}");
    }
    assert_eq!(state(&bench).held, None);

    let line = json!({ "page": 1, "from_x": 40, "from_y": 45, "to_x": 45, "to_y": 120 });
    bench.run("tape.set", line);
    let end = surface(&bench, [45.0, 120.0]);
    drag(&mut bench, tool.as_mut(), end, out);
    let held = state(&bench).held.expect("a line");
    near(held.to.x, 0.0, 1e-6, "on the left edge");
    near(
        held.to.y,
        user(&bench, out)[1],
        1e-6,
        "level with the pointer",
    );
    bench.run("view.orientation.reset", json!({}));
    settle(&mut bench);
    assert_eq!(bench.view().tilt(), Tilt::NONE);
    assert_eq!(state(&bench).held, Some(held));
}

/// A band of the Size Gauge made before the turn lies where it lay on the artwork, its handle on its
/// line; one made level on the turned page keeps its place and size while its handle is drawn along
/// the ray from its middle.
#[test]
fn a_band_lies_on_its_artwork() {
    let (mut bench, mut tool) = opened("askew-gauge", &page(), GAUGE);
    let band = |bench: &Bench, tool: &dyn Tool| {
        let mut shapes = drawn(bench, tool).into_iter();
        let band = shapes.find_map(|shape| match shape {
            Shape::Band {
                from, to, angle, ..
            } => Some((from, to.expect("a whole band"), angle)),
            _ => None,
        });
        band.expect("a band")
    };
    let ring = |bench: &Bench, tool: &dyn Tool| {
        let mut shapes = drawn(bench, tool).into_iter();
        let ring = shapes.find_map(|shape| match shape {
            Shape::Ring { at } => Some(at),
            _ => None,
        });
        ring.expect("its handle")
    };
    bench.run("gauge.snap", json!({ "on": false }));
    let level = json!({ "page": 1, "from_x": 80, "from_y": 60, "to_x": 80, "to_y": 75 });
    bench.run("gauge.set", level);
    let upright = band(&bench, tool.as_ref());
    lean(&mut bench, TURNED);
    let (from, to, angle) = band(&bench, tool.as_ref());
    for (found, meant) in [(from, upright.0), (to, upright.1)] {
        near(found[1], meant[1], 1e-6, "its line");
    }
    near(angle, (upright.2 - 30.0).rem_euclid(180.0), 1e-6, "as seen");
    let [_, y] = user(&bench, ring(&bench, tool.as_ref()));
    let off = (y - 60.0).abs().min((y - 75.0).abs());
    near(off, 0.0, 1e-6, "the handle on a line");

    bench.run("gauge.show", json!({ "angle": 0.0 }));
    let [x, y] = surface(&bench, [90.0, 90.0]);
    for place in [[x, y], [x, y + 60.0]] {
        drag(&mut bench, tool.as_mut(), place, place);
    }
    let held = |bench: &Bench| gauge_in(&bench.session, bench.window).held.expect("held");
    let first = held(&bench);
    near(first.angle, 30.0, 1e-9, "level as seen");
    let lines = |bench: &Bench| {
        let band = held(bench);
        [band.from, band.to].map(|line| along(surface(bench, [line.at.x, line.at.y]), 0.0))
    };
    let before = lines(&bench);
    near(before[0], y, 1e-6, "the first line under its click");
    near(before[1], y + 60.0, 1e-6, "the second");
    let (handle, middle) = (ring(&bench, tool.as_ref()), [x, y + 30.0]);
    let nearer = [0, 1].map(|k| middle[k] + 0.8 * (handle[k] - middle[k]));
    drag(&mut bench, tool.as_mut(), handle, nearer);
    near(held(&bench).angle, first.angle, 1e-9, "its angle held");
    let next = gauge_in(&bench.session, bench.window).angle;
    assert_eq!(next, Some(0.0), "level is the next one's angle too");
    for (found, meant) in lines(&bench).into_iter().zip(before) {
        near(found, meant, 1e-6, "its line held");
    }
}

/// The trim box's edge is caught at its middle, by an end and by a line; past the page's edge a line
/// of the artwork is not caught and its text is not named, though both are on the page too.
#[test]
fn what_is_caught_is_on_the_page() {
    let (mut bench, _) = opened("askew-catch", &page(), GAUGE);
    bench.run("view.boxes", json!({}));
    lean(&mut bench, TURNED);
    let window = bench.window;
    let px = 72.0 / f64::from(bench.view().ppi());
    // Three pixels off a place, to the right of it or above it on the artwork.
    let beside = |bench: &Bench, [x, y]: [f64; 2], right: bool| {
        let by = 3.0 * px;
        shown(bench, if right { [x + by, y] } else { [x, y + by] })
    };
    let edge = |bench: &Bench, at, angle| bench.session.gauge_edge(window, at, angle);
    let end = |bench: &Bench, at| bench.session.snap_place(window, at, None);
    // An upright line of the artwork is seen at 60 degrees, a level one at 150.
    let middle = [TRIM[0], f64::midpoint(TRIM[1], TRIM[3])];
    let (at, meant) = (beside(&bench, middle, true), shown(&bench, middle));
    let caught = end(&bench, at).expect("an end is caught").at;
    near(caught[0], meant[0], 0.005, "the end, across");
    near(caught[1], meant[1], 0.005, "the end, down");
    let caught = edge(&bench, at, 60.0).expect("the edge is caught");
    near(caught, along(meant, 60.0), 0.005, "the edge");

    for (x, on) in [(170.0, true), (212.0, false)] {
        let at = beside(&bench, [x, LINE.1 + 0.5], false);
        assert_eq!(end(&bench, at).is_some(), on, "the line at {x}");
    }
    for ([x, y], on) in WORDS.into_iter().zip([true, false]) {
        let at = shown(&bench, [x + 7.0, y + 2.0]);
        let named = bench.session.gauge_letter(window, at);
        assert_eq!(named.is_some(), on, "the text at {x}");
    }
}

/// Simulate Misregistration shifts an ink on the sheet: 10 pixels down the page are 10 down the turned
/// page. The sampler reads at the shifted edges what is seen there, and the edges are caught there.
#[test]
fn a_shift_turns_with_the_page() {
    let pdf = page();
    let (mut bench, _) = opened("askew-shift", &pdf, GAUGE);
    let window = bench.window;
    let try_of = |seed: u32| Apart {
        microns: 1700,
        document: sha256(&pdf),
        seed,
        tilt: Tilt::NONE,
    };
    let down = |seed: &u32| try_of(*seed).offset("Cyan", 300) == [0, 10];
    let seed = (0..2000).find(down).expect("a seed that moves Cyan down");
    bench.run("misregistration.apart", json!({ "apart": 1.7 }));
    bench.run("misregistration.again", json!({ "seed": seed }));
    bench.run("check.pick", pick(MISREGISTRATION, true));
    lean(&mut bench, TURNED);
    let apart = bench.session.apart(window).expect("a document");
    let [right, down] = apart.offset("Cyan", 300).map(f64::from);
    let (sin, cos) = 30f64.to_radians().sin_cos();
    near(right, -10.0 * sin, 1.0, "across");
    near(down, 10.0 * cos, 1.0, "down");

    // The square's sides by the whole pixels it went, turned back; and points 0.6 pt off each.
    let px = 72.0 / 300.0;
    let along_page = (right * cos + down * sin) * px;
    let down_page = (down * cos - right * sin) * px;
    let [left, bottom, right, top] = SQUARE;
    let [left, right] = [left, right].map(|x| x + along_page);
    let [bottom, top] = [bottom, top].map(|y| y - down_page);
    let (x, y) = (f64::midpoint(left, right), f64::midpoint(bottom, top));
    let off = 0.6;
    for (place, inked) in [
        ([x, top + off], false),
        ([x, top - off], true),
        ([x, bottom + off], true),
        ([x, bottom - off], false),
        ([left - off, y], false),
        ([left + off, y], true),
        ([right - off, y], true),
        ([right + off, y], false),
    ] {
        bench.run("meter.point", at(place));
        settle(&mut bench);
        let read = bench.view().meter().readings[0].sums["Cyan"] > 0;
        assert_eq!(read, inked, "read at {place:?}");
        let image = bench.view().shown().expect("a picture").clone();
        let [x, y] = shown(&bench, place).map(|at| (at / px) as u32);
        let pixel = Region {
            x,
            y,
            width: 1,
            height: 1,
        };
        assert_eq!(colors(&image, pixel)[0] != [255; 3], inked, "seen there");
    }
    for (place, angle) in [([x, bottom], 150.0), ([left, y], 60.0)] {
        let [a, b] = place;
        let near_by = shown(&bench, [a + 3.0 * px, b + 3.0 * px]);
        let caught = bench.session.gauge_edge(window, near_by, angle);
        let meant = along(shown(&bench, place), angle);
        near(caught.expect("the edge"), meant, 0.01, "the shifted edge");
    }
}
