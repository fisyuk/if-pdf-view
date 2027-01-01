





use std::collections::BTreeMap;
use std::sync::Arc;

use ifpdf_view_document::testing::inks_pdf;
use ifpdf_view_drawing::testing::{page_inks, value};
use ifpdf_view_drawing::{LayerChoice, PageBoxes};
use ifpdf_view_qc::{Reading, percent};
use serde_json::{Value, json};

use super::inks::points;
use super::{A4, Bench, Folder, STUB_BOXES, Stub, to_corner};
use crate::extension::{
    Aim, Button, Content, KeyEvent, Overlay, PagePoint, PointerEvent, PointerKind, Reply, Shape,
    Space, SurfacePoint, Tool, ToolContext, ToolView,
};
use crate::jobs::JobError;
use crate::keys::{Key, Mods};
use crate::session::Kind;
use crate::session::meter::{Live, METER, MeterMark, MeterMode};
use crate::units::{Units, length};
use crate::{Arrangement, Error, MISREGISTRATION, View, ViewKind};
use ifpdf_view_extension as wire;
use ifpdf_view_meter::{area_block, points_block};

/// The Inkspector's tool, made as a window's tool is.
type InkMeter = Box<dyn Tool>;

fn tool_of(bench: &Bench) -> InkMeter {
    bench.registrar.make_tool(METER).expect("the Inkspector")
}

/// The guest's pop-up rows as View's, their texts by View's tables.
fn of_guest(rows: Vec<wire::Content>) -> Vec<Content> {
    use crate::guest::built_in_text as text;
    let row = |content| match content {
        wire::Content::Row {
            items,
            selected,
            dimmed,
            tooltip,
            ..
        } => Content::Row {
            items: of_guest(items),
            selected,
            dimmed,
            tooltip: tooltip.map(text),
            run: None,
            context: None,
            tree: None,
            hover: None,
            stop: None,
        },
        wire::Content::Label(label) => Content::Label(text(label)),
        wire::Content::Note(note) => Content::Note(text(note)),
        wire::Content::Cells(cells) => Content::Cells {
            texts: cells.into_iter().map(text).collect(),
            original: false,
        },
        wire::Content::Swatch { color, label, .. } => Content::Swatch {
            color,
            label: text(label),
            run: None,
        },
        wire::Content::Meter { text: value, area } => ViewKind::Meter {
            text: text(value),
            area: area.map(text),
        }
        .into(),
        wire::Content::Rule => Content::Rule,
        wire::Content::List(rows) => Content::List(of_guest(rows)),
        other => panic!("not the pop-up's: {other:?}"),
    };
    rows.into_iter().map(row).collect()
}

const PANTONE_AT: (u32, u32) = (28, 60);
const DIE_CUT_AT: (u32, u32) = (28, 92);
const DIE_CUT: &str = "Die cut";

/// The stub of the ink tests with its plates jobs gated.
fn gated() -> Arc<Stub> {
    Stub::known(Stub {
        numbered: false,
        ..Arc::into_inner(Stub::new(A4, true)).unwrap()
    })
}

/// The stub of the ink tests, nothing gated.
fn open_bench(stub: &Arc<Stub>, folder: &Folder) -> Bench {
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    bench.drain(stub);
    points(&mut bench);
    bench
}

/// The page point at the center of raster pixel (x, y) at `ppi` (the stub's A4 boxes: user y up
/// from the page's bottom).
fn at(ppi: u32, (x, y): (u32, u32)) -> PagePoint {
    let side = 72.0 / f64::from(ppi);
    PagePoint {
        page: 1,
        x: (f64::from(x) + 0.5) * side,
        y: 842.0 - (f64::from(y) + 0.5) * side,
    }
}

/// The pop-up's lines in English.
fn boxed(bench: &Bench) -> Vec<String> {
    let popup = tool_of(bench).popup(&ToolView::new(&bench.session, bench.window));
    row_lines(&[popup.expect("a box").rows])
}

/// A covered area in English, by the texts.
fn covered(sum: u64, ppi: u32, unit: Units) -> String {
    let mut r = crate::Registrar::new();
    r.add(&crate::ViewExtension)
        .expect("View's extension registers");
    let label = Content::Label(crate::units::covered(sum, ppi, unit));
    crate::panels::lines(r.text_tables(), &label).concat()
}




fn brute(ppi: u32, [l, t, r, b]: [f64; 4], counted: impl Fn(&str) -> bool) -> Reading {
    let side = 72.0 / f64::from(ppi);
    let (w, h) = ((595.0 / side).ceil() as u32, (842.0 / side).ceil() as u32);
    let inks = page_inks(1);
    let mut sums: BTreeMap<String, u64> = BTreeMap::new();
    let (mut pixels, mut total_sum, mut total_max) = (0u64, 0u64, 0u32);
    for y in 0..h {
        let cy = (f64::from(y) + 0.5) * side;
        if !(t..b).contains(&cy) {
            continue;
        }
        for x in 0..w {
            let cx = (f64::from(x) + 0.5) * side;
            if !(l..r).contains(&cx) {
                continue;
            }
            pixels += 1;
            let mut total = 0u32;
            for (index, (name, _)) in inks.iter().enumerate() {
                let v = value(1, index, x, y);
                *sums.entry(name.to_string()).or_default() += u64::from(v);
                if counted(name) {
                    total += u32::from(v);
                }
            }
            total_sum += u64::from(total);
            total_max = total_max.max(total);
        }
    }
    Reading {
        page: 1,
        ppi,
        region: ifpdf_view_drawing::Region {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        },
        pixels,
        sums,
        total_sum,
        total_max,
    }
}

fn names(bench: &Bench) -> Vec<String> {
    bench
        .view()
        .inks()
        .list()
        .iter()
        .map(|ink| ink.name.clone())
        .collect()
}

/// The box's lines for the `rect` of the page, `expected` its reading, in `unit`: its size, each
/// ink above 0.0 with its covered area and its percent (an uncounted one's in parentheses), the
/// totals.
fn expected_area(bench: &Bench, rect: [f64; 4], expected: &Reading, unit: Units) -> Vec<String> {
    let short = match unit {
        Units::Millimeters => "mm",
        Units::Inches => "in",
        Units::Points => "pt",
    };
    let [w, h] = [rect[2] - rect[0], rect[3] - rect[1]].map(|v| length(v, unit));
    let mut rows = vec![format!("Area {w} × {h} {short}")];
    let wrap = |text: String, counted: bool| {
        if counted { text } else { format!("({text})") }
    };
    for (name, _) in page_inks(1) {
        let counted = bench.view().inks().kind(name) != ifpdf_view_drawing::InkKind::Technical;
        let sum = expected.sums[name];
        let pct = percent(sum, expected.pixels);
        if pct != "0.0" {
            let area = wrap(covered(sum, expected.ppi, unit), counted);
            let pct = wrap(format!("{pct} %"), counted);
            rows.extend(["-".into(), format!("# {name}"), format!("| {area} {pct}")]);
        }
    }
    let (mean, max) = (
        percent(expected.total_sum, expected.pixels),
        percent(u64::from(expected.total_max), 1),
    );
    let area = covered(expected.total_sum, expected.ppi, unit);
    rows.extend(["-".into(), "Ink area".into(), format!("| {area}")]);
    rows.extend([
        "-".into(),
        "Total ink coverage, average".into(),
        format!("| {mean} %"),
    ]);
    rows.extend([
        "-".into(),
        "Total ink coverage, max".into(),
        format!("| {max} %"),
    ]);
    rows
}

/// The brute force's reading of the one pixel under `p` on the `ppi` raster.
///
fn pixel(ppi: u32, p: PagePoint, counted: impl Fn(&str) -> bool) -> Reading {
    let side = 72.0 / f64::from(ppi);
    let center = |s: f64| ((s / side).floor() + 0.5) * side;
    let (x, y) = (center(p.x), center(842.0 - p.y));
    let reading = brute(ppi, [x, y, x + 1e-9, y + 1e-9], counted);
    assert_eq!(reading.pixels, 1);
    reading
}

/// What a reading says: its ppi, its sums by ink and its totals.
fn said(r: &Reading) -> (u32, &BTreeMap<String, u64>, u64, u32) {
    (r.ppi, &r.sums, r.total_sum, r.total_max)
}

/// The tiles' reading at the carried point.
fn live(bench: &Bench) -> Live {
    let carried = bench.view().meter().carried.expect("a carried point");
    bench.session.meter_at(bench.window, carried.point)
}

fn place(p: PagePoint) -> Value {
    json!({ "page": p.page, "x": p.x, "y": p.y })
}

fn carry(bench: &mut Bench, p: PagePoint) {
    bench.run("meter.live", json!({ "at": place(p) }));
}

/// `meter.point`'s settings.
fn held_at(p: PagePoint, add: bool) -> Value {
    json!({ "page": p.page, "x": p.x, "y": p.y, "add": add })
}

fn hold(bench: &mut Bench, p: PagePoint, add: bool) {
    bench.run("meter.point", held_at(p, add));
}

/// The held points, none for an area.
fn held(bench: &Bench) -> Vec<PagePoint> {
    bench.view().meter().points().to_vec()
}

/// The readings are the brute force's of `points` at 300 ppi, in their order.
fn check_read(bench: &Bench, points: &[PagePoint], counted: impl Fn(&str) -> bool, what: &str) {
    let readings = &bench.view().meter().readings;
    assert_eq!(readings.len(), points.len(), "{what}");
    for (n, (reading, point)) in readings.iter().zip(points).enumerate() {
        let expected = pixel(300, *point, &counted);
        assert_eq!(said(reading), said(&expected), "{what}: point {}", n + 1);
    }
}

/// The meter jobs running, stopped ones included.
fn meter_jobs(bench: &Bench) -> usize {
    bench.session.stops(bench.window, Kind::Meter).len()
}

/// the measurement resolution, one for the application, kept in the arrangement.
#[test]
fn the_measurement_resolution() {
    let mut stored: Value = serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
    stored.as_object_mut().unwrap().remove("meter_dpi");
    let read = Arrangement::from_json(&stored.to_string()).expect("the first stored form reads");
    assert_eq!(read.meter_ppi, 300);

    let stub = Stub::inks();
    let mut bench = Bench::new(stub, 1);
    let second = bench.session.open_window();
    assert!(bench.session.take_arrangement_change().is_none());
    bench.run("meter.ppi", json!({ "ppi": 600 }));
    for window in [bench.window, second] {
        assert_eq!(bench.session.arrangement(window).unwrap().meter_ppi, 600);
    }
    assert_eq!(bench.session.start_arrangement().meter_ppi, 600);
    let change = bench.session.take_arrangement_change().expect("marked");
    assert_eq!(change.meter_ppi, 600);
    bench.run("meter.ppi", json!({ "ppi": 5 }));
    assert_eq!(bench.session.arrangement(second).unwrap().meter_ppi, 72);
    bench.run("meter.ppi", json!({ "ppi": 99999 }));
    assert_eq!(bench.session.arrangement(second).unwrap().meter_ppi, 1200);
}

/// nothing is read or shown on a mere move, with any tool. A carried point
/// is read from the window's tiles alone, never the quick ones: the plates' values whatever is
/// shown, the kinds counted but Technical, no engine call and no job however often it moves, no
/// box left when it goes.
#[test]
fn the_live_reading() {
    let stub = gated();
    let folder = Folder::new("meter-live");
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_rough(false);
    bench.run("view.smoothing.set", json!({ "mode": "4x4" }));
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    bench.poll_until(|_| stub.calls() >= 1);
    points(&mut bench);
    bench.run("tool.pick", json!({ "id": METER }));
    let ppi = bench.view().ppi();
    let w = bench.window;
    let pantone = at(ppi, PANTONE_AT);
    carry(&mut bench, pantone);
    assert_eq!(live(&bench), Live::Wait, "before any tile");
    bench.release(&stub, 0);
    bench.poll_until(|s| s.view(w).is_some_and(|view| view.shown_k() == 1));
    assert_eq!(live(&bench), Live::Wait, "the quick tiles are not read");
    let lines = boxed(&bench);
    assert!(lines.contains(&"| …".to_string()), "{lines:?}");
    bench.drain(&stub);
    assert_eq!(bench.view().shown_k(), 4);

    let expected = pixel(ppi, pantone, |_| true);
    let Live::Ready(reading) = live(&bench) else {
        panic!("a reading: {:?}", live(&bench));
    };
    assert_eq!(said(&reading), said(&expected));
    let seen = |bench: &Bench, reading: Reading| expected_rows(bench, &[reading]);
    assert_eq!(boxed(&bench), seen(&bench, expected));

    let calls = stub.calls();
    for step in 1..=10 {
        carry(&mut bench, at(ppi, (20 * step, 30 * step)));
        bench.session.poll(&bench.jobs);
        assert!(!bench.session.busy(), "step {step}: no job runs");
    }
    assert_eq!(stub.calls(), calls, "no plates asked under a moving point");

    // Nothing carried: no box under a mere move, with the Ink Meter and with another tool.
    bench.run("meter.live", json!({}));
    for id in [METER, "view.hand"] {
        bench.run("tool.pick", json!({ "id": id }));
        let mut tool = bench.registrar.make_tool(id).expect("a tool");
        let moved = PointerEvent {
            button: None,
            ..event(PointerKind::Move, 10.0, Some(pantone))
        };
        bench.session.pointer(w, &moved);
        let reply = tool.pointer(&mut ToolContext::new(&bench.session, w), &moved);
        assert_eq!(reply, Reply::Ignored, "{id}");
        assert_eq!(tool.popup(&ToolView::new(&bench.session, w)), None, "{id}");
    }

    bench.run("tool.pick", json!({ "id": METER }));
    carry(&mut bench, pantone);
    bench.run("ink.visible", json!({ "ink": "Cyan", "on": false }));
    bench.run("ink.alone", json!({ "ink": "Magenta" }));
    bench.drain(&stub);
    assert_eq!(live(&bench), Live::Ready(reading.clone()), "shown or not");

    let die_cut = at(ppi, DIE_CUT_AT);
    bench.run("ink.kind", json!({ "ink": DIE_CUT, "kind": "technical" }));
    carry(&mut bench, die_cut);
    let technical = pixel(ppi, die_cut, |name| name != DIE_CUT);
    assert_eq!(technical.sums[DIE_CUT], 255);
    assert_eq!(boxed(&bench), seen(&bench, technical.clone()));
    assert!(boxed(&bench).contains(&"| (100.0)".to_string()));
    bench.run("ink.kind", json!({ "ink": DIE_CUT, "kind": "varnish" }));
    let varnish = pixel(ppi, die_cut, |_| true);
    assert_eq!(varnish.total_sum, technical.total_sum + 255);
    assert_eq!(boxed(&bench), seen(&bench, varnish));
}

/// The shown rectangle around "Die cut"'s square at 300 ppi, raster pixels 10–46 by 74–110,
/// and the same area as `meter.area`'s settings.
fn die_cut_area() -> ([f64; 4], Value) {
    let side = 72.0 / 300.0;
    let rect = [10.0 * side, 74.0 * side, 46.0 * side, 110.0 * side];
    let settings = json!({
        "page": 1,
        "left": rect[0],
        "bottom": 842.0 - rect[3],
        "right": rect[2],
        "top": 842.0 - rect[1],
    });
    (rect, settings)
}



#[test]
fn the_held_reading() {
    let stub = Stub::inks();
    let folder = Folder::new("meter-held");
    let mut bench = open_bench(&stub, &folder);
    let w = bench.window;
    bench.run("ink.kind", json!({ "ink": DIE_CUT, "kind": "technical" }));
    bench.run("tool.pick", json!({ "id": METER }));
    let (rect, area) = die_cut_area();
    bench.run("meter.area", area.clone());
    bench.drain(&stub);
    let held = brute(300, rect, |name| name != DIE_CUT);
    assert_eq!(held.pixels, 36 * 36);
    let reading = bench.view().meter().readings.first().cloned();
    let reading = reading.expect("read");
    assert_eq!(
        (
            reading.pixels,
            &reading.sums,
            reading.total_sum,
            reading.total_max
        ),
        (held.pixels, &held.sums, held.total_sum, held.total_max)
    );
    let shown = |bench: &Bench, reading: &Reading, unit: Units| {
        assert_eq!(boxed(bench), expected_area(bench, rect, reading, unit));
    };
    shown(&bench, &held, Units::Millimeters);

    bench.run("ink.kind", json!({ "ink": DIE_CUT, "kind": "normal" }));
    bench.drain(&stub);
    let counted = brute(300, rect, |_| true);
    shown(&bench, &counted, Units::Millimeters);
    for (name, unit) in [("in", Units::Inches), ("pt", Units::Points)] {
        bench.run("view.units", json!({ "unit": name }));
        shown(&bench, &counted, unit);
    }
    bench.run("view.units", json!({ "unit": "mm" }));
    bench.run("meter.ppi", json!({ "ppi": 150 }));
    bench.drain(&stub);
    shown(&bench, &brute(150, rect, |_| true), Units::Millimeters);

    bench.run("meter.area", area.clone());
    // The poll starts the job; its result, arriving after the clear, is of an older generation.
    bench.session.poll(&bench.jobs);
    assert!(bench.session.busy(), "the meter job runs");
    bench.run("meter.clear", json!({}));
    bench.drain(&stub);
    assert_eq!(bench.view().meter().mark, None);
    assert!(bench.view().meter().readings.is_empty());
    let under = bench.try_run("meter.point", json!({ "page": 1, "x": 100.0, "y": -10.0 }));
    assert_eq!(under.unwrap_err().code, "meter.outside");
    let far = bench
        .try_run(
            "meter.area",
            json!({ "page": 9, "left": 0, "bottom": 0, "right": 9, "top": 9 }),
        )
        .unwrap_err();
    assert_eq!(
        (far.code, far.get("reason")),
        (
            "command.settings",
            Some(format!("page is 1–{}", bench.view().pages()).as_str())
        )
    );
    let hidden = bench
        .try_run("meter.point", json!({ "page": 2, "x": 100.0, "y": 100.0 }))
        .unwrap_err();
    assert_eq!(
        (hidden.code, hidden.get("reason")),
        ("command.settings", Some("page is the page shown, 1"))
    );
    // A failed reading: its error shown, its mark cleared.
    bench.run("meter.area", area.clone());
    let generation = bench.session.views[&w].meter_generation;
    let failed = Err(JobError::Failed(Error::new("draw.page")));
    assert!(bench.session.apply_meter(w, generation, failed));
    assert_eq!(bench.view().meter().mark, None, "a failed reading");
    assert!(bench.view().message().is_some());
    bench.run("meter.area", area.clone());
    bench.run("view.page.go", json!({ "page": 2 }));
    assert_eq!(bench.view().meter().mark, None, "a page change");
    bench.run("view.page.go", json!({ "page": 1 }));
    bench.run("meter.area", area);
    bench.open(&folder.file("again.pdf", &inks_pdf()));
    bench.drain(&stub);
    assert_eq!(bench.view().meter().mark, None, "an opening");
}

/// an area read below
/// the measurement resolution, too large for the memory cap at it (`held_ppi`), names both
/// resolutions in the box's last line; a reading at the setting names none (`the_held_reading`).
#[test]
fn a_capped_area_names_its_resolution() {
    let stub = Stub::inks();
    let folder = Folder::new("meter-capped");
    let mut bench = open_bench(&stub, &folder);
    let w = bench.window;
    bench.run("tool.pick", json!({ "id": METER }));
    let (rect, area) = die_cut_area();
    bench.run("meter.area", area);
    // The job's result for an area too large: read at a ppi below the setting.
    let setting = bench.session.meter_ppi(w);
    let low = setting / 2;
    let capped = brute(low, rect, |_| true);
    let generation = bench.session.views[&w].meter_generation;
    let result: Box<dyn std::any::Any + Send> = Box::new((capped.clone(), None::<u8>));
    assert!(bench.session.apply_meter(w, generation, Ok(result)));
    let mut expected = expected_area(&bench, rect, &capped, Units::Millimeters);
    expected.push(format!(
        "Read at {low} ppi: the area is too large for {setting} ppi"
    ));
    assert_eq!(boxed(&bench), expected);
}

/// the Inks section shows nothing of the tool: with one point, with three, under
/// a held button and with an area, each before and after its reading, its rows are the Hand's.
#[test]
fn the_inks_section_is_the_hands() {
    let stub = Stub::inks();
    let folder = Folder::new("meter-section");
    let mut bench = open_bench(&stub, &folder);
    let rows = |bench: &Bench| {
        let panel = bench.registrar.find_panel(crate::panels::INKS);
        let of = crate::PanelView::new(&bench.session, bench.window);
        panel.expect("the section").content(&of)
    };
    bench.run("tool.pick", json!({ "id": "view.hand" }));
    let hand = rows(&bench);
    bench.run("tool.pick", json!({ "id": METER }));
    let [p1, p2] = [PANTONE_AT, DIE_CUT_AT].map(|pixel| at(300, pixel));
    let (_, area) = die_cut_area();
    for (id, settings, what) in [
        ("meter.point", held_at(p1, false), "one point"),
        ("meter.point", held_at(p2, true), "two points"),
        ("meter.point", held_at(p1, true), "three points"),
        ("meter.live", json!({ "at": place(p2) }), "a held button"),
        ("meter.area", area, "an area"),
    ] {
        bench.run(id, settings);
        assert_eq!(rows(&bench), hand, "{what}");
        bench.drain(&stub);
        assert_eq!(rows(&bench), hand, "{what}, read");
    }
}




#[test]
fn the_held_points() {
    let stub = gated();
    let folder = Folder::new("meter-points");
    let mut bench = open_bench(&stub, &folder);
    let w = bench.window;
    bench.run("tool.pick", json!({ "id": METER }));
    let ppi = bench.view().ppi();
    // The first two in the squares of "PANTONE 485 C" and "Die cut" of the 300 ppi raster, the
    // fourth far from them.
    let [p1, p2] = [PANTONE_AT, DIE_CUT_AT].map(|pixel| at(300, pixel));
    let [p3, p4] = [(100, 60), (300, 400)].map(|pixel| at(ppi, pixel));
    let all = |_: &str| true;

    let calls = stub.calls();
    hold(&mut bench, p1, false);
    bench.poll_until(|_| stub.calls() == calls + 1);
    for p in [p2, p3] {
        hold(&mut bench, p, true);
        bench.session.poll(&bench.jobs);
        assert_eq!(meter_jobs(&bench), 1, "one job at a time");
    }
    assert!(bench.view().meter().readings.is_empty());
    let of = |ppi: u32| [p1, p2, p3].map(|p| pixel(ppi, p, all));
    let seen = expected_rows(&bench, &of(ppi));
    assert_eq!(boxed(&bench), seen);
    while bench.session.busy() {
        stub.open_all();
        bench.session.poll(&bench.jobs);
        assert!(meter_jobs(&bench) <= 1, "one job at a time");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    check_read(&bench, &[p1, p2, p3], all, "three points");
    let read = expected_rows(&bench, &of(300));
    assert_ne!(read, seen, "the two resolutions tell apart");
    assert_eq!(boxed(&bench), read);

    // A fourth one asks its own place alone; the three readings stay meanwhile.
    let calls = stub.calls();
    hold(&mut bench, p4, true);
    bench.poll_until(|_| stub.calls() == calls + 1);
    check_read(&bench, &[p1, p2, p3], all, "the fourth to come");
    let (page, asked, region) = stub.call(calls);
    assert_eq!((page, asked), (1, 300));
    let asks = |p: PagePoint| {
        let pixel = |s: f64| (s * 300.0 / 72.0) as u32;
        (region.x..region.x + region.width).contains(&pixel(p.x))
            && (region.y..region.y + region.height).contains(&pixel(842.0 - p.y))
    };
    assert!(
        asks(p4) && ![p1, p2, p3].into_iter().any(asks),
        "{region:?}"
    );
    bench.drain(&stub);
    assert_eq!(stub.calls(), calls + 1);
    check_read(&bench, &[p1, p2, p3, p4], all, "four points");

    // Another kind: every one again.
    bench.run("ink.kind", json!({ "ink": DIE_CUT, "kind": "technical" }));
    bench.drain(&stub);
    let counted = |name: &str| name != DIE_CUT;
    assert_ne!(
        pixel(300, p2, counted).total_sum,
        pixel(300, p2, all).total_sum
    );
    check_read(&bench, &[p1, p2, p3, p4], counted, "a kind changed");

    // At most eight, and the refusal's message goes with the next point.
    for step in 5..=8 {
        hold(&mut bench, at(ppi, (30 * step, 20)), true);
    }
    let eight = held(&bench);
    assert_eq!(eight.len(), 8);
    let ninth = bench.try_run("meter.point", held_at(p1, true)).unwrap_err();
    assert_eq!((ninth.code, ninth.get("n")), ("meter.full", Some("8")));
    assert_eq!(held(&bench), eight, "the eight stay");
    // As the shell does with a refusal.
    bench.session.refuse(w, ninth);
    hold(&mut bench, p1, false);
    assert_eq!(held(&bench), [p1]);
    assert_eq!(bench.message(), None);

    // A stop and a failure with the fourth reading to come: the fourth goes, the three stay.
    for p in [p2, p3] {
        hold(&mut bench, p, true);
    }
    bench.drain(&stub);
    let three = [p1, p2, p3];
    check_read(&bench, &three, counted, "three again");
    hold(&mut bench, p4, true);
    bench.session.poll(&bench.jobs);
    assert_eq!(meter_jobs(&bench), 1, "the fourth's job");
    let generation = bench.session.views[&w].meter_generation;
    bench.session.stop_drawing(w);
    let late = Ok(Box::new(pixel(300, p4, counted)) as Box<_>);
    assert!(!bench.session.apply_meter(w, generation, late));
    bench.drain(&stub);
    assert_eq!(held(&bench), three);
    check_read(&bench, &three, counted, "stopped");
    let other = at(ppi, (200, 300));
    hold(&mut bench, other, true);
    bench.drain(&stub);
    check_read(&bench, &[p1, p2, p3, other], counted, "one after a stop");

    hold(&mut bench, p4, true);
    let generation = bench.session.views[&w].meter_generation;
    let failed = Err(JobError::Failed(Error::new("draw.page")));
    assert!(bench.session.apply_meter(w, generation, failed));
    bench.drain(&stub);
    assert_eq!(held(&bench), [p1, p2, p3, other]);
    check_read(&bench, &[p1, p2, p3, other], counted, "a failure");
    assert_eq!(bench.message(), Some("draw.page"));

    // A stop while read points are read again: all stay with the view's values, none is asked
    // until one more point comes, then all are.
    for (p, add) in [(p1, false), (p2, true), (p3, true)] {
        hold(&mut bench, p, add);
    }
    bench.drain(&stub);
    bench.run("ink.kind", json!({ "ink": DIE_CUT, "kind": "normal" }));
    bench.session.poll(&bench.jobs);
    assert!(bench.view().meter().readings.is_empty(), "dropped");
    assert_eq!(meter_jobs(&bench), 1, "asked again");
    bench.session.stop_drawing(w);
    bench.drain(&stub);
    for _ in 0..3 {
        bench.session.poll(&bench.jobs);
        assert_eq!(meter_jobs(&bench), 0, "no job after a stop");
    }
    assert_eq!(held(&bench), three, "all stay");
    assert!(bench.view().meter().readings.is_empty());
    assert_eq!(boxed(&bench), seen);
    hold(&mut bench, p4, true);
    bench.drain(&stub);
    let four = [p1, p2, p3, p4];
    check_read(&bench, &four, all, "all after one more");

    // A turn, a zoom and another tool keep them.
    let shown = boxed(&bench);
    for (id, settings) in [
        ("view.turn.clockwise", json!({})),
        ("view.zoom.in", json!({})),
        ("tool.pick", json!({ "id": "view.hand" })),
    ] {
        bench.run(id, settings);
        bench.session.poll(&bench.jobs);
        assert_eq!(meter_jobs(&bench), 0, "{id}: no meter job");
        bench.drain(&stub);
        check_read(&bench, &four, all, id);
    }
    bench.run("tool.pick", json!({ "id": METER }));
    assert_eq!(boxed(&bench), shown, "they are back");

    // A plain point in place of the read ones, stopped before its reading: nothing is left.
    hold(&mut bench, p4, false);
    bench.session.poll(&bench.jobs);
    bench.session.stop_drawing(w);
    assert_eq!(bench.view().meter().mark, None);

    // One mark at a time; a page change and an opening take it.
    let (_, area) = die_cut_area();
    hold(&mut bench, p1, false);
    bench.drain(&stub);
    check_read(&bench, &[p1], all, "a plain one after a stop");
    bench.run("meter.area", area);
    assert!(matches!(
        bench.view().meter().mark,
        Some(MeterMark::Area(_))
    ));
    hold(&mut bench, p2, true);
    assert_eq!(held(&bench), [p2], "a list starts with it");
    bench.run("view.page.go", json!({ "page": 2 }));
    assert_eq!(bench.view().meter().mark, None, "a page change");
    bench.run("view.page.go", json!({ "page": 1 }));
    the_shifted_points(&mut bench, &stub);
    hold(&mut bench, p1, false);
    bench.open(&folder.file("again.pdf", &inks_pdf()));
    bench.drain(&stub);
    assert_eq!(bench.view().meter().mark, None, "an opening");
    the_points_in_a_copy();
}

/// over a repeat a point keeps its place in a copy and reads its home there, a
/// shifted ink through the seam as on the screen; an area stays in one copy; off, all are at home.
/// The frame is whole pixels at 288 ppi, so there its copies stand exactly.
fn the_points_in_a_copy() {
    let (left, top, wide, high) = (100.0, 200.0, 170.0, 110.0);
    let frame = [left, top, left + wide, top + high];
    let stub = Stub::known(Stub {
        boxes: PageBoxes {
            trim: super::shown(true, frame),
            ..STUB_BOXES
        },
        ..Arc::into_inner(gated()).unwrap()
    });
    let folder = Folder::new("meter-copy");
    let mut bench = open_bench(&stub, &folder);
    let w = bench.window;
    let all = |_: &str| true;
    bench.run("repeat.on", json!({}));
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    // Two pixels right of the seam between the own copy and its right neighbor, in the middle.
    let [x, y] = bench
        .view()
        .area_point([left + wide, top + high / 2.0])
        .expect("a page");
    let [middle, level] = bench.view().center();
    bench.run("view.pan", json!({ "dx": middle - x, "dy": level - y }));
    bench.drain(&stub);
    let home = at(288, (400 + 2, 800 + 220));
    let off = |dx: f64, dy: f64| PagePoint {
        x: home.x + dx * wide,
        y: home.y - dy * high,
        ..home
    };
    let points = [home, off(1.0, 0.0), off(-1.0, 1.0)];
    for (n, p) in points.iter().enumerate() {
        hold(&mut bench, *p, n > 0);
    }
    bench.drain(&stub);
    assert_eq!(held(&bench), points, "where they were clicked");
    check_read(&bench, &[home; 3], all, "their home");
    carry(&mut bench, points[1]);
    let Live::Ready(carried) = live(&bench) else {
        panic!("the tiles are held");
    };
    assert_eq!(said(&carried), said(&pixel(288, home, all)), "carried");

    // Shifted, each ink of the right neighbor comes from its own place, through the seam for some.
    bench.run("misregistration.apart", json!({ "apart": 2 }));
    bench.run("check.pick", json!({ "id": MISREGISTRATION, "on": true }));
    let apart = |bench: &Bench| bench.session.apart(w).expect("a document");
    let through = |bench: &Bench, name: &str| apart(bench).offset(name, 288)[0] > 2;
    while !through(&bench, "Cyan") {
        bench.run("misregistration.again", json!({}));
    }
    bench.drain(&stub);
    let mut expected = BTreeMap::new();
    for (index, (name, _)) in page_inks(1).iter().enumerate() {
        let [dx, dy] = apart(&bench).offset(name, 288);
        let x = 400 + (2 - dx).rem_euclid(680) as u32;
        let y = 800 + (220 - dy).rem_euclid(440) as u32;
        expected.insert(name.to_string(), u64::from(value(1, index, x, y)));
    }
    for reading in &bench.view().meter().readings {
        assert_eq!(reading.sums, expected, "shifted, in every copy");
    }
    assert_eq!(bench.view().meter().readings.len(), 3);
    carry(&mut bench, points[1]);
    let Live::Ready(carried) = live(&bench) else {
        panic!("the tiles are held");
    };
    assert_eq!(carried.sums, expected, "carried, shifted");
    bench.run("check.pick", json!({ "id": MISREGISTRATION, "on": false }));

    // Off, the points are at home.
    bench.run("repeat.on", json!({}));
    bench.drain(&stub);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let at_home = |p: &PagePoint| near(p.x, home.x) && near(p.y, home.y);
    assert!(held(&bench).iter().all(at_home), "{:?}", held(&bench));
    check_read(&bench, &[home; 3], all, "at home");

    // An area: the drag stops at the seam it comes to, a command's is cut to its middle's copy.
    bench.run("repeat.on", json!({}));
    bench.drain(&stub);
    let area = |bench: &Bench| match bench.view().meter().mark {
        Some(MeterMark::Area(rect)) => [rect.left, rect.right].map(|x| x - left),
        _ => panic!("an area"),
    };
    bench.run("meter.mode", json!({ "mode": "area" }));
    let mut tool = tool_of(&bench);
    let at_x = |x: f64| point(left + x, home.y);
    send(
        &mut bench,
        &mut tool,
        &event(PointerKind::Down, 0.0, at_x(30.0)),
    );
    send(
        &mut bench,
        &mut tool,
        &event(PointerKind::Move, 300.0, at_x(wide + 40.0)),
    );
    send(
        &mut bench,
        &mut tool,
        &event(PointerKind::Up, 300.0, at_x(wide + 40.0)),
    );
    let is = |bench: &Bench, [from, to]: [f64; 2]| {
        let [is_from, is_to] = area(bench);
        assert!(near(is_from, from) && near(is_to, to), "{is_from}, {is_to}");
    };
    is(&bench, [30.0, wide]);
    let rect = json!({
        "page": 1, "left": left + wide - 10.0, "right": left + wide + 50.0,
        "bottom": home.y - 10.0, "top": home.y + 10.0,
    });
    bench.run("meter.area", rect);
    is(&bench, [wide, wide + 50.0]);
    bench.drain(&stub);
    let of_copy = bench.view().meter().readings.clone();
    bench.run("repeat.on", json!({}));
    bench.drain(&stub);
    is(&bench, [0.0, 50.0]);
    assert_eq!(bench.view().meter().readings, of_copy, "the same artwork");

    // What was held before the repeat, a point outside the frame and an area over its edge, stands
    // there again as it goes off, though the frame was by another box between.
    let meter = |bench: &Bench| {
        let meter = bench.view().meter();
        (meter.mark.clone(), meter.readings.clone())
    };
    let over = json!({
        "page": 1, "left": left - 10.0, "right": left + 50.0,
        "bottom": home.y - 10.0, "top": home.y + 10.0,
    });
    for (id, mark) in [
        ("meter.point", held_at(at(288, (360, 820)), false)),
        ("meter.area", over),
    ] {
        bench.run(id, mark);
        bench.drain(&stub);
        let before = meter(&bench);
        bench.run("repeat.on", json!({}));
        bench.drain(&stub);
        assert_ne!(meter(&bench).1, before.1, "{id}: of the copy it is in");
        bench.run("repeat.by", json!({ "frame": "media" }));
        bench.drain(&stub);
        bench.run("repeat.on", json!({}));
        bench.drain(&stub);
        assert_eq!(meter(&bench), before, "{id}");
        bench.run("repeat.by", json!({ "frame": "trim" }));
    }
}

/// while the picture has its inks shifted, a point gives each ink at the
/// place it came from, at the picture's ppi: the sheet's edge and a place the inks have left
/// too. Other ways and another ppi read it again, the ppi only with its picture on the screen. An
/// area is of the file and is read once.
fn the_shifted_points(bench: &mut Bench, stub: &Stub) {
    let w = bench.window;
    bench.run("view.turn.counterclockwise", json!({}));
    bench.run("ink.kind", json!({ "ink": DIE_CUT, "kind": "technical" }));
    bench.run("misregistration.apart", json!({ "apart": 2 }));
    bench.run("check.pick", json!({ "id": MISREGISTRATION, "on": true }));
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    to_corner(&mut bench.session, w, [false, false]);
    bench.drain(stub);
    let counted = |name: &str| name != DIE_CUT;
    // By the rule of the stub's plates: the sample the ink's own offset away, 0 off the sheet.
    let moved = |bench: &Bench, ppi: u32, p: PagePoint| {
        let apart = bench.session.apart(w).expect("a document");
        let side = 72.0 / f64::from(ppi);
        let [x, y] = [p.x, 842.0 - p.y].map(|s| (s / side).floor() as i32);
        let (mut sums, mut total) = (BTreeMap::new(), 0);
        for (index, (name, _)) in page_inks(1).iter().enumerate() {
            let [dx, dy] = if counted(name) {
                apart.offset(name, ppi)
            } else {
                [0, 0]
            };
            let v = match (u32::try_from(x - dx), u32::try_from(y - dy)) {
                (Ok(x), Ok(y)) => u64::from(value(1, index, x, y)),
                _ => 0,
            };
            sums.insert(name.to_string(), v);
            total += if counted(name) { v } else { 0 };
        }
        (ppi, sums, total, total as u32)
    };
    let read = |bench: &Bench| -> Vec<_> {
        let readings = bench.view().meter().readings.iter();
        readings
            .map(|r| (r.ppi, r.sums.clone(), r.total_sum, r.total_max))
            .collect()
    };

    // In the squares of Black and the two spots, at the sheet's corner, and where Black was.
    let mut points: Vec<PagePoint> = [(28, 28), (28, 60), (28, 92), (0, 0)]
        .map(|pixel| at(288, pixel))
        .to_vec();
    let mut inside = (16..40).flat_map(|y| (16..40).map(move |x| (x, y)));
    let left = inside.find(|pixel| {
        let (_, sums, ..) = moved(bench, 288, at(288, *pixel));
        sums["Black"] == 0 && sums["PANTONE 485 C"] == 0
    });
    points.push(at(288, left.expect("the inks have parted")));
    let expected = |bench: &Bench, ppi: u32| -> Vec<_> {
        points.iter().map(|p| moved(bench, ppi, *p)).collect()
    };
    for (n, p) in points.iter().enumerate() {
        hold(bench, *p, n > 0);
    }
    bench.drain(stub);
    let first = read(bench);
    assert_eq!(first, expected(bench, 288));
    assert!(first[3].1["Cyan"] == 0 || first[3].1["Magenta"] == 0);
    let says = "Inks shifted, as on the screen".to_string();
    assert!(boxed(bench).contains(&says), "{:?}", boxed(bench));
    // the state alone, with no picture asked: the file has no layers to switch.
    let switched = "Layers not as printed".to_string();
    let switch = |bench: &mut Bench, choice: LayerChoice| {
        let view = bench.session.views.get_mut(&w).expect("the window");
        view.layers.choice = choice;
    };
    switch(bench, LayerChoice::States(Vec::new()));
    assert_eq!(boxed(bench)[..2], [says, switched.clone()]);
    switch(bench, LayerChoice::Document);
    assert!(!boxed(bench).contains(&switched));
    carry(bench, points[1]);
    let Live::Ready(carried) = live(bench) else {
        panic!("the tiles are held");
    };
    assert_eq!(carried.sums, first[1].1, "carried");

    bench.run("misregistration.again", json!({}));
    bench.drain(stub);
    let again = read(bench);
    assert_eq!(again, expected(bench, 288), "other ways");
    assert_ne!(again, first);

    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    let Live::Ready(carried) = live(bench) else {
        panic!("the former picture's tiles are held");
    };
    assert_eq!((carried.ppi, &carried.sums), (288, &again[1].1));
    for _ in 0..3 {
        bench.session.poll(&bench.jobs);
    }
    assert_eq!(read(bench), again, "the former picture is on the screen");
    bench.drain(stub);
    assert_eq!(read(bench), expected(bench, 144), "the zoom's picture");

    let (_, area) = die_cut_area();
    bench.run("meter.area", area);
    bench.drain(stub);
    let of_file = read(bench);
    assert_eq!(of_file.len(), 1);
    assert_eq!(of_file[0].0, 300, "at the measurement resolution");
    let says = "In the file, not on the print".to_string();
    assert!(boxed(bench).contains(&says), "{:?}", boxed(bench));
    switch(bench, LayerChoice::States(Vec::new()));
    let lines = boxed(bench);
    assert_eq!(lines[lines.len() - 2..], [says, switched]);
    switch(bench, LayerChoice::Document);
    let generation = bench.session.views[&w].meter_generation;
    bench.run("misregistration.again", json!({}));
    bench.drain(stub);
    assert_eq!(bench.session.views[&w].meter_generation, generation);
    assert_eq!(read(bench), of_file, "not read again");
    bench.run("check.pick", json!({ "id": MISREGISTRATION, "on": false }));
    bench.run("ink.kind", json!({ "ink": DIE_CUT, "kind": "normal" }));
    bench.drain(stub);
}

/// an arrow's step of a held point, `meter.point` with its `place`.
#[test]
fn a_held_point_moves() {
    let stub = gated();
    let folder = Folder::new("meter-place");
    let mut bench = open_bench(&stub, &folder);
    let w = bench.window;
    bench.run("tool.pick", json!({ "id": METER }));
    let [p1, p2] = [PANTONE_AT, DIE_CUT_AT].map(|pixel| at(300, pixel));
    let ppi = bench.view().ppi();
    let [p3, p4] = [(100, 60), (300, 400)].map(|pixel| at(ppi, pixel));
    let all = |_: &str| true;
    assert_ne!(
        pixel(300, p2, all).total_sum,
        pixel(300, p4, all).total_sum,
        "the two places read apart"
    );
    let put = |p: PagePoint, n: usize| json!({ "page": p.page, "x": p.x, "y": p.y, "place": n });
    for (p, add) in [(p1, false), (p2, true), (p3, true)] {
        hold(&mut bench, p, add);
    }
    bench.drain(&stub);
    let first = bench.view().meter().readings[0].clone();

    // The second goes elsewhere: the order and the numbers stay, the reading before it stands,
    // those from it on are read again.
    bench.run("meter.point", put(p4, 2));
    assert_eq!(held(&bench), [p1, p4, p3]);
    let readings = &bench.view().meter().readings;
    assert_eq!(readings.len(), 1);
    assert_eq!(said(&readings[0]), said(&first));
    bench.drain(&stub);
    check_read(&bench, &[p1, p4, p3], all, "moved");

    // A job in flight at a change leaves its value to nobody: a place never read, whose plates
    // are asked, gives way to one that reads apart from it.
    let [p5, p6] = [(200, 300), (150, 500)].map(|pixel| at(ppi, pixel));
    assert_ne!(said(&pixel(300, p5, all)), said(&pixel(300, p2, all)));
    let calls = stub.calls();
    bench.run("meter.point", put(p5, 2));
    bench.poll_until(|_| stub.calls() == calls + 1);
    let generation = bench.session.views[&w].meter_generation;
    bench.run("meter.point", put(p2, 2));
    let late = Ok(Box::new(pixel(300, p5, all)) as Box<_>);
    assert!(!bench.session.apply_meter(w, generation, late));
    bench.drain(&stub);
    check_read(&bench, &[p1, p2, p3], all, "one in flight");
    bench.run("meter.point", put(p4, 2));
    bench.drain(&stub);

    // Refused as settings: no held point of that number, or a place with `add`.
    let mut with_add = put(p2, 2);
    with_add["add"] = json!(true);
    for refused in [put(p2, 4), put(p2, 0), with_add] {
        let error = bench.try_run("meter.point", refused.clone()).unwrap_err();
        assert_eq!(error.code, "command.settings", "{refused}");
        assert_eq!(held(&bench), [p1, p4, p3], "{refused}");
        check_read(&bench, &[p1, p4, p3], all, "refused");
    }

    // A stop before the new reading keeps all three points.
    bench.run("meter.point", put(p6, 2));
    bench.session.poll(&bench.jobs);
    assert_eq!(meter_jobs(&bench), 1, "read again");
    bench.session.stop_drawing(w);
    bench.drain(&stub);
    assert_eq!(held(&bench), [p1, p6, p3]);
}



#[test]
fn a_failed_opening_leaves_no_point_unread() {
    let stub = gated();
    let folder = Folder::new("meter-opening");
    let broken = folder.file("broken.pdf", b"no PDF");
    let mut bench = Bench::new(stub.clone(), 1);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    bench.drain(&stub);
    for (pixel, started) in [((100, 60), false), ((300, 400), true)] {
        let p = at(bench.view().ppi(), pixel);
        // The one worker, held by a picture's gated call, keeps what follows queued.
        let calls = stub.calls();
        bench.run("view.zoom.in", json!({}));
        bench.poll_until(|_| stub.calls() == calls + 1);
        hold(&mut bench, p, false);
        if started {
            bench.session.poll(&bench.jobs);
            assert_eq!(meter_jobs(&bench), 1, "the point's job waits");
        }
        let readings = bench.hold_readings();
        bench.open(&broken);
        bench.session.poll(&bench.jobs);
        assert!(bench.view().opening());
        let running = bench.session.stops(w, Kind::Meter);
        assert!(
            running.iter().all(|stop| stop.is_stopped()),
            "no meter job during an opening"
        );
        drop(readings);
        bench.drain(&stub);
        assert_eq!(bench.message(), Some("open.pdf"), "started {started}");
        check_read(&bench, &[p], |_| true, "after the opening");
    }
}

fn event(kind: PointerKind, x: f64, page: Option<PagePoint>) -> PointerEvent {
    PointerEvent {
        kind,
        button: Some(Button::Primary),
        mods: Mods::default(),
        surface: SurfacePoint { x, y: 100.0 },
        page,
    }
}

fn point(x: f64, y: f64) -> Option<PagePoint> {
    Some(PagePoint { page: 1, x, y })
}

fn ran(reply: &Reply) -> (&str, &Value) {
    match reply {
        Reply::Run(invocation) => (invocation.id.as_str(), &invocation.settings),
        other => panic!("not a run: {other:?}"),
    }
}

fn row_lines(content: &[Content]) -> Vec<String> {
    let mut r = crate::Registrar::new();
    r.add(&crate::ViewExtension).unwrap();
    crate::panels::lines(r.text_tables(), &Content::List(content.to_vec()))
        .iter()
        .map(|line| line.trim().to_string())
        .collect()
}

/// The tool's answer to `e`, its command run as the shell runs it.
fn send(bench: &mut Bench, tool: &mut InkMeter, e: &PointerEvent) -> Reply {
    let reply = tool.pointer(&mut ToolContext::new(&bench.session, bench.window), e);
    obey(bench, &reply);
    reply
}

/// The right button takes back one thing, as Escape does, whatever the modifiers: the carried
/// point, the area's press, then all the points or the area; with nothing held the press is the
/// surface's.
#[test]
fn the_right_button_clears() {
    use PointerKind::{Down, Move, Up};
    let (stub, folder) = (Stub::inks(), Folder::new("meter-right"));
    let mut bench = open_bench(&stub, &folder);
    bench.run("tool.pick", json!({ "id": METER }));
    let t = &mut tool_of(&bench);
    let (a, b) = (point(50.0, 700.0), point(60.0, 690.0));
    let page = |p: Option<PagePoint>| p.expect("on the page");
    let right = |mods: Mods| PointerEvent {
        button: Some(Button::Secondary),
        mods,
        ..event(Down, 10.0, a)
    };
    let plain = || right(Mods::default());

    assert_eq!(send(&mut bench, t, &plain()), Reply::Ignored);
    hold(&mut bench, page(a), false);
    hold(&mut bench, page(b), true);
    let shifted = right(Mods::SHIFT);
    assert_eq!(
        ran(&send(&mut bench, t, &shifted)),
        ("meter.clear", &json!({}))
    );
    assert_eq!(bench.view().meter().mark, None);

    // A point carried by the left button is dropped, the held one stays until the next click.
    hold(&mut bench, page(a), false);
    send(&mut bench, t, &event(Down, 10.0, b));
    assert_eq!(
        ran(&send(&mut bench, t, &plain())),
        ("meter.live", &json!({}))
    );
    assert_eq!(send(&mut bench, t, &event(Up, 10.0, b)), Reply::Ignored);
    assert_eq!(held(&bench).len(), 1);
    assert_eq!(
        ran(&send(&mut bench, t, &plain())),
        ("meter.clear", &json!({}))
    );
    assert_eq!(bench.view().meter().mark, None);

    // An area's press in progress is ended, then the area held goes.
    bench.run("meter.mode", json!({ "mode": "area" }));
    for e in [
        event(Down, 10.0, a),
        event(Move, 20.0, b),
        event(Up, 30.0, b),
    ] {
        send(&mut bench, t, &e);
    }
    send(&mut bench, t, &event(Down, 10.0, a));
    send(&mut bench, t, &event(Move, 30.0, b));
    assert_eq!(send(&mut bench, t, &plain()), Reply::Handled);
    assert!(bench.view().meter().mark.is_some(), "the area stays");
    assert_eq!(
        ran(&send(&mut bench, t, &plain())),
        ("meter.clear", &json!({}))
    );
    assert_eq!(bench.view().meter().mark, None);
}

fn escape(bench: &mut Bench, tool: &mut InkMeter) -> Reply {
    let e = KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
        text: String::new(),
    };
    let reply = tool.key(&mut ToolContext::new(&bench.session, bench.window), &e);
    obey(bench, &reply);
    reply
}

fn obey(bench: &mut Bench, reply: &Reply) {
    if let Reply::Run(invocation) = reply
        && let Err(error) = bench.try_run(&invocation.id, invocation.settings.clone())
    {
        bench.session.refuse(bench.window, error);
    }
}

/// The overlay's rectangles, the middles of its crosses and its numbers' disks.
type Drawn = (usize, Vec<[f64; 2]>, Vec<(u16, [f64; 2])>);

fn overlay(bench: &Bench, tool: &InkMeter) -> Drawn {
    let mut overlay = Overlay::default();
    tool.overlay(&ToolView::new(&bench.session, bench.window), &mut overlay);
    let (mut rectangles, mut lines, mut numbers) = (0, Vec::new(), Vec::new());
    for mark in &overlay.marks {
        match &mark.shape {
            Shape::Rectangle { .. } => {
                assert_eq!(mark.space, Space::Page(1));
                rectangles += 1;
            }
            Shape::Line(a, b) => {
                assert_eq!(mark.space, Space::Surface);
                lines.push([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
            }
            Shape::Number { at, n } => {
                assert_eq!(mark.space, Space::Surface);
                numbers.push((*n, *at));
            }
            other => panic!("not the meter's: {other:?}"),
        }
    }
    // A cross is two lines with one middle.
    let crosses = lines.chunks(2).map(|pair| {
        assert_eq!(pair[0], pair[1]);
        pair[0]
    });
    (rectangles, crosses.collect(), numbers)
}

/// The overlay is a cross at each of `points` and its number beside it, in order.
fn check_points(bench: &Bench, tool: &InkMeter, points: &[PagePoint], what: &str) {
    let (rectangles, crosses, numbers) = overlay(bench, tool);
    assert_eq!(rectangles, 0, "{what}");
    assert_eq!(crosses.len(), points.len(), "{what}");
    let order: Vec<u16> = numbers.iter().map(|(n, _)| *n).collect();
    let expected: Vec<u16> = (1..=points.len() as u16).collect();
    assert_eq!(order, expected, "{what}");
    let view = bench.view();
    for ((cross, (_, disk)), p) in crosses.iter().zip(&numbers).zip(points) {
        let shown = view.shown_point(p.x, p.y).unwrap();
        let spot = view.area_point(shown).unwrap();
        let near = |a: f64, b: f64, by: f64| ((a - b).abs() - by).abs() < 1e-9;
        assert!((0..2).all(|i| near(cross[i], spot[i], 0.0)), "{what}");
        assert!((0..2).all(|i| near(disk[i], spot[i], 13.0)), "{what}");
    }
}

/// the tool's events in both modes, its overlay, its options.
#[test]
fn the_tools_events() {
    use PointerKind::{Down, Leave, Move, Up};
    let stub = Stub::inks();
    let folder = Folder::new("meter-tool");
    let mut bench = open_bench(&stub, &folder);
    bench.run("tool.pick", json!({ "id": METER }));
    let mut tool = tool_of(&bench);
    let t = &mut tool;
    let [a, b, c] = [(50.0, 700.0), (60.0, 690.0), (70.0, 680.0)].map(|(x, y)| point(x, y));
    let page = |p: Option<PagePoint>| p.expect("on the page");
    let live = |p: Option<PagePoint>, add: bool| json!({ "at": place(page(p)), "add": add });
    let shift = |e: PointerEvent, shift: bool| PointerEvent {
        mods: Mods {
            shift,
            ..Mods::default()
        },
        ..e
    };

    assert_eq!(escape(&mut bench, t), Reply::Ignored, "nothing held");
    let off = send(&mut bench, t, &event(Down, 10.0, None));
    assert_eq!(off, Reply::Ignored, "a press off the page");
    // Shift counts at the press: each Move and the Up have the other Shift.
    for add in [false, true] {
        let down = send(&mut bench, t, &shift(event(Down, 10.0, a), add));
        assert_eq!(ran(&down), ("meter.live", &live(a, add)));
        let moved = send(&mut bench, t, &shift(event(Move, 20.0, b), !add));
        assert_eq!(ran(&moved), ("meter.live", &live(b, add)));
        let shown = if add {
            vec![page(c), page(b)]
        } else {
            vec![page(b)]
        };
        check_points(&bench, t, &shown, "carried");
        let up = send(&mut bench, t, &shift(event(Up, 30.0, c), !add));
        assert_eq!(ran(&up), ("meter.point", &held_at(page(c), add)));
        assert_eq!(bench.view().meter().carried, None);
    }
    assert_eq!(held(&bench), [page(c), page(c)]);

    // Without Shift the carried point is drawn alone; off the page it stays where it was last.
    send(&mut bench, t, &event(Down, 10.0, a));
    send(&mut bench, t, &event(Move, 20.0, b));
    let off = send(&mut bench, t, &event(Move, 900.0, None));
    assert_eq!(off, Reply::Handled);
    check_points(&bench, t, &[page(b)], "without Shift");
    let up = send(&mut bench, t, &event(Up, 900.0, None));
    assert_eq!(ran(&up), ("meter.point", &held_at(page(b), false)));

    // A press ended by Escape or a lost focus holds nothing and takes nothing.
    for by in ["Escape", "Leave"] {
        send(&mut bench, t, &event(Down, 10.0, a));
        let end = if by == "Escape" {
            escape(&mut bench, t)
        } else {
            send(&mut bench, t, &event(Leave, 10.0, None))
        };
        assert_eq!(ran(&end), ("meter.live", &json!({})), "{by}");
        let up = send(&mut bench, t, &event(Up, 10.0, a));
        assert_eq!(up, Reply::Ignored, "{by}");
        check_points(&bench, t, &[page(b)], by);
    }

    // With eight held a Shift-press asks the point at once, and its refusal tells why.
    while held(&bench).len() < 8 {
        hold(&mut bench, page(c), true);
    }
    let down = send(&mut bench, t, &shift(event(Down, 10.0, a), true));
    assert_eq!(ran(&down), ("meter.point", &held_at(page(a), true)));
    assert_eq!(bench.message(), Some("meter.full"));
    let up = send(&mut bench, t, &shift(event(Up, 10.0, a), true));
    assert_eq!((up, held(&bench).len()), (Reply::Ignored, 8));
    assert_eq!(ran(&escape(&mut bench, t)), ("meter.clear", &json!({})));
    assert_eq!(bench.view().meter().mark, None);

    // Another tool and back in a press: nothing is carried.
    send(&mut bench, t, &event(Down, 10.0, a));
    for id in ["view.hand", METER] {
        bench.run("tool.pick", json!({ "id": id }));
    }
    let moved = send(&mut bench, t, &event(Move, 20.0, b));
    assert_eq!(moved, Reply::Ignored, "switched away and back");

    // The disk stays inside the surface: a point 5 px from its right top corner.
    bench.run("view.zoom.set", json!({ "scale": 3.0 }));
    let corner = bench.view().user_point([795.0, 5.0]);
    hold(&mut bench, page(corner), false);
    check_points(&bench, t, &[page(corner)], "a corner");
    let (_, _, disks) = overlay(&bench, t);
    let (_, [x, y]) = disks[0];
    let reach = 8.75;
    assert!(x - reach >= 0.0 && x + reach <= 800.0, "{x}");
    assert!(y - reach >= 0.0 && y + reach <= 600.0, "{y}");
    bench.run("view.zoom.fit", json!({}));

    // The options: the switch and the mode's hint alone; the switch's second option is Area.
    let options = |bench: &Bench, tool: &InkMeter| {
        let options = tool.options(&ToolView::new(&bench.session, bench.window));
        let Some(Content::List(items)) = options else {
            panic!("a list")
        };
        let [
            Content::Choice {
                options, chosen, ..
            },
            hint,
        ] = items.as_slice()
        else {
            panic!("a choice and a hint: {items:?}")
        };
        let hint = row_lines(std::slice::from_ref(hint)).concat();
        (options[1].1.clone(), *chosen, hint)
    };
    let (area, chosen, hint) = options(&bench, t);
    assert_eq!(chosen, Some(0));
    assert!(hint.starts_with("Click: a point"), "{hint}");
    bench.run(&area.id, area.settings);
    let (_, chosen, hint) = options(&bench, t);
    assert_eq!(
        (bench.view().meter().mode, chosen),
        (MeterMode::Area, Some(1))
    );
    assert!(hint.starts_with("Drag: an area"), "{hint}");

    // Area: a drag holds it, off the page at the last point over it; a click and a press cut
    // short leave the former mark.
    let drag = |from: Option<PagePoint>, to: Option<PagePoint>| {
        let (from, to) = (page(from), page(to));
        json!({ "page": 1, "left": from.x, "bottom": from.y, "right": to.x, "top": to.y })
    };
    for (end, last) in [(c, c), (None, b)] {
        assert_eq!(send(&mut bench, t, &event(Down, 10.0, a)), Reply::Handled);
        assert_eq!(send(&mut bench, t, &event(Move, 20.0, b)), Reply::Handled);
        let up = send(&mut bench, t, &event(Up, 30.0, end));
        assert_eq!(ran(&up), ("meter.area", &drag(a, last)));
    }
    let mark = bench.view().meter().mark.clone();
    assert!(matches!(mark, Some(MeterMark::Area(_))));
    send(&mut bench, t, &event(Down, 10.0, a));
    let click = send(&mut bench, t, &event(Up, 12.0, c));
    assert_eq!(click, Reply::Handled, "a click holds nothing");
    for by in ["Escape", "Leave"] {
        send(&mut bench, t, &event(Down, 10.0, a));
        let end = if by == "Escape" {
            escape(&mut bench, t)
        } else {
            send(&mut bench, t, &event(Leave, 10.0, None))
        };
        assert_eq!(end, Reply::Handled, "{by}");
        let up = send(&mut bench, t, &event(Up, 30.0, c));
        assert_eq!(up, Reply::Ignored, "{by}");
    }
    assert_eq!(bench.view().meter().mark, mark, "the former mark stays");
    bench.run("meter.clear", json!({}));

    // A press cut from outside: by the tool switched away and back, a page change, an opening.
    let again = folder.file("again.pdf", &inks_pdf());
    for by in ["tool", "page", "opening"] {
        send(&mut bench, t, &event(Down, 10.0, a));
        send(&mut bench, t, &event(Move, 20.0, b));
        assert_eq!(overlay(&bench, t).0, 1, "{by}: the drag is drawn");
        match by {
            "tool" => {
                for id in ["view.hand", METER] {
                    bench.run("tool.pick", json!({ "id": id }));
                }
            }
            "page" => {
                for page in [2, 1] {
                    bench.run("view.page.go", json!({ "page": page }));
                }
            }
            _ => {
                bench.open(&again);
                bench.drain(&stub);
            }
        }
        assert_eq!(overlay(&bench, t).0, 0, "{by}: no rectangle");
        let moved = send(&mut bench, t, &event(Move, 25.0, b));
        let up = send(&mut bench, t, &event(Up, 30.0, c));
        assert_eq!((moved, up), (Reply::Ignored, Reply::Ignored), "{by}");
    }
    assert_eq!(bench.view().meter().mark, None);
    assert_eq!(
        bench.view().meter().mode,
        MeterMode::Area,
        "the switch stays"
    );
}

/// The box's lines for points: the page's inks with a column for each reading, the total.
fn expected_rows(bench: &Bench, readings: &[Reading]) -> Vec<String> {
    let cells = |text: &dyn Fn(&Reading) -> String| {
        let cells: Vec<String> = readings.iter().map(text).collect();
        format!("| {}", cells.join(" "))
    };
    let numbers: Vec<String> = (1..=readings.len()).map(|n| n.to_string()).collect();
    let mut rows = vec![
        "-".into(),
        String::new(),
        format!("| {}", numbers.join(" ")),
    ];
    for (name, _) in page_inks(1) {
        let technical = bench.view().inks().kind(name) == ifpdf_view_drawing::InkKind::Technical;
        rows.extend(["-".into(), format!("# {name}")]);
        rows.push(cells(&|r| {
            let value = percent(r.sums[name], r.pixels);
            if technical {
                format!("({value})")
            } else {
                value
            }
        }));
    }
    rows.extend(["----".into(), "-".into(), "Total, %".into()]);
    rows.push(cells(&|r| percent(r.total_sum, r.pixels)));
    rows
}

/// the pop-up's rows: for points a column each and every ink of the page,
/// zeros too; of more than twelve inks every one above 0.0 somewhere; for an area its size,
/// every ink above 0.0 and its totals. Of two points, the second is
/// of the view's tiles until its reading comes.
#[test]
fn the_box_lists_every_ink() {
    let stub = Stub::inks();
    let folder = Folder::new("meter-box");
    let mut bench = open_bench(&stub, &folder);
    let w = bench.window;
    bench.run("tool.pick", json!({ "id": METER }));
    bench.run("ink.kind", json!({ "ink": DIE_CUT, "kind": "technical" }));
    let two = [PANTONE_AT, DIE_CUT_AT].map(|pixel| at(300, pixel));
    hold(&mut bench, two[0], false);
    bench.drain(&stub);
    hold(&mut bench, two[1], true);
    let [first, second] = two.map(|p| pixel(300, p, |name| name != DIE_CUT));
    let ppi = bench.view().ppi();
    let seen = pixel(ppi, two[1], |name| name != DIE_CUT);
    let one_live = expected_rows(&bench, &[first.clone(), seen]);
    assert_eq!(boxed(&bench), one_live);
    let ppis = |bench: &Bench| -> Vec<u32> {
        bench
            .view()
            .meter()
            .readings
            .iter()
            .map(|r| r.ppi)
            .collect()
    };
    assert_eq!(ppis(&bench), [300], "the second is of the tiles");
    bench.drain(&stub);
    assert_eq!(ppis(&bench), [300, 300], "both held");
    let tool = tool_of(&bench);
    let popup = tool
        .popup(&ToolView::new(&bench.session, w))
        .expect("a box");
    let page: Vec<&str> = page_inks(1).into_iter().map(|(name, _)| name).collect();
    assert!(names(&bench).contains(&"White".to_string()), "listed");
    assert!(!page.contains(&"White"), "not on the page");
    let expected = expected_rows(&bench, &[first, second]);
    assert!(expected.contains(&"| (0.0) (100.0)".to_string()));
    assert_eq!(row_lines(std::slice::from_ref(&popup.rows)), expected);
    assert_eq!(popup.width, 184.0 + 2.0 * 52.0);
    assert_eq!((popup.clear.len(), popup.clear[1]), (2, popup.target));

    // The guest's inks of a view with fourteen spot inks on its page, in its unit.
    let inks: Vec<wire::ListedInk> = (1..=14)
        .map(|i| wire::ListedInk {
            name: format!("Spot {i}"),
            on_page: true,
            shown: true,
            kind: wire::InkKind::Normal,
            own: None,
            chosen: None,
            shade: None,
            curve: None,
        })
        .collect();
    let unit = crate::guest::unit(View::default().units());
    // Every ink at `v` but those of `zeros`, by number.
    let reading = |v: u64, zeros: &[u64]| wire::Values {
        page: 1,
        ppi: 72,
        region: [0, 0, 0, 0],
        pixels: 1,
        sums: (1..=14u64)
            .map(|i| (format!("Spot {i}"), if zeros.contains(&i) { 0 } else { v }))
            .collect(),
        total_sum: 14 * v,
        total_max: 14 * v as u32,
    };
    let listed = |rows: &[wire::Content]| {
        // The inks are the rows of the one nested list, the part that gives way in the window, and
        // nothing else is in it; with no ink there is no list.
        let lines = row_lines(&of_guest(rows.to_vec()));
        let ink = |line: &&String| line.starts_with("# ");
        let lists = rows.iter().filter_map(|row| match row {
            wire::Content::List(rows) => Some(rows.clone()),
            _ => None,
        });
        let lists: Vec<Vec<wire::Content>> = lists.collect();
        assert!(lists.len() < 2, "{} lists: {lines:?}", lists.len());
        let list = lists.concat();
        let own = row_lines(&of_guest(list.clone()));
        assert!(!lines.iter().any(|line| line.starts_with('+')), "{lines:?}");
        assert_eq!(own.iter().filter(ink).count(), list.len(), "{own:?}");
        assert_eq!(lines.iter().filter(ink).count(), list.len(), "{lines:?}");
        list.len()
    };
    let fewer = [Some(reading(1, &[2, 5, 9])), Some(reading(1, &[2, 5]))];
    assert_eq!(listed(&points_block(&inks, 0, &fewer, None, &[])), 12);
    let every = [Some(reading(1, &[])), Some(reading(1, &[]))];
    assert_eq!(listed(&points_block(&inks, 0, &every, None, &[])), 14);
    // An ink with a plate that is not listed: in the total, so in a row above 0.0 alone.
    let beside = |v: u64| {
        let mut reading = reading(1, &[]);
        reading.sums.insert("Black".to_string(), v);
        [Some(reading)]
    };
    for (v, rows) in [(1, 15), (0, 14)] {
        assert_eq!(listed(&points_block(&inks, 0, &beside(v), None, &[])), rows);
    }

    let rect = ifpdf_view_meter::Rect {
        page: 1,
        left: 0.0,
        bottom: 0.0,
        right: 9.0,
        top: 9.0,
    };
    let rows = area_block(&inks, unit, None, rect, Some(&reading(1, &[])));
    assert_eq!(listed(&rows), 14);
    for (v, rows) in [(1, 15), (0, 14)] {
        let [reading] = beside(v);
        let area = area_block(&inks, unit, None, rect, reading.as_ref());
        assert_eq!(listed(&area), rows);
    }
    let zeros = row_lines(&of_guest(area_block(
        &inks,
        unit,
        None,
        rect,
        Some(&reading(0, &[])),
    )));
    assert!(zeros[0].starts_with("Area "), "{zeros:?}");
    let totals: Vec<&String> = zeros
        .iter()
        .filter(|line| line.starts_with("Ink area") || line.starts_with("Total"))
        .collect();
    let names = [
        "Ink area",
        "Total ink coverage, average",
        "Total ink coverage, max",
    ];
    assert_eq!(totals, names);

    // An area of 10 x 10 pt read at 72 ppi: 100 pixels of 1 pt². Two inks at 100 % (level 255)
    // over the same 50 of them: each sums 255 * 50, together 255 * 100. So the ink area is
    // 255 * 100 / 255 = 100 pt², the area itself; the mean sum of the inks is
    // 255 * 100 / (255 * 100) = 100 %; the maximum is 255 + 255 = 510 levels = 200 %.
    let half = wire::Values {
        pixels: 100,
        sums: BTreeMap::from([1, 2].map(|i| (format!("Spot {i}"), 255 * 50))),
        total_sum: 255 * 100,
        total_max: 2 * 255,
        ..reading(0, &[])
    };
    let points = crate::guest::unit(Units::Points);
    let block = area_block(&inks, points, None, rect, Some(&half));
    let lines = row_lines(&of_guest(block));
    let at = lines.iter().position(|line| line == "Ink area");
    let at = at.expect("the totals");
    // Each row's own value alone: the area without a percent, the percents without an area.
    assert_eq!(
        lines[at..],
        [
            "Ink area",
            "| 100.00 pt²",
            "-",
            "Total ink coverage, average",
            "| 100.0 %",
            "-",
            "Total ink coverage, max",
            "| 200.0 %",
        ]
    );
    let none = area_block(&inks, unit, None, rect, Some(&reading(0, &[])));
    assert_eq!(listed(&none), 0);
}

/// the point and the area's corner the tool says are those it puts.
#[test]
fn the_aim_is_what_the_meter_puts() {
    let stub = Stub::inks();
    let folder = Folder::new("161-t-a1-meter");
    let mut bench = open_bench(&stub, &folder);
    let mut tool = tool_of(&bench);
    let mut go = |bench: &mut Bench, kind: PointerKind, at: [f64; 2]| {
        let button = (kind != PointerKind::Move).then_some(Button::Primary);
        let e = PointerEvent {
            kind,
            button,
            mods: Mods::default(),
            surface: SurfacePoint { x: at[0], y: at[1] },
            page: bench.view().user_point(at),
        };
        bench.session.pointer(bench.window, &e);
        let reply = send(bench, &mut tool, &e);
        let aim = match tool.aim(&ToolView::new(&bench.session, bench.window)) {
            Aim::At { point, line: None } => point,
            other => panic!("{other:?}"),
        };
        (aim, reply)
    };
    let a = bench.view().area_point([150.3, 200.7]).unwrap();
    let b = bench.view().area_point([310.9, 290.1]).unwrap();
    let (aim, _) = go(&mut bench, PointerKind::Move, a);
    go(&mut bench, PointerKind::Down, a);
    let carried = bench.view().meter().carried.expect("carried");
    assert_eq!(aim, carried.point);
    let (aim, _) = go(&mut bench, PointerKind::Move, b);
    go(&mut bench, PointerKind::Up, b);
    assert_eq!(held(&bench), [aim]);

    bench.run("meter.mode", json!({ "mode": "area" }));
    let (start, _) = go(&mut bench, PointerKind::Move, a);
    go(&mut bench, PointerKind::Down, a);
    let (corner, _) = go(&mut bench, PointerKind::Move, b);
    let (_, reply) = go(&mut bench, PointerKind::Up, b);
    let (id, put) = ran(&reply);
    assert_eq!(id, "meter.area");
    let side = |name: &str| put[name].as_f64().unwrap();
    assert_eq!([start.x, start.y], [side("left"), side("bottom")]);
    assert_eq!([corner.x, corner.y], [side("right"), side("top")]);
}
