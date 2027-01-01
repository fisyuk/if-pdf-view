//! The Size Gauge's session tests on `inks.pdf` with the stub's boxes
//! (`STUB_BOXES`): every expected reading and point is computed here from the stub's `device`.

use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_view_document::testing::{
    EDGES_PAGE, EDGES_PANEL, EDGES_TURNED, EDGES_X, HEIGHTS_BOTH, HEIGHTS_X, edges_pdf, edges_turn,
    heights_pdf, inks_pdf, letters_pdf, page_pdf, separation,
};
use ifpdf_view_drawing::{EngineRender, LayerChoice, LetterRun, Letters, testing as drawn};
use serde_json::{Value, json};

use super::{Bench, Folder, STUB_BOXES, Stub};
use ifpdf_view_extension as wire;
use ifpdf_view_gauge::testing::{ADDRESS, DOCUMENT, FIGURES, INCH, MARK, SMALL, TAB, Told, giver};
use ifpdf_view_gauge::{Band, GaugeState, KeptSize, StateOutput, gauged};

use crate::gauge::{COLOR_DEFAULT, GAUGE, GAUGE_COLOR, GAUGE_FADING};
use crate::guest::view_point;
use crate::jobs::JobError;
use crate::session::Kind;
use crate::session::quality::key;
use crate::{
    Aim, Arrangement, Button, Content, EntryRow, Icon, Invocation, Key, KeyEvent, Mark, MarkColor,
    MenuEntry, Mods, Overlay, PointerEvent, PointerKind, PointerShape, Popup, Reply, RunContext,
    Session, Shape, Space, Style, SurfacePoint, Text, TextKey, Tool, ToolContext, ToolView,
    WindowId, WindowRequest,
};

/// The deeper zoom's jobs, here for the bench and the fake engine.
#[path = "deeper_tests.rs"]
mod deeper;

/// Where the page's painted edges are found for the catch.
#[path = "geometry_tests.rs"]
mod geometry;

const MM: f64 = 72.0 / 25.4;

fn open_bench(stub: &Arc<Stub>, folder: &Folder) -> Bench {
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    bench.drain(stub);
    // The registrar's whole points: the guests' listing, so the gauge hears the news and its
    // tool's reads are kept ready.
    (bench.registrar.give_points(&mut bench.session)).expect("the points");
    bench
}

/// The line of the settings that every tool with marks takes, on View's own
/// contents: the color of its marks, its one swatch, and its Fading in percent, each with the
/// command that sets it.
fn look_line(
    (color, pick): (MarkColor, crate::CommandId),
    (fading, set): (u32, crate::CommandId),
) -> Content {
    let colors = Content::Colors {
        label: key("look-color"),
        before: None,
        options: vec![(
            color.words(),
            color.rgb(),
            Invocation {
                id: crate::panels::MARK_PICKER.to_string(),
                settings: json!({ "id": pick.as_str(), "settings": {} }),
            },
        )],
        chosen: usize::MAX,
    };
    Content::Line(Box::new(colors), Box::new(fading_line(fading, set)))
}

/// Fading as the options bar must show it: a number field of whole percents, its command set by
/// `percent`.
fn fading_line(fading: u32, set: crate::CommandId) -> Content {
    Content::Amount {
        label: key("look-fading"),
        value: f64::from(fading),
        decimals: 0,
        unit: Text::Plain("%".to_string()),
        tip: None,
        run: Invocation {
            id: set.as_str().to_string(),
            settings: json!({ "percent": fading }),
        },
        key: "percent".to_string(),
        enabled: true,
        length: None,
        range: None,
        check: None,
    }
}

/// A level band between two heights of the page.
fn set(from: f64, to: f64) -> Value {
    json!({ "page": 1, "from_x": 100.0, "from_y": from, "to_x": 300.0, "to_y": to })
}

/// The guest's icons as View's toolbar holds them.
const GAUGE_ICON: Icon = Icon(ifpdf_view_gauge::GAUGE_ICON);
const WIDTH_ICON: Icon = Icon(ifpdf_view_gauge::WIDTH_ICON);
const ANGLE_ICON: Icon = Icon(ifpdf_view_gauge::ANGLE_ICON);

fn gauge(bench: &Bench) -> GaugeState {
    gauge_in(&bench.session, bench.window)
}

/// The gauge of `window` as its guest holds it: its `gauge.state`, answered under the feature
/// `testing` and declared nowhere, handed to it by the crate's test call; a window it
/// holds nothing of has a fresh gauge.
pub(super) fn gauge_in(session: &Session, window: WindowId) -> GaugeState {
    let request = wire::Request::Run {
        window: Some(window.0),
        command: "gauge.state".to_string(),
        settings: json!({}),
    };
    match session.call_hosted_for_test(GAUGE, request) {
        Ok(wire::Response::Output(output)) => {
            let state: Option<StateOutput> = serde_json::from_value(output).expect("its output");
            state.map(|state| state.state()).unwrap_or_default()
        }
        other => panic!("gauge.state: {other:?}"),
    }
}

/// The gauge's tool as View makes it for a window.
fn gauge_tool(bench: &Bench) -> Box<dyn Tool> {
    bench.registrar.make_tool(GAUGE).expect("the gauge's tool")
}

/// The gauge's settings as stored: its entry of `extension_settings`, each value read alone as the
/// guest reads it, with the names of the keys they moved from.
struct Stored {
    gauge_sizes: Vec<KeptSize>,
    gauge_color: String,
    gauge_fading: u32,
    gauge_snap: bool,
    gauge_estimate: bool,
}

fn stored(a: &Arrangement) -> Stored {
    let entry = (a.extension_settings.get(GAUGE))
        .cloned()
        .unwrap_or_default();
    let get = |key: &str| entry.get(key).cloned();
    Stored {
        gauge_sizes: get("sizes").map_or_else(Vec::new, |sizes| {
            ifpdf_view_gauge::read_kept(sizes).expect("the kept sizes")
        }),
        gauge_color: get("color").map_or(COLOR_DEFAULT.name(), |color| {
            MarkColor::or(color.as_str().expect("a color"), COLOR_DEFAULT).name()
        }),
        gauge_fading: get("fading").map_or(ifpdf_view_gauge::FADING_DEFAULT, |fading| {
            u32::try_from(fading.as_u64().expect("a percent")).expect("a percent")
        }),
        gauge_snap: get("snap").is_none_or(|on| on.as_bool().expect("a switch")),
        gauge_estimate: get("estimate").is_some_and(|on| on.as_bool().expect("a switch")),
    }
}

/// The application's gauge settings, as the session's own methods read them before the move.
trait GaugeSettings {
    fn gauge_sizes(&self) -> Vec<KeptSize>;
    fn gauge_color(&self) -> MarkColor;
    fn gauge_fading(&self) -> u32;
    fn gauge_snap(&self) -> bool;
    fn gauge_estimate(&self) -> bool;
}

impl GaugeSettings for Session {
    fn gauge_sizes(&self) -> Vec<KeptSize> {
        stored(self.start_arrangement()).gauge_sizes
    }
    fn gauge_color(&self) -> MarkColor {
        MarkColor::or(&stored(self.start_arrangement()).gauge_color, COLOR_DEFAULT)
    }
    fn gauge_fading(&self) -> u32 {
        stored(self.start_arrangement()).gauge_fading
    }
    fn gauge_snap(&self) -> bool {
        stored(self.start_arrangement()).gauge_snap
    }
    fn gauge_estimate(&self) -> bool {
        stored(self.start_arrangement()).gauge_estimate
    }
}

fn kept(session: &Session, window: WindowId) -> Vec<(String, String, bool)> {
    let list = &stored(session.arrangement(window).expect("a frame")).gauge_sizes;
    let of = |one: &KeptSize| (one.name.clone(), format!("{:.4}", one.mm), one.upright);
    list.iter().map(of).collect()
}

/// Whether the bar's Save, its star, can be pressed; `None` where it does not stand.
fn keep_button(bench: &Bench) -> Option<bool> {
    fn find(content: &Content) -> Option<bool> {
        match content {
            Content::Press { run, enabled, .. } => (run.id == "gauge.keep").then_some(*enabled),
            Content::Line(first, second) => find(first).or_else(|| find(second)),
            Content::List(items) => items.iter().find_map(find),
            Content::Bar { needed, under, .. } => needed.iter().chain(under).find_map(find),
            _ => None,
        }
    }
    let cx = ToolView::new(&bench.session, bench.window);
    find(&gauge_tool(bench).options(&cx)?)
}

/// the commands, the list and its store.
#[test]
fn the_gauge_commands() {
    let stub = Stub::inks();
    let folder = Folder::new("gauge-commands");
    let mut bench = open_bench(&stub, &folder);
    let second = bench.session.open_window();

    // The readings: the distance of the lines, whichever is the upper; ± the sum of the two.
    let mut near = set(500.0, 504.0);
    near["from_near"] = json!(0.1);
    near["to_near"] = json!(0.3);
    let out = bench.try_run("gauge.set", near).expect("gauge.set");
    assert!((out["size"].as_f64().unwrap() - 4.0).abs() < 1e-9, "{out}");
    assert!((out["near"].as_f64().unwrap() - 0.4).abs() < 1e-9, "{out}");
    assert_eq!(out["upright"], json!(false));
    let mut upright = set(500.0, 504.0);
    upright["upright"] = json!(true);
    let out = bench.try_run("gauge.set", upright).expect("gauge.set");
    assert!((out["size"].as_f64().unwrap() - 200.0).abs() < 1e-9);

    // Refused, nothing changed.
    let before = (gauge(&bench), bench.session.start_arrangement().clone());
    for (id, settings, code) in [
        ("gauge.set", set(500.0, 900.0), "gauge.outside"),
        (
            "gauge.name",
            json!({ "place": 1, "name": "a" }),
            "command.settings",
        ),
        ("gauge.drop", json!({ "place": 0 }), "command.settings"),
        ("gauge.show", json!({ "size": -1 }), "command.settings"),
        ("gauge.show", json!({ "size": 0.005 }), "command.settings"),
        (
            "gauge.show",
            json!({ "upright": true, "size": 20_000 }),
            "command.settings",
        ),
        ("gauge.keep", json!({ "size": 20_000 }), "command.settings"),
        ("gauge.keep", json!({ "size": 0 }), "command.settings"),
    ] {
        let refused = bench.try_run(id, settings.clone()).err();
        assert_eq!(refused.map(|e| e.code), Some(code), "{id} {settings}");
    }
    let mut other_page = set(500.0, 504.0);
    other_page["page"] = json!(2);
    let refused = bench.try_run("gauge.set", other_page).err();
    assert_eq!(refused.map(|e| e.code), Some("command.settings"));
    let after = (gauge(&bench), bench.session.start_arrangement().clone());
    assert_eq!(before, after, "nothing changed");

    // The same values keep the band, others clear it, so do a page change and an opening.
    bench.run("gauge.show", json!({ "upright": false, "size": 0 }));
    assert_eq!(gauge(&bench), before.0, "the same values");
    bench.run("gauge.show", json!({ "size": 1.2 }));
    let shown = gauge(&bench);
    assert_eq!((shown.held, shown.size), (None, Some(1.2)));
    assert!(shown.epoch > before.0.epoch);
    for opening in [true, false] {
        bench.run("gauge.set", set(500.0, 504.0));
        let epoch = gauge(&bench).epoch;
        assert!(gauge(&bench).held.is_some());
        if opening {
            bench.open(&folder.file("again.pdf", &inks_pdf()));
            bench.drain(&stub);
        } else {
            bench.run("view.page.go", json!({ "page": 2 }));
        }
        let now = gauge(&bench);
        assert_eq!(now.held, None, "opening {opening}");
        assert!(now.epoch > epoch, "opening {opening}");
        assert_eq!(now.size, Some(1.2), "the size lives with the window");
    }

    bench.run("view.page.go", json!({ "page": 1 }));

    // Keep: the number as shown, in inches; the band is made of it about its middle.
    bench.run("gauge.show", json!({ "size": 0 }));
    bench.run("view.units", json!({ "unit": "in" }));
    let (from, to) = (500.0, 503.47);
    bench.run("gauge.set", set(from, to));
    bench.run("gauge.keep", json!({}));
    let inches = format!("{:.3}", (to - from) / 72.0);
    let mm = inches.parse::<f64>().unwrap() * 25.4;
    assert!((gauge(&bench).size.unwrap() - mm).abs() < 1e-9, "chosen");
    let band = gauge(&bench).held.expect("the band stays");
    let (low, high) = (band.from.at.y, band.to.at.y);
    assert!((high - low - mm * MM).abs() < 1e-6, "{band:?}");
    assert!(
        ((high + low) / 2.0 - (from + to) / 2.0).abs() < 1e-6,
        "{band:?}"
    );
    assert_eq!((band.from.near, band.to.near), (0.0, 0.0));
    let one = (String::new(), format!("{mm:.4}"), false);
    let own = bench.window;
    for window in [own, second] {
        assert_eq!(kept(&bench.session, window), std::slice::from_ref(&one));
    }
    bench.run("gauge.show", json!({ "size": 0 }));
    bench.run(
        "gauge.keep",
        json!({ "size": inches.parse::<f64>().unwrap(), "unit": "in" }),
    );
    assert_eq!(kept(&bench.session, second).len(), 1, "an equal one once");
    assert!(gauge(&bench).size.is_some(), "and chosen");
    bench.run(
        "gauge.keep",
        json!({ "size": 0.35, "upright": true, "name": "Line" }),
    );
    assert_eq!(kept(&bench.session, second).len(), 2);

    // A name, cut, and a removal are seen in the other window; the size stays in effect.
    let long = "é".repeat(50);
    bench.run("gauge.name", json!({ "place": 1, "name": long }));
    assert_eq!(kept(&bench.session, second)[0].0, "é".repeat(40));
    bench.run("gauge.drop", json!({ "place": 2 }));
    assert_eq!(kept(&bench.session, second).len(), 1);
    assert_eq!(
        (gauge(&bench).size, gauge(&bench).angle),
        (Some(0.35), Some(90.0))
    );

    // At most 20, the bar's button gray then; one that is there is still chosen.
    bench.run("gauge.show", json!({ "size": 50 }));
    assert_eq!(keep_button(&bench), Some(true));
    for n in 1..20 {
        bench.run("gauge.keep", json!({ "size": 10 + n }));
    }
    bench.run("gauge.show", json!({ "size": 50 }));
    assert_eq!(keep_button(&bench), Some(false), "a full list");
    let full = kept(&bench.session, own);
    let refused = bench.try_run("gauge.keep", json!({ "size": 50 })).err();
    assert_eq!(refused.map(|e| e.code), Some("command.settings"));
    assert_eq!((kept(&bench.session, own), full.len()), (full, 20));
    bench.run("gauge.keep", json!({ "size": 11 }));
    assert_eq!(gauge(&bench).size, Some(11.0));

    // With no size given, inches shown still: the one in effect exactly, with no band and with one
    // of it; a band of another size as shown.
    let sizes = |bench: &Bench| -> Vec<f64> {
        let list = bench.session.gauge_sizes();
        list.iter().map(|one| one.mm).collect()
    };
    for band in [false, true] {
        while !sizes(&bench).is_empty() {
            bench.run("gauge.drop", json!({ "place": 1 }));
        }
        bench.run("gauge.show", json!({ "size": 1.5, "angle": 0 }));
        if band {
            bench.run("gauge.set", set(500.0, 500.0 + 1.5 * MM));
        }
        bench.run("gauge.keep", json!({}));
        assert_eq!(sizes(&bench), [1.5], "a band {band}");
        assert_eq!(gauge(&bench).size, Some(1.5), "a band {band}");
        assert_eq!(gauge(&bench).held.is_some(), band);
    }
    bench.run("gauge.set", set(from, to));
    bench.run("gauge.keep", json!({}));
    let taken = gauge(&bench).size.expect("the band's");
    assert!((taken - mm).abs() < 1e-9, "as shown: {taken}");
    assert_eq!(sizes(&bench), [1.5, taken]);

    // With no document `gauge.set` and `gauge.clear` change nothing.
    let mut empty = Bench::new(stub, 1);
    (empty.registrar.give_points(&mut empty.session)).expect("the points");
    let out = empty.try_run("gauge.set", set(500.0, 504.0)).expect("Ok");
    assert_eq!(out, json!({}));
    empty.run("gauge.clear", json!({}));
    assert_eq!(gauge(&empty), GaugeState::default());
}

/// the angle in effect in a window turned once and mirrored: `gauge.set` at an
/// angle with `next`; `gauge.show` turns the held band about its middle, size and ± kept, drops it
/// where it is larger at that angle, drops it by `take`; a size kept at an angle, stored and read.
#[test]
fn an_angle_in_effect() {
    let stub = Stub::inks();
    let folder = Folder::new("gauge-angle");
    let mut bench = open_bench(&stub, &folder);
    bench.run("view.turn.clockwise", json!({}));
    bench.run("view.mirror", json!({}));
    let o = bench.view().orientation();
    let refused = |bench: &mut Bench, id: &str, settings: Value| {
        let before = (gauge(bench), bench.session.start_arrangement().clone());
        let code = bench.try_run(id, settings.clone()).err().map(|e| e.code);
        assert_eq!(code, Some("command.settings"), "{id} {settings}");
        let after = (gauge(bench), bench.session.start_arrangement().clone());
        assert_eq!(before, after, "{id} {settings}: nothing changed");
    };
    let mut at = set(500.0, 520.0);
    at["angle"] = json!(24.0);
    at["next"] = json!(true);
    at["from_near"] = json!(0.1);
    at["to_near"] = json!(0.3);
    let out = bench.try_run("gauge.set", at.clone()).expect("gauge.set");
    assert_eq!(
        (&out["angle"], &out["upright"]),
        (&json!(24.0), &json!(false))
    );
    assert_eq!(
        gauge(&bench).angle,
        Some(o.angle_seen(24.0)),
        "the angle as seen"
    );
    for (angle, upright) in [(90.0, true), (89.99, false), (0.0, false)] {
        let mut other = at.clone();
        other["angle"] = json!(angle);
        other["next"] = json!(false);
        let out = bench.try_run("gauge.set", other).expect("gauge.set");
        assert_eq!(out["upright"], json!(upright), "{angle}");
    }
    bench.run("gauge.set", at.clone());
    let mut both = at.clone();
    both["upright"] = json!(true);
    refused(&mut bench, "gauge.set", both);
    for angle in [json!(181.0), json!(-180.5), json!("NaN")] {
        let mut out_of = at.clone();
        out_of["angle"] = angle.clone();
        refused(&mut bench, "gauge.set", out_of);
        refused(&mut bench, "gauge.show", json!({ "angle": angle }));
    }
    assert!(ifpdf_view_gauge::given_angle("gauge.set", None, Some(f64::NAN)).is_err());
    for two in [
        json!({ "upright": true, "angle": 30 }),
        json!({ "angle": 30, "take": true }),
    ] {
        refused(&mut bench, "gauge.show", two);
    }

    // Turned by the field about its middle, its size and ± kept; the same angle again: nothing.
    let device = bench.view().device().unwrap();
    let shown = |band: &Band| {
        let [a, b] =
            [band.from, band.to].map(|line| crate::view::apply(device, [line.at.x, line.at.y]));
        [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
    };
    let band = gauge(&bench).held.expect("held");
    let before = gauged(device, &band);
    bench.run("gauge.show", json!({ "angle": 30 }));
    let state = gauge(&bench);
    let turned = state.held.expect("turned, not dropped");
    let after = gauged(device, &turned);
    assert_eq!(turned.angle, o.angle_on_page(30.0));
    assert!(
        (after.size - before.size).abs() < 1e-9 && after.near == before.near,
        "{after:?}"
    );
    let [m, n] = [shown(&band), shown(&turned)];
    assert!(
        (m[0] - n[0]).abs() < 1e-9 && (m[1] - n[1]).abs() < 1e-9,
        "about its middle"
    );
    bench.run("gauge.show", json!({ "angle": 30 }));
    assert_eq!(gauge(&bench), state, "the same angle again");

    // Larger than the stage at an angle: the band goes, the angle stays.
    let [left, top, right, bottom] = bench.view().stage().unwrap();
    let (w, h) = (right - left, bottom - top);
    let long = if h > w { 0.0 } else { 90.0 };
    let size = (w + h) / 2.0;
    let mut large = json!({ "page": 1, "angle": long });
    let corner = crate::view::invert(device).unwrap();
    let [from, to] = if long == 0.0 {
        [[left + 10.0, top + 1.0], [left + 10.0, top + 1.0 + size]]
    } else {
        [[left + 1.0, top + 10.0], [left + 1.0 + size, top + 10.0]]
    };
    for (key, [x, y]) in [("from", from), ("to", to)] {
        let [x, y] = crate::view::apply(corner, [x, y]);
        large[format!("{key}_x")] = json!(x);
        large[format!("{key}_y")] = json!(y);
    }
    bench.run("gauge.set", large);
    assert!(
        gauge(&bench).held.is_some(),
        "it fits along the longer side"
    );
    let across = o.angle_seen(90.0 - long);
    bench.run("gauge.show", json!({ "angle": across }));
    assert_eq!(
        (gauge(&bench).held, gauge(&bench).angle),
        (None, Some(across))
    );
    bench.run("gauge.set", at.clone());
    let epoch = gauge(&bench).epoch;
    bench.run("gauge.show", json!({ "take": true }));
    let state = gauge(&bench);
    assert_eq!(
        (state.held, state.angle, state.epoch),
        (None, None, epoch + 1),
        "taken"
    );

    // Kept at 24: stored with its angle; at 90 without; read back, a bad angle dropped alone.
    bench.run("gauge.keep", json!({ "size": 1.23, "angle": 24 }));
    bench.run("gauge.keep", json!({ "size": 2.0, "upright": true }));
    let stored: Value = serde_json::from_str(&bench.session.start_arrangement().to_json()).unwrap();
    let sizes = &stored["extension_settings"][GAUGE]["sizes"];
    assert_eq!(
        (&sizes[0]["angle"], &sizes[0]["upright"]),
        (&json!(24.0), &json!(false))
    );
    assert_eq!(
        (sizes[1].get("angle"), &sizes[1]["upright"]),
        (None, &json!(true))
    );
    let mut form = stored.clone();
    form["gauge_sizes"] = json!([
        { "mm": 1.5, "upright": true },
        { "mm": 1.5, "angle": 400 },
        { "mm": 2.5, "angle": 90 },
        { "mm": 3.5, "angle": 156 },
    ]);
    let read = Arrangement::from_json(&form.to_string())
        .expect("read")
        .gauge_sizes;
    let read: Vec<(f64, bool, Option<f64>)> = read
        .iter()
        .map(|one| (one.mm, one.upright, one.angle))
        .collect();
    assert_eq!(
        read,
        [
            (1.5, true, None),
            (2.5, true, None),
            (3.5, false, Some(156.0))
        ]
    );
    let at_24 = Text::Message {
        key: TextKey::message("gauge-at-mm"),
        args: vec![("d", "1.23".to_string()), ("a", "24.00".to_string())],
    };
    bench.run("gauge.show", json!({ "size": 1.23, "angle": 24 }));
    let seen = Seen::of(&bench);
    assert_eq!(
        seen.chosen(),
        std::slice::from_ref(&at_24),
        "the list's row"
    );
    // The same size at 0 in effect: the row still, no Keep.
    bench.run("gauge.show", json!({ "angle": 0 }));
    let seen = Seen::of(&bench);
    assert_eq!((seen.chosen(), seen.keep), (vec![at_24], None));
}


#[test]
fn a_bad_size_is_dropped_alone() {
    let mut form: Value = serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
    form["side_width"] = json!(333.0);
    form["gauge_sizes"] = json!([
        { "name": "nought", "mm": 0, "upright": false },
        { "name": "huge", "mm": 1e9, "upright": false },
        { "name": "word", "mm": "one", "upright": false },
        7,
        { "name": "good", "mm": 1.5, "upright": true },
    ]);
    let good = KeptSize {
        name: "good".to_string(),
        mm: 1.5,
        upright: true,
        angle: None,
        note: String::new(),
    };
    let read = Arrangement::from_json(&form.to_string()).expect("the form is read");
    assert_eq!(
        (read.layout.side_width, read.gauge_sizes),
        (333.0, vec![good])
    );
    form["gauge_sizes"] = json!("none");
    let read = Arrangement::from_json(&form.to_string()).expect("the form is read");
    assert_eq!((read.layout.side_width, read.gauge_sizes), (333.0, vec![]));
}

/// The tool in a window, its pointer told to the session as the shell tells it.
struct Hand {
    bench: Bench,
    stub: Arc<Stub>,
    folder: Folder,
    tool: Box<dyn Tool>,
}

const PRIMARY: Option<Button> = Some(Button::Primary);
const RIGHT: Option<Button> = Some(Button::Secondary);

impl Hand {
    fn new(name: &str) -> Hand {
        let stub = Stub::inks();
        let folder = Folder::new(name);
        let mut bench = open_bench(&stub, &folder);
        bench.run("tool.pick", json!({ "id": GAUGE }));
        bench.drain(&stub);
        let tool = gauge_tool(&bench);
        Hand {
            bench,
            stub,
            folder,
            tool,
        }
    }

    /// The same beside the giver of made-up sizes, and what that is told.
    fn given(name: &str) -> (Hand, Told) {
        let mut hand = Hand::new(name);
        let told = Told::default();
        let bench = &mut hand.bench;
        (bench.registrar.guest_module(Arc::new(giver(&told)))).unwrap();
        bench.registrar.give_points(&mut bench.session).unwrap();
        hand.tool = gauge_tool(&hand.bench);
        (hand, told)
    }

    /// The place on the surface of a shown point.
    fn place(&self, x: f64, y: f64) -> [f64; 2] {
        self.bench.view().area_point([x, y]).unwrap()
    }

    /// The tool over `edges_pdf()` drawn by the engine at 300 ppi, the display scale `scale`, its
    /// geometry read.
    fn engine(name: &str, scale: f64) -> Hand {
        let mut hand = Hand::engine_on(name, scale, ("edges.pdf", &edges_pdf()));
        hand.bench.run("tool.pick", json!({ "id": GAUGE }));
        hand.bench.drain(&hand.stub);
        hand
    }

    /// The file `name` of `bytes` drawn by the engine at 300 ppi, the display scale `scale`, the
    /// Hand in hand.
    fn engine_on(folder: &str, scale: f64, (name, bytes): (&str, &[u8])) -> Hand {
        let stub = Stub::inks();
        let folder = Folder::new(folder);
        let mut bench = Bench::new(Arc::new(EngineRender), 2);
        bench.session.set_area(bench.window, 900.0, 900.0, scale);
        bench.open(&folder.file(name, bytes));
        bench.drain(&stub);
        (bench.registrar.give_points(&mut bench.session)).expect("the points");
        bench.run("view.zoom.set", json!({ "scale": 300.0 / 72.0 / scale }));
        bench.drain(&stub);
        assert_eq!(bench.view().ppi(), 300);
        let tool = gauge_tool(&bench);
        Hand {
            bench,
            stub,
            folder,
            tool,
        }
    }

    /// An event as the shell hands it on. A move asks for no plates, starts no job and changes
    /// nothing of the bar.
    fn send(
        &mut self,
        kind: PointerKind,
        button: Option<Button>,
        at: [f64; 2],
        shift: bool,
    ) -> Reply {
        let mods = Mods {
            shift,
            ..Mods::default()
        };
        self.send_mods(kind, button, at, mods)
    }

    /// [`Hand::send`] with `mods`.
    fn send_mods(
        &mut self,
        kind: PointerKind,
        button: Option<Button>,
        at: [f64; 2],
        mods: Mods,
    ) -> Reply {
        let window = self.bench.window;
        let bench = &mut self.bench;
        let leave = kind == PointerKind::Leave;
        let e = PointerEvent {
            kind,
            button,
            mods,
            surface: SurfacePoint { x: at[0], y: at[1] },
            page: bench.view().user_point(at).filter(|_| !leave),
        };
        let bar = |bench: &Bench, tool: &dyn Tool| {
            (
                tool.options(&ToolView::new(&bench.session, window)),
                bench.view().composite_generation,
            )
        };
        let before = (bar(bench, self.tool.as_ref()), self.stub.calls());
        bench.session.pointer(window, &e);
        let reply = (self.tool).pointer(&mut ToolContext::new(&bench.session, window), &e);
        if kind == PointerKind::Move {
            bench.session.poll(&bench.jobs);
            assert!(!bench.session.busy(), "a move starts no job");
            assert_eq!(
                before,
                (bar(bench, self.tool.as_ref()), self.stub.calls()),
                "a move"
            );
        }
        reply
    }

    fn moved(&mut self, at: [f64; 2]) {
        self.send(PointerKind::Move, None, at, false);
    }

    /// An arrow's step at the pointer `at`, handed on as the shell does: where the
    /// pointer is after it, and the tool's reply.
    fn nudge(&mut self, at: [f64; 2], [dx, dy]: [f64; 2]) -> ([f64; 2], Reply) {
        let window = self.bench.window;
        let kind = PointerKind::Nudge {
            dx,
            dy,
            takes: true,
        };
        let mut e = PointerEvent {
            kind,
            button: None,
            mods: Mods::default(),
            surface: SurfacePoint { x: at[0], y: at[1] },
            page: self.bench.view().user_point(at),
        };
        let reply = (self.tool).pointer(&mut ToolContext::new(&self.bench.session, window), &e);
        let Reply::Nudged { at: to, run } = &reply else {
            let to = [at[0] + dx, at[1] + dy];
            self.moved(to);
            return (to, reply);
        };
        let to = *to;
        e.kind = PointerKind::Move;
        e.surface = SurfacePoint { x: to[0], y: to[1] };
        e.page = self.bench.view().user_point(to);
        self.bench.session.pointer(window, &e);
        if let Some(run) = run {
            self.bench.run(&run.id, run.settings.clone());
        }
        (to, reply)
    }

    /// A press and a release, the pointer moved between them; what a reply runs is run.
    fn drag(&mut self, button: Option<Button>, from: [f64; 2], to: [f64; 2], shift: bool) -> Reply {
        assert_eq!(
            self.send(PointerKind::Down, button, from, shift),
            Reply::Handled
        );
        if from != to {
            self.send(PointerKind::Move, None, to, shift);
        }
        let reply = self.send(PointerKind::Up, button, to, shift);
        if let Reply::Run(run) = &reply {
            self.bench.run(&run.id, run.settings.clone());
        }
        reply
    }

    fn click(&mut self, at: [f64; 2]) -> Reply {
        self.drag(PRIMARY, at, at, false)
    }

    fn run(&mut self, id: &str, settings: Value) {
        self.bench.run(id, settings);
        self.bench.drain(&self.stub);
    }

    fn held(&self) -> Band {
        gauge(&self.bench).held.expect("a held band")
    }

    /// The held band's size and its ±, shown points.
    fn size(&self) -> [f64; 2] {
        let it = gauged(STUB_BOXES.device, &self.held());
        [it.size, it.near]
    }

    /// The shown places of the held band's two lines, down the page or across it.
    fn lines(&self) -> [f64; 2] {
        let band = self.held();
        [band.from, band.to].map(|line| {
            let [x, y] = self.bench.view().shown_point(line.at.x, line.at.y).unwrap();
            if band.angle == 90.0 { x } else { y }
        })
    }

    fn marks(&self) -> Vec<Mark> {
        let mut out = Overlay::default();
        let cx = ToolView::new(&self.bench.session, self.bench.window);
        self.tool.overlay(&cx, &mut out);
        out.marks
    }

    /// The band drawn: the surface places of its lines and whether they are upright there; its
    /// label's anchor.
    #[allow(clippy::type_complexity)]
    fn drawn(&self) -> Option<(Vec<f64>, bool, Option<[f64; 2]>)> {
        let marks = self.marks();
        let view = self.bench.view();
        let label = marks.iter().find_map(|mark| match &mark.shape {
            Shape::Label { at, .. } if mark.space == Space::Surface => Some(*at),
            _ => None,
        });
        marks.iter().find_map(|mark| {
            let Shape::Band {
                from, to, angle, ..
            } = &mark.shape
            else {
                return None;
            };
            let upright = *angle == 90.0;
            let place = |[x, y]: [f64; 2]| {
                let at = view.area_point(view.shown_point(x, y).unwrap()).unwrap();
                at[usize::from(!upright)]
            };
            let lines = std::iter::once(*from).chain(*to).map(place);
            Some((lines.collect(), upright, label))
        })
    }

    fn shape(&self) -> PointerShape {
        let cx = ToolView::new(&self.bench.session, self.bench.window);
        self.tool.shape(&cx)
    }

    fn escape(&mut self) -> Reply {
        let e = KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
            text: String::new(),
        };
        let cx = &mut ToolContext::new(&self.bench.session, self.bench.window);
        self.tool.key(cx, &e)
    }

    /// Half a pixel of the picture, the ± of a line put now.
    fn half(&self) -> f64 {
        36.0 / f64::from(self.bench.view().ppi())
    }
}

#[track_caller]
fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} against {b}");
}


#[test]
fn a_free_band() {
    let mut hand = Hand::new("gauge-free");
    // Nothing put: one line under the pointer, at the page's edge when the pointer is past it, and
    // none once the pointer has left the document.
    let p = hand.place(100.0, 300.0);
    hand.moved(p);
    let (lines, upright, label) = hand.drawn().expect("a line");
    close(lines[0], p[1]);
    assert_eq!((lines.len(), upright, label), (1, false, None));
    hand.moved([p[0], -40.0]);
    close(hand.drawn().unwrap().0[0], hand.place(0.0, 0.0)[1]);
    hand.send(PointerKind::Leave, None, p, false);
    assert!(hand.drawn().is_none(), "the pointer off the document");

    // A drag, its width of no account.
    let q = hand.place(250.0, 340.0);
    hand.drag(PRIMARY, p, q, false);
    let [size, near] = hand.size();
    close(size, 40.0);
    close(near, 2.0 * hand.half());
    // Drawn in the color and with the fading chosen.
    hand.run("gauge.color", json!({ "color": "red" }));
    hand.run("gauge.fading", json!({ "percent": 30 }));
    let look = hand.marks().into_iter().find_map(|mark| match mark.shape {
        Shape::Band { fading, .. } => Some((mark.style, fading)),
        _ => None,
    });
    assert_eq!(look, Some((Style::Color(MarkColor::READY[0].rgb()), 30)));

    // Two clicks, the wheel zooming between them: the band follows the resting pointer at once,
    // and each line has the ± of the zoom it was put at. Two on one place are no band.
    let (first, far) = (hand.half(), hand.held());
    let (a, b) = (hand.place(100.0, 500.0), hand.place(100.0, 520.0));
    assert_eq!(hand.click(a), Reply::Handled);
    assert_eq!(
        hand.click([a[0] + 50.0, a[1] + 2.0]),
        Reply::Handled,
        "a double click"
    );
    assert_eq!(hand.held(), far, "no command yet");
    hand.moved(b);
    assert_eq!(
        hand.drawn().unwrap().0.len(),
        2,
        "the second line still follows"
    );
    hand.run("view.zoom.in", json!({}));
    hand.run("view.zoom.in", json!({}));
    let (lines, _, _) = hand.drawn().unwrap();
    close(lines[1], b[1]);
    close(lines[0], hand.place(0.0, 500.0)[1]);
    let b = hand.place(100.0, 520.0);
    hand.click(b);
    let [size, near] = hand.size();
    close(size, 20.0);
    close(near, first + hand.half());
    assert!(hand.half() < first, "the zoom made a pixel smaller");

    // Its parts: each line, the middle; the whole keeps its ± at another zoom, by the point it was
    // taken at, a line dragged by itself takes the new one.
    let before = hand.size();
    hand.run("view.zoom.in", json!({}));
    let [from, to] = hand.lines();
    let taken = hand.place(100.0, from + 0.6 * (to - from));
    let by = 12.0 * hand.bench.view().scale();
    hand.moved(taken);
    assert_eq!(hand.shape(), PointerShape::Move);
    hand.drag(PRIMARY, taken, [taken[0] + 30.0, taken[1] + by], false);
    let now = hand.lines();
    close(now[0], from + 12.0);
    close(now[1], to + 12.0);
    let after = hand.size();
    close(after[0], before[0]);
    close(after[1], before[1]);
    // A click on it changes nothing.
    let there = hand.held();
    assert_eq!(hand.click([taken[0], taken[1] + by + 1.0]), Reply::Handled);
    assert_eq!(hand.held(), there);
    // The second line, past the first one.
    let [from, to] = now;
    let line = hand.place(100.0, to);
    hand.moved([line[0], line[1] + 4.0]);
    assert_eq!(hand.shape(), PointerShape::EdgeLevel);
    let target = hand.place(100.0, from - 5.0);
    hand.drag(PRIMARY, line, target, false);
    let now = hand.lines();
    close(now[0], from);
    close(now[1], from - 5.0);
    let [size, near] = hand.size();
    close(size, 5.0);
    close(near, first + hand.half());

    // A band 4 pixels thick: its middle half takes the whole, a pixel further out a line.
    let thick = 4.0 / hand.bench.view().scale();
    hand.bench.run("gauge.set", set(300.0, 300.0 + thick));
    for (off, whole) in [
        (1.2, true),
        (2.0, true),
        (2.8, true),
        (0.5, false),
        (3.5, false),
        (-5.0, false),
        (9.0, false),
    ] {
        hand.bench.run("gauge.set", set(300.0, 300.0 + thick));
        // The band's upper line on the surface is the higher in the user space.
        let upper = hand.place(100.0, 842.0 - 300.0 - thick);
        let at = [upper[0], upper[1] + off];
        hand.drag(PRIMARY, at, [at[0], at[1] - 40.0], false);
        let same = (hand.size()[0] - thick).abs() < 1e-6;
        assert_eq!(same, whole, "{off} pixels under the upper line");
    }

    // 200 moves with a line in the hand.
    let [from, _] = hand.lines();
    let line = hand.place(100.0, from);
    hand.send(PointerKind::Down, PRIMARY, line, false);
    for step in 0..200 {
        let y = 100.0 + f64::from(step) * 2.0;
        hand.moved([line[0], y]);
        let (lines, ..) = hand.drawn().unwrap();
        assert!(
            lines.iter().any(|line| (line - y).abs() < 1e-6),
            "{lines:?}, {y}"
        );
    }
    // Left with a button down: it ends, with no command.
    let before = hand.held();
    assert_eq!(
        hand.send(PointerKind::Leave, None, line, false),
        Reply::Handled
    );
    assert_eq!(
        (
            hand.held(),
            hand.tool
                .options(&ToolView::new(&hand.bench.session, hand.bench.window))
                .is_some()
        ),
        (before, true)
    );
    let up = hand.send(PointerKind::Up, PRIMARY, line, false);
    assert_eq!(up, Reply::Ignored);

    // The place of the label scrolled away, its line in sight: the anchor is in the view.
    hand.run("view.zoom.set", json!({ "scale": 4.0 }));
    hand.bench
        .run("gauge.set", set(842.0 - 400.0, 842.0 - 420.0));
    for x in [20.0, 560.0] {
        let here = hand.place(x, 410.0);
        hand.bench
            .session
            .pan(hand.bench.window, 400.0 - here[0], 300.0 - here[1]);
        let (lines, _, label) = hand.drawn().unwrap();
        let [across, down] = label.expect("a label");
        assert!((0.0..800.0).contains(&across), "{across}");
        close(down, lines[1]);
    }
}



#[test]
fn a_set_size() {
    let mut hand = Hand::new("gauge-set");
    // The label's last line, the type size, is asked for.
    hand.run("gauge.estimate", json!({ "on": true }));
    hand.run("gauge.show", json!({ "size": 30.0, "unit": "pt" }));
    let scale = hand.bench.view().scale();
    let p = hand.place(200.0, 300.0);
    hand.moved(p);
    let (lines, ..) = hand.drawn().unwrap();
    close((lines[0] + lines[1]) / 2.0, p[1]);
    close((lines[0] - lines[1]).abs(), 30.0 * scale);
    hand.click(p);
    assert_eq!(
        hand.size(),
        [hand.size()[0], 0.0],
        "no ± of a size given by number"
    );
    close(hand.size()[0], 30.0);
    let [from, to] = hand.lines();
    close((from + to) / 2.0, 300.0);
    // Put, it stands while the pointer goes on; a click elsewhere brings it there.
    let q = hand.place(200.0, 600.0);
    hand.moved(q);
    let lines = hand.drawn().unwrap().0;
    close((lines[0] + lines[1]) / 2.0, p[1]);
    hand.click(q);
    let [from, to] = hand.lines();
    close((from + to) / 2.0, 600.0);
    // Near the edge and past it: whole on the page.
    let edge = hand.place(200.0, 840.0);
    hand.click(edge);
    let [from, to] = hand.lines();
    close(from.max(to), 842.0);
    close((from - to).abs(), 30.0);
    // Taken by a line it is moved whole.
    //
    let line = hand.place(200.0, from.min(to));
    hand.drag(PRIMARY, line, [line[0], line[1] - 150.0], false);
    close(hand.size()[0], 30.0);
    close(hand.lines()[0].max(hand.lines()[1]), 842.0 - 150.0 / scale);

    // Shift at the put turns this one; the next is level again. The pointer shows it before.
    hand.send(PointerKind::Move, None, p, true);
    hand.drag(PRIMARY, p, p, true);
    assert!((hand.held().angle == 90.0));
    // Kept by the bar's button, which sends the switch's direction, it stays about its middle.
    let keep = json!({ "upright": false, "name": "Cap" });
    hand.bench.run("gauge.keep", keep);
    assert!(
        (hand.held().angle == 90.0),
        "the band keeps its own direction"
    );
    let [from, to] = hand.lines();
    close((from + to) / 2.0, 200.0);
    hand.bench.run("gauge.clear", json!({}));
    hand.send(PointerKind::Move, None, p, true);
    assert!(hand.drawn().unwrap().1, "Shift is seen before the press");
    hand.moved(p);
    assert!(!hand.drawn().unwrap().1);
    hand.click(p);
    assert!(!(hand.held().angle == 90.0), "for one time");
    let lines = hand.marks().into_iter().find_map(|mark| match mark.shape {
        Shape::Label { lines, .. } => Some(lines),
        _ => None,
    });
    let name = Text::Plain("Cap".to_string());
    // Then the type size it stands for: 30 pt / 0.716 and / 0.519.
    let typed = Text::Message {
        key: TextKey::message("gauge-type-both"),
        args: vec![("c", "41.9".to_string()), ("x", "57.8".to_string())],
    };
    assert_eq!(
        lines.expect("a label")[1..],
        [name, typed],
        "the name it was given"
    );

    // Larger than the page that way: not shown and not put.
    hand.run("gauge.show", json!({ "size": 843.0, "unit": "pt" }));
    hand.moved(p);
    assert!(hand.drawn().is_none());
    assert_eq!(hand.click(p), Reply::Handled);
    assert_eq!(gauge(&hand.bench).held, None);

    // Free, Shift at the first press counts for the whole band, and for it alone.
    hand.run("gauge.show", json!({ "size": 0 }));
    let (a, b) = (hand.place(100.0, 300.0), hand.place(140.0, 380.0));
    hand.drag(PRIMARY, a, a, true);
    hand.click(b);
    assert!((hand.held().angle == 90.0));
    close(hand.size()[0], 40.0);
    hand.drag(
        PRIMARY,
        hand.place(300.0, 300.0),
        hand.place(340.0, 380.0),
        false,
    );
    assert!(!(hand.held().angle == 90.0), "the next one is level");
    close(hand.size()[0], 80.0);
}

/// the right button's four cases, Escape's order, an epoch raised between two clicks, the
/// pointer off the document with the first line put, and another tool picked then.
#[test]
fn a_band_in_progress_ends() {
    let mut hand = Hand::new("gauge-ends");
    let (a, b) = (hand.place(100.0, 300.0), hand.place(100.0, 380.0));
    // Nothing in progress, nothing held: the right button and Escape are not the tool's.
    assert_eq!(
        hand.send(PointerKind::Down, RIGHT, a, false),
        Reply::Ignored
    );
    assert_eq!(hand.escape(), Reply::Ignored);
    assert_eq!(
        hand.send(PointerKind::Down, PRIMARY, [2.0, 2.0], false),
        Reply::Ignored,
        "off the page"
    );

    // On the first line of a band in progress the right button moves that line.
    hand.click(a);
    let moved = hand.place(100.0, 330.0);
    assert_eq!(hand.drag(RIGHT, a, moved, false), Reply::Handled);
    hand.click(b);
    close(hand.size()[0], 50.0);
    // On a held line and in the held band it takes them as the primary one.
    hand.drag(RIGHT, b, hand.place(100.0, 400.0), false);
    close(hand.size()[0], 70.0);
    hand.drag(
        RIGHT,
        hand.place(100.0, 360.0),
        hand.place(100.0, 260.0),
        false,
    );
    close(hand.lines()[0], 230.0);
    close(hand.size()[0], 70.0);
    let held = hand.held();

    // Elsewhere it ends what is in progress, as Escape does; the held band is drawn again.
    let far = hand.place(100.0, 600.0);
    for by_key in [false, true] {
        hand.click(far);
        hand.moved(b);
        assert_eq!(
            hand.drawn().unwrap().0[0],
            far[1],
            "the held band is hidden"
        );
        let reply = if by_key {
            hand.escape()
        } else {
            hand.send(PointerKind::Down, RIGHT, b, false)
        };
        assert_eq!(reply, Reply::Handled);
        close(hand.drawn().unwrap().0[0], hand.place(0.0, 230.0)[1]);
        assert_eq!(hand.held(), held);
    }

    // The pointer off the document with the first line put: that line alone, and under another tool
    // too, where nothing held is drawn.
    hand.click(far);
    hand.moved(b);
    hand.send(PointerKind::Leave, None, b, false);
    let (lines, ..) = hand.drawn().unwrap();
    assert_eq!((lines.len(), lines[0]), (1, far[1]));
    hand.moved(b);
    assert_eq!(hand.drawn().unwrap().0.len(), 2, "it goes on");
    hand.bench.run("tool.pick", json!({ "id": "view.hand" }));
    assert_eq!(hand.drawn().unwrap().0.len(), 1, "set aside");
    assert_eq!(hand.escape(), Reply::Handled);
    assert!(hand.drawn().is_none(), "the held band under another tool");
    hand.bench.run("tool.pick", json!({ "id": GAUGE }));

    // Escape with nothing in progress clears the held band.
    let Reply::Run(clear) = hand.escape() else {
        panic!("a command")
    };
    assert_eq!(clear.id, "gauge.clear");

    // An opening, a page change or another size between two clicks ends the first.
    for between in 0..3 {
        let a = hand.place(100.0, 300.0);
        hand.click(a);
        match between {
            0 => {
                let again = hand.folder.file("between.pdf", &inks_pdf());
                hand.bench.open(&again);
                hand.bench.drain(&hand.stub);
            }
            1 => {
                hand.run("view.page.go", json!({ "page": 2 }));
                hand.run("view.page.go", json!({ "page": 1 }));
            }
            _ => hand.run("gauge.show", json!({ "upright": true })),
        }
        let b = hand.place(100.0, 380.0);
        hand.moved(b);
        assert_eq!(
            hand.drawn().unwrap().0.len(),
            1,
            "{between}: a new first line"
        );
        assert_eq!(hand.click(b), Reply::Handled, "{between}: a first click");
        hand.escape();
    }
}

/// the line the tool says is the line it puts, to the last digit, with the same keys
/// at the same place, its point at the pointer's place along it.
#[test]
fn the_aim_is_what_the_gauge_puts() {
    let mut h = Hand::new("161-t-a1-gauge");
    let aim = |h: &Hand| match h.tool.aim(&ToolView::new(&h.bench.session, h.bench.window)) {
        Aim::At {
            point,
            line: Some(angle),
        } => (point, angle == 90.0),
        other => panic!("{other:?}"),
    };
    // The lines drawn now, points of the page.
    let drawn = |h: &Hand| {
        let marks = h.marks();
        let band = marks.iter().find_map(|mark| match mark.shape {
            Shape::Band { from, to, .. } => Some((from, to)),
            _ => None,
        });
        band.expect("a band")
    };
    let (a, b) = (h.place(150.3, 200.7), h.place(310.9, 290.1));

    // Free: the first line and the second, upright.
    h.send(PointerKind::Move, None, a, true);
    let (first, upright) = aim(&h);
    assert!(upright, "Shift turns it");
    h.drag(PRIMARY, a, a, true);
    h.moved(b);
    let (second, upright) = aim(&h);
    assert!(upright);
    h.click(b);
    assert_eq!(
        [h.held().from.at, h.held().to.at].map(view_point),
        [first, second]
    );

    // A line that stands, taken 3 px off it: the press puts it at the pointer.
    let beside = [b[0] + 3.0, b[1]];
    h.moved(beside);
    let (line, _) = aim(&h);
    assert_ne!(line.x, h.held().to.at.x);
    h.send(PointerKind::Down, PRIMARY, beside, false);
    assert_eq!(drawn(&h).1.map(|to| to[0]), Some(line.x));
    h.send(PointerKind::Up, PRIMARY, beside, false);
    assert_eq!(view_point(h.held().to.at), second, "a click puts it back");

    // The band whole, taken nearer to its first line.
    let inside = [a[0] + (b[0] - a[0]) * 0.4, b[1]];
    let there = [inside[0] + 17.0, inside[1] + 9.0];
    h.send(PointerKind::Down, PRIMARY, inside, false);
    h.moved(there);
    let (carried, _) = aim(&h);
    if let Reply::Run(run) = h.send(PointerKind::Up, PRIMARY, there, false) {
        h.run(&run.id, run.settings);
    }
    assert_eq!(carried.x, drawn(&h).0[0]);

    // A set size hangs on the pointer by its middle: its second line, where the label stands.
    h.run("gauge.clear", json!({}));
    h.run("gauge.show", json!({ "size": 20.0 }));
    h.moved(a);
    let (hanging, upright) = aim(&h);
    let at = h.bench.view().user_point(a).unwrap();
    assert!(!upright);
    assert_eq!(hanging.x, at.x, "at the pointer along the line");
    h.click(a);
    assert_eq!(hanging.y, h.held().to.at.y);

    // a band at 24 as seen in a view turned once: the aim's line is the
    // angle as seen, its point on the line nearer to the pointer.
    h.run("gauge.clear", json!({}));
    h.run("gauge.show", json!({ "size": 0.0 }));
    h.run("view.turn.clockwise", json!({}));
    h.run("gauge.show", json!({ "angle": 24.0 }));
    let line = |h: &Hand| match h.tool.aim(&ToolView::new(&h.bench.session, h.bench.window)) {
        Aim::At { point, line } => (point, line),
        other => panic!("{other:?}"),
    };
    let (c, d) = (h.place(300.0, 400.0), h.place(330.0, 400.0));
    h.moved(c);
    assert_eq!(line(&h).1, Some(24.0));
    h.click(c);
    assert!(matches!(h.click(d), Reply::Run(_)));
    assert_eq!(
        h.held().angle,
        h.bench.view().orientation().angle_on_page(24.0)
    );
    let inside = [(c[0] + d[0]) / 2.0 + 0.4, (c[1] + d[1]) / 2.0 + 0.3];
    h.moved(inside);
    let (point, angle) = line(&h);
    assert_eq!(angle, Some(24.0));
    let view = h.bench.view();
    let at = view
        .area_point(view.shown_point(point.x, point.y).unwrap())
        .unwrap();
    let (sin, cos) = 24.0_f64.to_radians().sin_cos();
    let across = |p: [f64; 2]| p[0] * sin + p[1] * cos;
    let off = [c, d].map(|line| (across(at) - across(line)).abs());
    assert!(off[0].min(off[1]) < 1e-9, "{off:?}");
    h.run("view.turn.counterclockwise", json!({}));
    h.run("gauge.clear", json!({}));
    h.run("gauge.show", json!({ "angle": 0.0 }));
    h.run("gauge.show", json!({ "size": 20.0 }));

    // `/Rotate` 90 and the view mirrored: the line is upright as seen, level in the page's own axes.
    let window = h.bench.window;
    h.run("gauge.clear", json!({}));
    h.run("view.mirror", json!({}));
    h.bench.session.with_view(window, |view| {
        view.size = Some([842.0, 595.0]);
        view.boxes = Some(Ok(ifpdf_view_drawing::PageBoxes {
            device: [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
            ..STUB_BOXES
        }));
    });
    let place = h.bench.view().area_point([400.3, 200.7]).unwrap();
    let mut last = None;
    for kind in [PointerKind::Move, PointerKind::Down, PointerKind::Up] {
        let e = PointerEvent {
            kind,
            button: PRIMARY.filter(|_| kind != PointerKind::Move),
            mods: Mods {
                shift: true,
                ..Mods::default()
            },
            surface: SurfacePoint {
                x: place[0],
                y: place[1],
            },
            page: h.bench.view().user_point(place),
        };
        h.bench.session.pointer(window, &e);
        if kind == PointerKind::Move {
            last = Some(aim(&h));
        }
        let cx = &mut ToolContext::new(&h.bench.session, window);
        if let Reply::Run(run) = h.tool.pointer(cx, &e) {
            let put = |axis: &str| run.settings[axis].as_f64().unwrap();
            let (point, upright) = last.expect("an aim");
            assert!(upright);
            assert_eq!(point.y, put("to_y"), "its place, the page's own y");
            let under = e.page.unwrap();
            assert_eq!(point.x, under.x, "along it");
            return;
        }
    }
    panic!("nothing was put");
}

/// The handle's middle drawn, on the surface.
fn ring_of(hand: &Hand) -> Option<[f64; 2]> {
    hand.marks().into_iter().find_map(|mark| match mark.shape {
        Shape::Ring { at } => Some(at),
        _ => None,
    })
}

/// The angle as seen of the band or the line drawn, and whether it is a band.
fn drawn_angle(hand: &Hand) -> Option<(f64, bool)> {
    hand.marks().into_iter().find_map(|mark| match mark.shape {
        Shape::Band { angle, to, .. } => Some((angle, to.is_some())),
        _ => None,
    })
}

/// A surface point turned about `middle` by `degrees` counterclockwise as seen (y down).
fn about(at: [f64; 2], middle: [f64; 2], degrees: f64) -> [f64; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let [x, y] = [at[0] - middle[0], at[1] - middle[1]];
    [middle[0] + x * cos + y * sin, middle[1] - x * sin + y * cos]
}

/// the handle turns a held band about its middle; from the artwork the
/// clicks give the angle.
#[test]
fn a_band_turned() {
    let mut hand = Hand::new("gauge-turned");
    let seen = |hand: &Hand| {
        let view = hand.bench.view();
        view.orientation().angle_seen(hand.held().angle)
    };
    let ran = |hand: &mut Hand, reply: Reply| {
        let Reply::Run(run) = reply else {
            panic!("no command: {reply:?}");
        };
        assert_eq!(
            run.settings["next"],
            json!(true),
            "its angle comes into effect"
        );
        hand.run(&run.id, run.settings);
    };

    // Typed: two clicks put the lines at the angle in effect.
    hand.run("gauge.show", json!({ "angle": 24.0 }));
    let (a, b) = (hand.place(300.0, 400.0), hand.place(300.0, 440.0));
    hand.click(a);
    assert!(matches!(hand.click(b), Reply::Run(_)));
    assert_eq!(seen(&hand), 24.0);
    let size = hand.size();

    // Its handle on the upper line, 48 from where that line enters the area on the left.
    let (sin, cos) = 24.0_f64.to_radians().sin_cos();
    let ring = ring_of(&hand).expect("the handle");
    assert!(
        ((ring[0] - a[0]) * sin + (ring[1] - a[1]) * cos).abs() < 1e-9,
        "on a's line"
    );
    let end = [ring[0] - 48.0 * cos, ring[1] + 48.0 * sin];
    let area = hand.bench.view().area();
    let edge = [end[0], end[1], area.width - end[0], area.height - end[1]];
    assert!(edge.iter().all(|e| *e > -1e-9), "{end:?} in the area");
    assert!(edge.iter().any(|e| e.abs() < 1e-9), "{end:?} on its edge");

    // A press on the line 5 from the handle's middle takes the handle; a turn of 40 about the
    // band's middle turns it by 40, with no jump at the press; Shift to the nearest 45.
    let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let press = [ring[0] + 5.0 * cos, ring[1] - 5.0 * sin];
    hand.moved(press);
    assert_eq!(hand.shape(), PointerShape::Hand);
    hand.send(PointerKind::Down, PRIMARY, press, false);
    assert_eq!(
        hand.shape(),
        PointerShape::HandClosed,
        "the handle, not the line"
    );
    let there = about(press, middle, 40.0);
    hand.moved(there);
    assert_eq!(
        drawn_angle(&hand),
        Some((64.0, true)),
        "no jump at the press"
    );
    hand.send(PointerKind::Move, None, there, true);
    assert_eq!(drawn_angle(&hand), Some((45.0, true)));
    let reply = hand.send(PointerKind::Up, PRIMARY, there, true);
    ran(&mut hand, reply);
    assert_eq!((seen(&hand), gauge(&hand.bench).angle), (45.0, Some(45.0)));
    close(hand.size()[0], size[0]);
    close(hand.size()[1], size[1]);

    // A thin band beside its handle: near the middle the angle holds; where the pointer leaves
    // that circle it is taken anew, with no jump. (3.5 wide: two clicks 3 apart are one.)
    hand.run("gauge.clear", json!({}));
    hand.run("gauge.show", json!({ "angle": 90.0 }));
    let x = hand.place(300.0, 0.0)[0];
    hand.click([x, 48.0]);
    hand.click([x + 3.5, 48.0]);
    let ring = ring_of(&hand).expect("the handle");
    close(ring[0], x + 3.5);
    close(ring[1], 48.0);
    let middle = [x + 1.75, 48.0];
    hand.send(PointerKind::Down, PRIMARY, ring, false);
    hand.moved([ring[0] + 10.0, ring[1]]);
    assert_eq!(
        drawn_angle(&hand),
        Some((90.0, true)),
        "within 24 of the middle"
    );
    hand.moved(about([x + 41.75, 48.0], middle, 30.0));
    assert_eq!(drawn_angle(&hand), Some((90.0, true)), "the circle left");
    hand.moved(about([x + 41.75, 48.0], middle, 50.0));
    assert_eq!(drawn_angle(&hand), Some((110.0, true)));
    // Escape: as it was, no command.
    assert_eq!(hand.escape(), Reply::Handled);
    assert_eq!(drawn_angle(&hand), Some((90.0, true)));
    assert_eq!(
        hand.send(PointerKind::Up, PRIMARY, ring, false),
        Reply::Ignored
    );
    assert_eq!(seen(&hand), 90.0);

    // A level band larger than the page is wide stops at the last angle that fitted.
    let tall = json!({ "page": 1, "from_x": 100.0, "from_y": 100.0, "to_x": 100.0, "to_y": 800.0 });
    hand.run("gauge.set", tall);
    let ring = ring_of(&hand).expect("the handle");
    let middle = hand.place(100.0, 392.0);
    hand.send(PointerKind::Down, PRIMARY, ring, false);
    hand.moved(about(ring, middle, 60.0));
    assert_eq!(drawn_angle(&hand), Some((60.0, true)));
    hand.moved(about(ring, middle, 87.0));
    assert_eq!(drawn_angle(&hand), Some((60.0, true)), "past the fit");
    let reply = hand.send(PointerKind::Up, PRIMARY, about(ring, middle, 87.0), false);
    ran(&mut hand, reply);
    assert_eq!(seen(&hand), 60.0);

    // The pointer over a line names it: level, rising, upright, falling, level again.
    for (angle, shape) in [
        (10.0, PointerShape::EdgeLevel),
        (30.0, PointerShape::EdgeRising),
        (80.0, PointerShape::EdgeUpright),
        (130.0, PointerShape::EdgeFalling),
        (170.0, PointerShape::EdgeLevel),
    ] {
        let band = json!({ "page": 1, "from_x": 300.0, "from_y": 400.0, "to_x": 330.0,
            "to_y": 370.0, "angle": angle });
        hand.run("gauge.set", band);
        hand.moved(hand.place(300.0, 442.0));
        assert_eq!(hand.shape(), shape, "{angle}");
    }

    // From the artwork: nothing before the first click, the aim a point.
    hand.run("gauge.show", json!({ "take": true }));
    assert_eq!(
        (gauge(&hand.bench).angle, gauge(&hand.bench).held),
        (None, None)
    );
    let p = hand.place(300.0, 400.0);
    let toward = |degrees: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [p[0] + 100.0 * cos, p[1] - 100.0 * sin]
    };
    let r = [p[0], p[1] + 30.0];
    hand.moved(p);
    assert!(hand.marks().is_empty(), "nothing drawn");
    let aim = hand
        .tool
        .aim(&ToolView::new(&hand.bench.session, hand.bench.window));
    assert!(matches!(aim, Aim::At { line: None, .. }), "{aim:?}");
    // Three clicks; the line through the first follows the pointer, its angle beside it.
    hand.click(p);
    hand.moved(toward(24.0));
    assert_eq!(drawn_angle(&hand), Some((24.0, false)));
    let angle = crate::tape::angle_text(24.0, false);
    let text = Text::Message {
        key: TextKey::message("tape-angle"),
        args: vec![("a", angle)],
    };
    assert_eq!(label(&hand), vec![text]);
    // The second click within 3 of the first: nothing.
    assert_eq!(hand.click([p[0] + 2.0, p[1]]), Reply::Ignored);
    hand.moved(toward(24.0));
    assert_eq!(drawn_angle(&hand), Some((24.0, false)));
    hand.click(toward(24.0));
    hand.moved(r);
    assert_eq!(drawn_angle(&hand), Some((24.0, true)));
    let reply = hand.click(r);
    assert!(matches!(&reply, Reply::Run(run) if run.settings["next"] == json!(true)));
    assert_eq!((seen(&hand), gauge(&hand.bench).angle), (24.0, Some(24.0)));
    // A drag and a click.
    hand.run("gauge.show", json!({ "take": true }));
    hand.drag(PRIMARY, p, toward(24.0), false);
    assert!(matches!(hand.click(r), Reply::Run(_)));
    assert_eq!(seen(&hand), 24.0);
    // A set size hangs after the second click, and the third puts it.
    hand.run("gauge.show", json!({ "take": true }));
    hand.run("gauge.show", json!({ "size": 5.0 }));
    hand.click(p);
    hand.click(toward(24.0));
    hand.moved(r);
    assert_eq!(drawn_angle(&hand), Some((24.0, true)), "it hangs");
    let reply = hand.click(r);
    assert!(matches!(reply, Reply::Run(_)));
    assert_eq!(seen(&hand), 24.0);
    close(hand.size()[0], 5.0 * MM);
    // Shift steps of 45 while the first line is sought, none after.
    hand.run("gauge.show", json!({ "size": 0.0 }));
    hand.run("gauge.show", json!({ "take": true }));
    hand.click(p);
    hand.send(PointerKind::Move, None, toward(50.0), true);
    assert_eq!(drawn_angle(&hand), Some((45.0, false)));
    hand.drag(PRIMARY, toward(50.0), toward(50.0), true);
    hand.send(PointerKind::Move, None, r, true);
    assert_eq!(drawn_angle(&hand), Some((45.0, true)), "no step after");
    assert_eq!(hand.escape(), Reply::Handled);
    assert_eq!(gauge(&hand.bench).angle, None, "the field stays empty");
}

fn message(id: &str) -> Text {
    Text::Key(TextKey::message(id))
}

/// The contents of the bar one by one, the lines and lists opened.
fn items(content: &Content) -> Vec<&Content> {
    match content {
        Content::Line(first, second) => [items(first), items(second)].concat(),
        Content::List(all) => all.iter().flat_map(items).collect(),
        Content::Bar {
            needed,
            last,
            under,
        } => (needed.iter().chain(last.as_deref()).chain(under))
            .flat_map(items)
            .collect(),
        one => vec![one],
    }
}

/// What the bar shows of the size: the field's value and its list's rows; beside it what is
/// measured, and whether Keep can be pressed.
struct Seen {
    value: Text,
    rows: Vec<EntryRow>,
    measured: Option<Text>,
    keep: Option<bool>,
}

impl Seen {
    fn of(bench: &Bench) -> Seen {
        let cx = ToolView::new(&bench.session, bench.window);
        let bar = gauge_tool(bench).options(&cx).expect("a bar");
        let all = items(&bar);
        let entry = all.iter().find_map(|item| match item {
            Content::Entry {
                key,
                value,
                rows,
                tabs,
                ..
            } if key == "size" => {
                let chosen = tabs.iter().flat_map(|tabs| &tabs.tabs[tabs.chosen].rows);
                Some((
                    value.clone(),
                    rows.iter().flatten().chain(chosen).cloned().collect(),
                ))
            }
            _ => None,
        });
        let (value, rows) = entry.expect("the size's field");
        let measured = all.iter().find_map(|item| match item {
            Content::Label(Text::Key(key)) if format!("{key:?}").contains("-measured-") => {
                Some(Text::Key(key.clone()))
            }
            _ => None,
        });
        let keep = all.iter().find_map(|item| match item {
            Content::Press { run, enabled, .. } => (run.id == "gauge.keep").then_some(*enabled),
            _ => None,
        });
        Seen {
            value,
            rows,
            measured,
            keep,
        }
    }

    fn chosen(&self) -> Vec<Text> {
        let chosen = self.rows.iter().filter(|row| row.chosen);
        chosen.map(|row| row.label.clone()).collect()
    }

    fn row(&self, label: &Text) -> &EntryRow {
        let row = self.rows.iter().find(|row| row.label == *label);
        row.expect("the row")
    }
}

/// The lines of the held band's label.
fn label(hand: &Hand) -> Vec<Text> {
    let lines = hand.marks().into_iter().find_map(|mark| match mark.shape {
        Shape::Label { lines, .. } => Some(lines),
        _ => None,
    });
    lines.expect("a label")
}

/// The giver's command that opens its document, in `window`: what it asks of the Window.
fn document(bench: &mut Bench, window: WindowId) -> Vec<WindowRequest> {
    let mut cx = RunContext::new(&mut bench.session, Some(window), &bench.jobs);
    let ran = (bench.registrar.registry()).run_json(&mut cx, DOCUMENT, json!({}));
    ran.expect("it opens");
    cx.take_requests()
}

fn browse(window: WindowId) -> Vec<WindowRequest> {
    let address = ADDRESS.to_string();
    vec![WindowRequest::Browse { window, address }]
}

/// whoever gives the sizes is told which of them is the
/// one in effect, of which window, and that none is once it is another size or Free.
#[test]
fn the_giver_is_told_which_size_is_taken() {
    let (mut hand, told) = Hand::given("gauge-told");
    let (own, second) = (hand.bench.window, hand.bench.session.open_window());
    let mut show = |window: WindowId, settings: Value| {
        hand.bench.run_in(window, "gauge.show", settings);
        std::mem::take(&mut *told.lock().unwrap())
    };
    let taken = |window: WindowId, id: Option<&str>| vec![(window.0, id.map(str::to_string))];
    assert_eq!(show(own, json!({ "rule": SMALL })), taken(own, Some(SMALL)));
    let inch = show(second, json!({ "rule": INCH }));
    assert_eq!(inch, taken(second, Some(INCH)));
    assert_eq!(show(second, json!({ "size": 0 })), taken(second, None));
    let rule = gauge_in(&hand.bench.session, own).rule;
    assert_eq!(rule.map(|rule| rule.id.clone()), Some(SMALL.to_string()));
}

/// a given size in effect is a row, not a number.
#[test]
fn a_rule_in_effect() {
    let (mut hand, _) = Hand::given("gauge-rule");
    // The label's last line, the type size, is asked for.
    hand.run("gauge.estimate", json!({ "on": true }));
    let own = hand.bench.window;
    let second = hand.bench.session.open_window();
    let p = hand.place(200.0, 300.0);

    // Two rows of 2 mm: each its mark and what it measures, the first its document. A band held at
    // the first stays when it is picked again, and goes at the other.
    hand.run("gauge.show", json!({ "rule": SMALL }));
    hand.click(p);
    close(hand.size()[0], 2.0 * MM);
    let seen = Seen::of(&hand.bench);
    assert_eq!(seen.chosen(), [message(SMALL)]);
    assert_eq!(seen.measured, Some(message("test-measured-x")));
    assert_eq!(document(&mut hand.bench, own), browse(own));
    let before = gauge(&hand.bench);
    hand.run("gauge.show", json!({ "rule": SMALL }));
    assert_eq!(gauge(&hand.bench), before, "the row in effect again");
    hand.run("gauge.show", json!({ "rule": FIGURES }));
    let now = gauge(&hand.bench);
    assert_eq!(
        (now.held, now.size),
        (None, before.size),
        "another measurement"
    );
    assert!(now.epoch > before.epoch);
    let seen = Seen::of(&hand.bench);
    assert_eq!(seen.chosen(), [message(FIGURES)]);
    assert_eq!(seen.measured, Some(message("test-measured-figures")));

    // 2 typed is a typed size: no mark, Keep, a band of it held anew.
    hand.click(p);
    hand.run("gauge.show", json!({ "size": 2 }));
    assert_eq!(gauge(&hand.bench).held, None, "a number in place of a row");
    let seen = Seen::of(&hand.bench);
    assert_eq!(
        (seen.chosen(), seen.measured, seen.keep),
        (vec![], None, Some(true))
    );

    // The switch turned and Shift: the rule stays, its name under "Width".
    hand.run("gauge.show", json!({ "rule": SMALL }));
    let width = Text::Message {
        key: TextKey::message("gauge-width-mm"),
        args: vec![("d", "2.00".to_string())],
    };
    // Then the type size by the rule's small x: 2 mm, 5.67 pt / 0.519.
    let typed = Text::Message {
        key: TextKey::message("gauge-type-x"),
        args: vec![("x", "10.9".to_string())],
    };
    let named = vec![width, message(SMALL), typed];
    hand.run("gauge.show", json!({ "upright": true }));
    hand.click(p);
    assert!((hand.held().angle == 90.0));
    assert_eq!(label(&hand), named, "the switch turned");
    hand.run("gauge.show", json!({ "upright": false }));
    // The switch turns the held band now: a new one is put under Shift.
    hand.run("gauge.clear", json!({}));
    hand.drag(PRIMARY, p, p, true);
    assert!((hand.held().angle == 90.0));
    assert_eq!(label(&hand), named, "under Shift");
    assert_eq!(Seen::of(&hand.bench).chosen(), [message(SMALL)]);

    // A size in inches: 72 / 16 points, "1/16 in" in millimeters and in inches.
    hand.run("gauge.show", json!({ "rule": INCH }));
    hand.click(p);
    close(hand.size()[0], 72.0 / 16.0);
    let fraction = |id: &str, args: Vec<(&'static str, &str)>| Text::Message {
        key: TextKey::message(id),
        args: args.into_iter().map(|(k, v)| (k, v.to_string())).collect(),
    };
    for unit in ["mm", "in"] {
        hand.run("view.units", json!({ "unit": unit }));
        let seen = Seen::of(&hand.bench);
        assert_eq!(seen.value, fraction("gauge-fraction", vec![("d", "1/16")]));
        let row = seen.row(&message(INCH));
        let note = fraction("gauge-fraction-mm", vec![("d", "1/16"), ("m", "1.59")]);
        assert_eq!(row.note.as_ref(), Some(&note), "{unit}");
        let height = Text::Join(vec![
            message("gauge-height"),
            Text::Plain(" ".to_string()),
            fraction("gauge-fraction", vec![("d", "1/16")]),
        ]);
        // Then the type size by a capital or a small o: 4.5 pt / 0.716 and / 0.519.
        let typed = fraction("gauge-type-both", vec![("c", "6.3"), ("x", "8.7")]);
        let lines = [height, message(INCH), typed];
        assert_eq!(label(&hand), lines);
    }
    hand.run("view.units", json!({ "unit": "mm" }));

    // Another tab chosen: its sizes are listed; the size in effect stays.
    hand.run(TAB, json!({ "tab": "first" }));
    assert!(Seen::of(&hand.bench).row(&message(MARK)).run.id == "gauge.show");
    let state = gauge(&hand.bench);
    let rule = state.rule.as_ref().map(|rule| rule.id.as_str());
    assert_eq!(rule, Some(INCH));

    // The giver's own command in the second window: that window, that address.
    assert_eq!(document(&mut hand.bench, second), browse(second));

    // Refused, nothing changed.
    let before = (
        gauge(&hand.bench),
        hand.bench.session.start_arrangement().clone(),
    );
    for (id, settings) in [
        ("gauge.show", json!({ "rule": SMALL, "size": 2 })),
        ("gauge.show", json!({ "rule": SMALL, "size": 0 })),
        ("gauge.show", json!({ "rule": "xx" })),
    ] {
        let refused = hand.bench.try_run(id, settings.clone()).err();
        assert_eq!(
            refused.map(|e| e.code),
            Some("command.settings"),
            "{settings}"
        );
    }
    let after = (
        gauge(&hand.bench),
        hand.bench.session.start_arrangement().clone(),
    );
    assert_eq!(before, after, "nothing changed");

    // His own 2 mm under a name, then the given one: its row alone is marked, its document and its
    // name shown; his row picked after it shows his.
    hand.run("gauge.keep", json!({ "size": 2, "name": "Client" }));
    hand.run("gauge.show", json!({ "rule": SMALL }));
    hand.click(p);
    let seen = Seen::of(&hand.bench);
    assert_eq!(seen.chosen(), [message(SMALL)]);
    assert_eq!(seen.measured, Some(message("test-measured-x")));
    // The type size by the small x: 2 mm, 5.67 pt / 0.519.
    let by_x = Text::Message {
        key: TextKey::message("gauge-type-x"),
        args: vec![("x", "10.9".to_string())],
    };
    assert_eq!(label(&hand)[1..], [message(SMALL), by_x]);
    assert_eq!(document(&mut hand.bench, own), browse(own));
    let client = Text::Plain("Client".to_string());
    let pick = seen.row(&client).run.clone();
    hand.run(&pick.id, pick.settings);
    hand.click(p);
    let seen = Seen::of(&hand.bench);
    assert_eq!((seen.chosen(), seen.measured), (vec![client.clone()], None));
    // No rule: by a capital and by a small x, 5.67 pt / 0.716 and / 0.519.
    let both = Text::Message {
        key: TextKey::message("gauge-type-both"),
        args: vec![("c", "7.9".to_string()), ("x", "10.9".to_string())],
    };
    assert_eq!(label(&hand)[1..], [client, both]);

    // A note cut at 120 characters, seen in the other window.
    hand.run("gauge.note", json!({ "place": 1, "note": "é".repeat(130) }));
    let frame = hand.bench.session.arrangement(second).expect("a frame");
    assert_eq!(stored(frame).gauge_sizes[0].note, "é".repeat(120));
}

/// The level line drawn now and the middle of its sign, surface places: the line's y, the sign's.
fn caught_line(hand: &Hand) -> (f64, Option<[f64; 2]>) {
    let (lines, ..) = hand.drawn().expect("a line");
    let square = hand.marks().into_iter().find_map(|mark| match mark.shape {
        Shape::Polygon(corners) if matches!(mark.style, Style::Color(_)) => {
            let of = |i: usize| corners.iter().map(move |corner| corner[i]);
            let middle = |i| {
                let most = of(i).fold(f64::NEG_INFINITY, f64::max);
                (of(i).fold(f64::INFINITY, f64::min) + most) / 2.0
            };
            Some([middle(0), middle(1)])
        }
        _ => None,
    });
    (lines[0], square)
}

/// The surface place of the first line of a band in progress, as drawn.
fn first_line(hand: &Hand) -> f64 {
    hand.drawn().expect("a band in progress").0[0]
}

/// The surface place of the lone "x"'s baseline under it, and the pointer `below` device pixels
/// lower there.
fn under_x(hand: &Hand, below: f64) -> ([f64; 2], [f64; 2]) {
    let view = hand.bench.view();
    let [x, y] = view.shown_point(EDGES_X[0] + 1.7, EDGES_X[1]).unwrap();
    let device = 72.0 / f64::from(view.ppi());
    let on = view.area_point([x, y]).unwrap();
    let at = view.area_point([x, y + below * device]).unwrap();
    (on, at)
}

/// an arrow leaves the catch. By an edge the arrows move what stands on it off
/// it, the click after them catches nothing, and the ± of the line put there is finer across it.
#[test]
fn a_nudge_leaves_the_catch() {
    let mut hand = Hand::engine("161-t-n3", 1.0);
    let (_, at) = under_x(&hand, 4.0);
    hand.moved(at);
    let (caught, square) = caught_line(&hand);
    assert!(square.is_some(), "the lone line caught");
    // A quarter of a pixel down: off the edge, the pointer's place on the line, no square.
    let (off, reply) = hand.nudge(at, [0.0, 0.25]);
    assert!(matches!(reply, Reply::Nudged { run: None, .. }));
    let (line, square) = caught_line(&hand);
    assert!((line - caught - 0.25).abs() < 1e-9 && square.is_none());
    assert!((off[1] - line).abs() < 1e-9);
    // Along the line: the line and its ± as they were.
    let (off, reply) = hand.nudge(off, [0.25, 0.0]);
    assert!(matches!(reply, Reply::Nudged { run: None, .. }));
    assert!((caught_line(&hand).0 - line).abs() < 1e-9);
    hand.send(PointerKind::Down, PRIMARY, off, false);
    hand.send(PointerKind::Up, PRIMARY, off, false);
    assert!((first_line(&hand) - off[1]).abs() < 1e-9, "put there");
    let half = hand.half();
    let other = [off[0], off[1] - 120.0];
    hand.moved(other);
    hand.click(other);
    assert!(
        (hand.size()[1] - 1.25 * half).abs() < 1e-9,
        "a quarter and one"
    );

    // The aim: the surface place of the line a press here puts.
    let aim = |hand: &Hand| {
        let cx = ToolView::new(&hand.bench.session, hand.bench.window);
        let Aim::At { point, .. } = hand.tool.aim(&cx) else {
            panic!("no aim");
        };
        let view = hand.bench.view();
        let at = view.shown_point(point.x, point.y).unwrap();
        view.area_point(at).unwrap()[1]
    };
    let put = |hand: &mut Hand, lines: [f64; 2]| {
        hand.run("gauge.clear", json!({}));
        for y in lines {
            hand.moved([at[0], y]);
            hand.click([at[0], y]);
        }
        hand.held()
    };

    // A band standing away, the pointer 4 off an edge outside it: the aim is where the click puts
    // the first line, on the edge.
    let away = put(&mut hand, [at[1] - 160.0, at[1] - 120.0]);
    hand.moved(at);
    close(aim(&hand), caught);
    assert!(at[1] - caught > 3.0);
    hand.click(at);
    close(first_line(&hand), caught);
    hand.escape();
    // An arrow across goes from the edge, the band as it was; the click after it catches nothing.
    hand.moved(at);
    let (to, reply) = hand.nudge(at, [0.0, 0.25]);
    assert!(matches!(reply, Reply::Nudged { run: None, .. }));
    close(to[1], caught + 0.25);
    assert_eq!(hand.held(), away);
    hand.click(to);
    close(first_line(&hand), to[1]);
    hand.escape();
    // Shift let go at rest: the press asks at its own angle.
    hand.send(PointerKind::Move, None, at, true);
    hand.click(at);
    close(first_line(&hand), caught);
    hand.escape();

    // The band's second line 4 pixels on the other side of the edge: arrows that began with the aim
    // alone come within its reach and leave it.
    hand.run("gauge.snap", json!({ "on": false }));
    let beyond = put(&mut hand, [at[1] - 120.0, caught - 4.0]);
    hand.run("gauge.snap", json!({ "on": true }));
    hand.moved(at);
    let (to, reply) = hand.nudge(at, [0.0, -0.25]);
    assert!(matches!(reply, Reply::Nudged { run: None, .. }));
    let (_, reply) = hand.nudge(to, [0.0, -0.25]);
    assert_eq!(reply, Reply::Ignored);
    assert_eq!(hand.held(), beyond, "nothing that stands");
    // Within reach of that line and of the edge: the aim is where the line stands once pressed.
    let both = [at[0], caught + 1.0];
    hand.moved(both);
    let aimed = aim(&hand);
    hand.send(PointerKind::Down, PRIMARY, both, false);
    let (lines, ..) = hand.drawn().expect("the band");
    close(aimed, lines[1]);
    close(aimed, caught);
    hand.send(PointerKind::Up, PRIMARY, both, false);
    assert_eq!(hand.held(), beyond, "a click puts it back");

    // A size in effect, a band of it standing away: the aim is the second line the click puts.
    hand.run("gauge.show", json!({ "size": 2.0 }));
    hand.moved([at[0], at[1] - 160.0]);
    hand.click([at[0], at[1] - 160.0]);
    let away = hand.held();
    // Half of the band, 1 mm, below the pointer 4 off the edge.
    let hung = [at[0], at[1] + MM * 300.0 / 72.0];
    hand.moved(hung);
    let aimed = aim(&hand);
    close(aimed, caught);
    hand.click(hung);
    assert_ne!(hand.held(), away);
    let to = hand.held().to.at;
    let view = hand.bench.view();
    let line = view.area_point(view.shown_point(to.x, to.y).unwrap());
    close(line.unwrap()[1], aimed);
    hand.run("gauge.show", json!({ "size": 0.0 }));

    // A band whose second line a caught click put: along it nothing runs, across it that line
    // alone goes a quarter off the edge.
    hand.run("gauge.clear", json!({}));
    let above = [at[0], at[1] - 120.0];
    hand.moved(above);
    hand.click(above);
    hand.moved(at);
    hand.click(at);
    let shows = |hand: &Hand| {
        let view = hand.bench.view();
        let x = view.shown_point(hand.held().to.at.x, hand.held().to.at.y);
        hand.lines()
            .map(|y| view.area_point([x.unwrap()[0], y]).unwrap()[1])
    };
    let before = shows(&hand);
    assert!((before[1] - caught).abs() < 1e-9, "the second caught");
    let (at, reply) = hand.nudge(at, [0.25, 0.0]);
    assert!(matches!(reply, Reply::Nudged { run: None, .. }));
    assert_eq!(shows(&hand), before);
    let (_, reply) = hand.nudge(at, [0.0, 0.25]);
    assert!(matches!(reply, Reply::Nudged { run: Some(_), .. }));
    let after = shows(&hand);
    assert_eq!(after[0], before[0]);
    assert!((after[1] - before[1] - 0.25).abs() < 1e-9);
    // Inside the band, which an arrow takes whole: along it nothing runs either.
    let inside = [at[0], at[1] - 60.0];
    hand.moved(inside);
    let band = hand.held();
    let (_, reply) = hand.nudge(inside, [0.25, 0.0]);
    assert!(matches!(reply, Reply::Nudged { run: None, .. }));
    assert_eq!(hand.held(), band);

    // A second line that follows, away from the edges, nudged along: its ± as by the pointer.
    hand.run("gauge.clear", json!({}));
    let [first, second] = [at[1] - 160.0, at[1] - 120.0].map(|y| [at[0], y]);
    hand.moved(first);
    hand.click(first);
    hand.moved(second);
    let (second, reply) = hand.nudge(second, [0.25, 0.0]);
    assert!(matches!(reply, Reply::Nudged { run: None, .. }));
    hand.click(second);
    assert!((hand.size()[1] - 2.0 * half).abs() < 1e-9);
}

/// the lone line stands on the lone "x"'s baseline from 4 pixels below,
/// the square at the pointer's foot; Primary goes free; a press and a release take the answer of
/// the last move; the sizes are logical pixels; a geometry that comes moves nothing; a zoom under a
/// resting pointer shows the line free.
#[test]
fn an_edge_caught() {
    let mut hand = Hand::engine("146-t-g4", 1.0);
    let scale = hand.bench.view().scale();
    let (on, at) = under_x(&hand, 4.0);
    hand.moved(at);
    let (line, square) = caught_line(&hand);
    assert!((line - on[1]).abs() <= 0.01 * scale, "{line} for {}", on[1]);
    let square = square.expect("the square");
    assert!((square[0] - at[0]).abs() < 1e-9 && (square[1] - on[1]).abs() <= 0.01 * scale);
    // Primary: at the pointer, no square.
    let primary = Mods {
        primary: true,
        ..Mods::default()
    };
    hand.send_mods(PointerKind::Move, None, at, primary);
    let (line, square) = caught_line(&hand);
    assert!(
        (line - at[1]).abs() < 1e-6 && square.is_none(),
        "free with Primary"
    );
    // Caught again, then a press with Primary and no move puts the first line free.
    hand.moved(at);
    assert!(caught_line(&hand).1.is_some());
    hand.send_mods(PointerKind::Down, PRIMARY, at, primary);
    hand.send_mods(PointerKind::Up, PRIMARY, at, primary);
    let y = first_line(&hand);
    assert!((y - at[1]).abs() < 1e-6);
    hand.escape();
    // A click there, no move: the first line on the baseline, no command runs.
    hand.moved(at);
    assert_eq!(
        hand.click(at),
        Reply::Handled,
        "a click near an edge runs nothing"
    );
    let y = first_line(&hand);
    assert!((y - on[1]).abs() <= 0.01 * scale, "the first line caught");
    hand.escape();
    // By the page's lower edge, where nothing is painted: the line put stands on it.
    let view = hand.bench.view();
    let [x, y] = [100.0, EDGES_PAGE[1]];
    let (on, at) = (
        view.area_point([x, y]),
        view.area_point([x, y - 3.0 * 0.24]),
    );
    let (on, at) = (on.unwrap(), at.unwrap());
    hand.moved(at);
    let (line, square) = caught_line(&hand);
    assert!((line - on[1]).abs() < 1e-6 && square.is_some());
    hand.click(at);
    assert!(
        (first_line(&hand) - on[1]).abs() < 1e-6,
        "on the page's edge"
    );
    hand.escape();
    // A zoom about the resting pointer, a whole device pixel kept: the line free, no square. At
    // the panel's top edge across the page's middle, where neither zoom meets a pan limit.
    let view = hand.bench.view();
    let [left, _, right, top] = EDGES_PANEL;
    let edge = view.shown_point(f64::midpoint(left, right), top).unwrap();
    let at = view
        .area_point([edge[0], edge[1] + 4.0 * 72.0 / 300.0])
        .unwrap();
    hand.moved(at);
    assert!(caught_line(&hand).1.is_some(), "the panel's top edge");
    let kept = hand.bench.view().page_point(at);
    let about = json!({ "scale": 2.0 * scale, "at": { "x": at[0], "y": at[1] } });
    hand.bench.run("view.zoom.set", about);
    assert_eq!(
        hand.bench.view().page_point(at),
        kept,
        "the shown point kept to the bit"
    );
    let (line, square) = caught_line(&hand);
    assert!(
        (line - at[1]).abs() < 1e-6 && square.is_none(),
        "free after a zoom"
    );

    // The 9 device pixels: free at display scale 1, caught at 2.
    let mut hand = Hand::engine("146-t-g4-nine", 1.0);
    let (_, at) = under_x(&hand, 9.0);
    hand.moved(at);
    assert!(caught_line(&hand).1.is_none(), "9 pixels at scale 1");
    let mut hand = Hand::engine("146-t-g4-two", 2.0);
    let (on, at) = under_x(&hand, 9.0);
    hand.moved(at);
    let (line, square) = caught_line(&hand);
    assert!(square.is_some() && (line - on[1]).abs() <= 0.01 * hand.bench.view().scale());

    // Before the geometry the line is free; it comes with no move: nothing changes; the next move
    // catches. Again before it: a press with no move puts the first line where it was drawn.
    let mut hand = Hand::engine("146-t-g4-late", 1.0);
    hand.bench.run("gauge.snap", json!({ "on": false }));
    for page in ["view.page.next", "view.page.previous"] {
        hand.bench.run(page, json!({}));
        hand.bench.drain(&hand.stub);
    }
    hand.bench.run("gauge.snap", json!({ "on": true }));
    let (on, at) = under_x(&hand, 4.0);
    // The walk starts at this poll; the move goes past the hand's check that its own poll starts
    // nothing, for here the walk runs.
    hand.bench.session.poll(&hand.bench.jobs);
    let window = hand.bench.window;
    let e = PointerEvent {
        kind: PointerKind::Move,
        button: None,
        mods: Mods::default(),
        surface: SurfacePoint { x: at[0], y: at[1] },
        page: hand.bench.view().user_point(at),
    };
    hand.bench.session.pointer(window, &e);
    let cx = &mut ToolContext::new(&hand.bench.session, window);
    hand.tool.pointer(cx, &e);
    let before = hand.marks();
    assert!(caught_line(&hand).1.is_none(), "free before the geometry");
    hand.bench.drain(&hand.stub);
    assert_eq!(
        hand.marks(),
        before,
        "the geometry came: the overlay unchanged"
    );
    hand.bench.drain(&hand.stub);
    hand.send(PointerKind::Down, PRIMARY, at, false);
    let y = first_line(&hand);
    assert!((y - at[1]).abs() < 1e-6, "put where it was drawn, free");
    hand.escape();
    hand.moved(at);
    let (line, _) = caught_line(&hand);
    assert!(
        (line - on[1]).abs() <= 0.01 * hand.bench.view().scale(),
        "the next move catches"
    );

    // with the switch off nothing is caught and no walk starts; on again, the next move
    // catches. The geometry of page 1 is held, page 2 was never walked.
    hand.bench.run("gauge.snap", json!({ "on": false }));
    assert!(!hand.bench.session.gauge_snap());
    hand.moved(at);
    let (line, square) = caught_line(&hand);
    assert!(
        (line - at[1]).abs() < 1e-6 && square.is_none(),
        "free while off"
    );
    hand.click(at);
    let y = first_line(&hand);
    assert!((y - at[1]).abs() < 1e-6);
    hand.escape();
    hand.bench.run("gauge.snap", json!({ "on": true }));
    hand.moved(at);
    let (line, square) = caught_line(&hand);
    assert!(square.is_some() && (line - on[1]).abs() <= 0.01 * hand.bench.view().scale());
    // Off, on a page not yet read: no walk starts at a poll.
    hand.bench.run("gauge.snap", json!({ "on": false }));
    hand.bench.run("view.page.next", json!({}));
    hand.bench.session.poll(&hand.bench.jobs);
    let walks = hand.bench.session.running.iter();
    assert_eq!(
        walks
            .filter(|job| job.kind == crate::session::Kind::Geometry)
            .count(),
        0
    );
}

/// The surface place of the Cyan panel's top edge at the page's middle, and the pointer `below`
/// device pixels lower there (display scale 1).
fn at_panel(hand: &Hand, below: f64) -> ([f64; 2], [f64; 2]) {
    let view = hand.bench.view();
    let [left, _, right, top] = EDGES_PANEL;
    let on = view.area_point(view.shown_point(f64::midpoint(left, right), top).unwrap());
    let on = on.unwrap();
    (on, [on[0], on[1] + below])
}

/// The band's mark: its first line's point and the following one's, user space.
fn band_points(hand: &Hand) -> ([f64; 2], Option<[f64; 2]>) {
    let marks = hand.marks().into_iter();
    let mut band = marks.filter_map(|mark| match mark.shape {
        Shape::Band { from, to, .. } => Some((from, to)),
        _ => None,
    });
    band.next_back().expect("a band drawn")
}




#[test]
fn an_edge_caught_by_a_band() {
    let mut hand = Hand::engine("146-t-g4-band", 1.0);
    let scale = hand.bench.view().scale();
    let pt = 0.01 * scale;
    let (on, near) = at_panel(&hand, 4.0);
    // 40 pixels above the edge: 9.6 pt, nothing within reach.
    let free = [on[0], on[1] - 40.0];
    // The following line, then released at the last move's point: put where it was drawn.
    hand.moved(free);
    hand.click(free);
    hand.moved(near);
    let (lines, ..) = hand.drawn().expect("a band in progress");
    assert!(
        (lines[1] - on[1]).abs() <= pt,
        "the following line: {lines:?}"
    );
    hand.escape();
    hand.moved(free);
    hand.drag(PRIMARY, free, near, false);
    let edge = hand.bench.view().shown_point(0.0, EDGES_PANEL[3]).unwrap()[1];
    let [from, to] = hand.lines();
    assert!(
        (from - (edge - 40.0 / scale)).abs() < 1e-6 && (to - edge).abs() <= 0.01,
        "released where drawn: {from} {to} for {edge}"
    );
    hand.run("gauge.clear", json!({}));
    // `Again`: the first line taken by the right button, released at its last move's point.
    hand.moved(free);
    hand.click(free);
    hand.send(PointerKind::Down, RIGHT, free, false);
    hand.send(PointerKind::Move, None, near, false);
    hand.send(PointerKind::Up, RIGHT, near, false);
    assert!(
        (first_line(&hand) - on[1]).abs() <= pt,
        "`Again` put where drawn"
    );
    hand.escape();
    // A set size of 5 mm hanging by its middle, its lower line 4 pixels below the edge: moved by
    // that line; put, then dragged whole from 40 pixels above to 4 below: on it again.
    hand.run("gauge.show", json!({ "size": 5 }));
    let half = 5.0 / 25.4 * 72.0 / 2.0 * scale;
    let hang = [on[0], near[1] - half];
    hand.moved(hang);
    let (lines, ..) = hand.drawn().expect("the set size");
    let lower = lines.iter().copied().fold(f64::MIN, f64::max);
    assert!(
        (lower - on[1]).abs() <= pt,
        "the set size by its lower line: {lines:?}"
    );
    let above = [on[0], free[1] - half];
    hand.moved(above);
    hand.click(above);
    hand.drag(PRIMARY, above, hang, false);
    let lower = hand.lines().into_iter().fold(f64::MIN, f64::max);
    assert!(
        (lower - edge).abs() <= 0.01,
        "dragged whole: {lower} for {edge}"
    );

    // Page 2, the gauge at 24°: the following line on the turned panel's top edge.
    let mut hand = Hand::engine("146-t-g4-turned", 1.0);
    hand.bench.run("view.page.next", json!({}));
    hand.bench.drain(&hand.stub);
    hand.bench.session.poll(&hand.bench.jobs);
    hand.bench.drain(&hand.stub);
    hand.run("gauge.show", json!({ "angle": 24.0 }));
    let (size, degrees) = EDGES_TURNED;
    let [a, b, c, d, e, f] = edges_turn(size, degrees);
    let [left, _, right, top] = EDGES_PANEL;
    let x = f64::midpoint(left, right);
    let point = [a * x + c * top + e, b * x + d * top + f];
    let view = hand.bench.view();
    let edge = view.shown_point(point[0], point[1]).unwrap();
    let on = view.area_point(edge).unwrap();
    let (sin, cos) = degrees.to_radians().sin_cos();
    let at = |by: f64| [on[0] + by * sin, on[1] + by * cos];
    hand.moved(at(-40.0));
    hand.click(at(-40.0));
    hand.moved(at(4.0));
    let (_, to) = band_points(&hand);
    let to = to.expect("the following line");
    let to = hand.bench.view().shown_point(to[0], to[1]).unwrap();
    let across = (to[0] - edge[0]) * sin + (to[1] - edge[1]) * cos;
    assert!(across.abs() <= 0.01, "the turned edge: {across} pt off");
}

/// The Hand over `letters_pdf()` drawn by the engine at 300 ppi, the gauge not yet picked; the list
/// of its page as `Letters::new` reads it.
fn letters_hand(name: &str) -> (Hand, Letters) {
    let hand = Hand::engine_on(name, 1.0, ("letters.pdf", &letters_pdf()));
    let document = ifpdf_view_document::Document::open(letters_pdf()).expect("letters_pdf opens");
    let letters = Letters::new(&document, 1, &LayerChoice::Document, &Cancel::new());
    (hand, letters.expect("a list"))
}

/// The point of a run's box `s` along it and `t` across it, as fractions of its sides.
fn in_run(run: &LetterRun, s: f64, t: f64) -> [f64; 2] {
    let [a, b, _, d] = run.corners;
    [0, 1].map(|k| a[k] + s * (b[k] - a[k]) + t * (d[k] - a[k]))
}

impl Hand {
    /// The surface point of a point of default user space.
    fn surface(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let view = self.bench.view();
        view.area_point(view.shown_point(x, y).expect("the boxes"))
            .expect("a page")
    }

    fn popup(&self) -> Option<Popup> {
        (self.tool).popup(&ToolView::new(&self.bench.session, self.bench.window))
    }

    /// The Letters jobs of the window in flight.
    fn reading(&self) -> usize {
        let running = self.bench.session.running.iter();
        running.filter(|job| job.kind == Kind::Letters).count()
    }
}

/// A row of a letter's box: its message's id and arguments.
type LetterRow = (String, Vec<(&'static str, String)>);

/// The one row of a letter's box.
#[track_caller]
fn letter_row(popup: &Popup) -> LetterRow {
    let mut rows = letter_rows(popup);
    assert_eq!(rows.len(), 1, "one row: {rows:?}");
    rows.remove(0)
}

/// The rows of a letter's box.
fn letter_rows(popup: &Popup) -> Vec<LetterRow> {
    let Content::List(rows) = &popup.rows else {
        panic!("a list: {:?}", popup.rows)
    };
    let one = |row: &Content| {
        let Content::Row { items, .. } = row else {
            panic!("a row: {row:?}")
        };
        let [Content::Label(Text::Message { key, args })] = items.as_slice() else {
            panic!("one message: {items:?}")
        };
        (key.id.clone(), args.clone())
    };
    rows.iter().map(one).collect()
}

/// The box `corners` on the surface: left, top, right, bottom.
fn surface_box(hand: &Hand, corners: [[f64; 2]; 4]) -> [f64; 4] {
    let points = corners.map(|corner| hand.surface(corner));
    let fold = |pick: fn(f64, f64) -> f64, k: usize| {
        (points.iter().map(|p| p[k])).fold(points[0][k], pick)
    };
    [
        fold(f64::min, 0),
        fold(f64::min, 1),
        fold(f64::max, 0),
        fold(f64::max, 1),
    ]
}

#[track_caller]
fn same_box(a: [f64; 4], b: [f64; 4]) {
    assert!(
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6),
        "{a:?} against {b:?}"
    );
}

/// the box over live text, through the engine over `letters_pdf()` at
/// 300 ppi, after polls until the list is held.
#[test]
fn type_size_under_the_pointer() {
    let began = std::time::Instant::now();
    let (mut h, letters) = letters_hand("146-t-l3");
    h.bench.run("tool.pick", json!({ "id": GAUGE }));
    h.bench.drain(&h.stub);
    let kind = letters.runs[0];
    let over = in_run(&kind, 0.4, 0.5);
    let loose = (
        "gauge-letter-loose".to_string(),
        vec![
            ("font", "Helvetica".to_string()),
            ("size", "8.00".to_string()),
        ],
    );
    h.moved(h.surface(over));
    let shown = h.popup().expect("a box over \"Type\"");
    assert_eq!(letter_row(&shown), loose);
    let target = surface_box(&h, kind.corners);
    same_box(shown.target, target);
    assert_eq!(shown.clear, vec![shown.target]);
    // "hidden" (mode 3) over its square: none.
    h.moved(h.surface([140.0, 114.0]));
    assert_eq!(h.popup(), None, "over \"hidden\"");

    // Simulate Seamless Print: the copy to the right reads as the home page, its box over it.
    h.run("repeat.on", json!({ "on": true }));
    let step = h.bench.view().repetition().expect("a repeat").step;
    h.moved(h.surface(over));
    let home = h.popup().expect("a box at home").target;
    let [x, y] = h.surface(over);
    let scale = h.bench.view().scale;
    h.moved([x + step[0] * scale, y]);
    let copy = h.popup().expect("a box over the copy");
    assert_eq!(letter_row(&copy), loose);
    same_box(
        copy.target,
        [
            home[0] + step[0] * scale,
            home[1],
            home[2] + step[0] * scale,
            home[3],
        ],
    );
    h.run("repeat.on", json!({ "on": false }));

    // The first line put, the second following: none; ended by Escape, the box again.
    h.click(h.surface([100.0, 100.0]));
    h.moved(h.surface(over));
    assert_eq!(h.popup(), None, "the second line follows");
    h.escape();
    h.moved(h.surface(over));
    assert!(h.popup().is_some(), "nothing in progress");
    // A set size in effect and nothing held: its band and label hang on the pointer, none; once
    // put, the box.
    h.run("gauge.show", json!({ "size": 1.2 }));
    h.moved(h.surface(over));
    assert_eq!(h.popup(), None, "a band hangs");
    h.click(h.surface(over));
    h.moved(h.surface(over));
    assert_eq!(letter_row(&h.popup().expect("a band put")), loose);



    let mut h = Hand::engine_on("gauge-heights", 1.0, ("heights.pdf", &heights_pdf()));
    h.bench.run("tool.pick", json!({ "id": GAUGE }));
    h.bench.drain(&h.stub);
    let units = [("mm", ["1.76", "2.47"]), ("in", ["0.069", "0.097"])];
    for (unit, [x, capital]) in units {
        h.run("view.units", json!({ "unit": unit }));
        let row = |id: &str, d: &str| (format!("{id}-{unit}"), vec![("d", d.to_string())]);
        let (x, capital) = (row("gauge-x-height", x), row("gauge-cap-height", capital));
        for ([left, baseline], font, heights) in [
            (HEIGHTS_BOTH, "Both", vec![x.clone(), capital]),
            (HEIGHTS_X, "Small", vec![x]),
        ] {
            h.moved(h.surface([left + 2.0, baseline + 2.0]));
            let rows = letter_rows(&h.popup().expect("a box over the letters"));
            let args = vec![("font", font.to_string()), ("size", "10.00".to_string())];
            assert_eq!(rows[0], ("gauge-letter".to_string(), args));
            assert_eq!(rows[1..], heights, "{font}, {unit}");
        }
    }

    // A fresh window with the snap off: the letters' job starts at a poll; its list, taken out and
    // given to the apply, reports a change. Its font's name cleared: the unnamed font's text, then
    // the message with `$font` empty (deviation 1).
    let (mut h, mut letters) = letters_hand("146-t-l3-snap");
    letters.fonts[letters.runs[0].font].name.clear();
    h.bench.run("gauge.snap", json!({ "on": false }));
    h.bench.run("tool.pick", json!({ "id": GAUGE }));
    h.bench.session.poll(&h.bench.jobs);
    assert_eq!(h.reading(), 1, "the job at a poll, the snap off");
    h.bench
        .session
        .running
        .retain(|job| job.kind != Kind::Letters);
    let generation = h.bench.view().letters.generation;
    let window = h.bench.window;
    let held = h
        .bench
        .session
        .apply_letters(window, generation, Ok(Box::new(letters)));
    assert!(held, "a list held reports a change");
    h.bench.drain(&h.stub);
    h.moved(h.surface(over));
    let unnamed = h.popup().expect("a box over \"Type\", its font unnamed");
    let letter = Text::Message {
        key: TextKey::message("gauge-letter-loose"),
        args: vec![("font", String::new()), ("size", "8.00".to_string())],
    };
    let joined = Text::Join(vec![message("gauge-font-unnamed"), letter]);
    let Content::List(rows) = &unnamed.rows else {
        panic!("a list: {:?}", unnamed.rows)
    };
    let [Content::Row { items, .. }] = rows.as_slice() else {
        panic!("one row: {rows:?}")
    };
    assert_eq!(items, &vec![Content::Label(joined)]);

    // A refusal held for its key: no job again, no box.
    let (mut h, _) = letters_hand("146-t-l3-refused");
    h.bench.run("tool.pick", json!({ "id": GAUGE }));
    h.bench.session.poll(&h.bench.jobs);
    assert_eq!(h.reading(), 1, "the key's job");
    h.bench
        .session
        .running
        .retain(|job| job.kind != Kind::Letters);
    let generation = h.bench.view().letters.generation;
    let refused = Err(JobError::Failed(crate::Error::new("draw.page")));
    let window = h.bench.window;
    h.bench.session.apply_letters(window, generation, refused);
    for _ in 0..3 {
        h.bench.session.poll(&h.bench.jobs);
    }
    assert_eq!(h.reading(), 0, "a refusal held: no job again");
    h.bench.drain(&h.stub);
    h.moved(h.surface(over));
    assert_eq!(h.popup(), None, "a refusal: no box");
    eprintln!(
        "the letters under the size gauge took {:?}",
        began.elapsed()
    );
}

/// the type size a band under an inch stands for, the last line of its
/// label: as a capital and as a small x, or what a rule in effect measures; none while the
/// estimate is off.
#[test]
fn type_size_estimate() {
    let (mut hand, _) = Hand::given("gauge-type-size");
    let both = |c: &str, x: &str| Text::Message {
        key: TextKey::message("gauge-type-both"),
        args: vec![("c", c.to_string()), ("x", x.to_string())],
    };
    let x_only = |x: &str| Text::Message {
        key: TextKey::message("gauge-type-x"),
        args: vec![("x", x.to_string())],
    };
    let typed = |hand: &Hand| {
        let last = label(hand).last().cloned();
        last.filter(
            |line| matches!(line, Text::Message { key, .. } if key.id.starts_with("gauge-type-")),
        )
    };
    // A free band of 2.00 mm (2 / 25.4 · 72 = 5.67 pt): with the estimate off no type size;
    // on, 5.67 / 0.716 and 5.67 / 0.519.
    hand.run("gauge.set", set(300.0, 300.0 + 2.0 * MM));
    assert!(!hand.bench.session.gauge_estimate(), "off at first");
    assert_eq!(typed(&hand), None, "the estimate off");
    hand.run("gauge.estimate", json!({ "on": true }));
    assert_eq!(label(&hand).last(), Some(&both("7.9", "10.9")));
    // With ± 0.05 at each line: the line after the ±'s, of the size, not of size ± near.
    let mut near = set(300.0, 300.0 + 2.0 * MM);
    near["from_near"] = json!(0.05);
    near["to_near"] = json!(0.05);
    hand.run("gauge.set", near);
    let lines = label(&hand);
    assert!(
        matches!(&lines[0], Text::Message { key, .. } if key.id.starts_with("gauge-height-near")),
        "{lines:?}"
    );
    assert_eq!(lines.last(), Some(&both("7.9", "10.9")));
    // An inch and more: none.
    hand.run("gauge.set", set(300.0, 300.0 + 25.4 * MM));
    assert_eq!(typed(&hand), None, "25.4 mm");
    hand.run("gauge.set", set(300.0, 300.0 + 25.3 * MM));
    assert!(typed(&hand).is_some(), "25.3 mm");
    // A given size: the x alone (2 mm, 5.67 pt / 0.519); a capital or a small o (1/16 inch, 4.5 pt);
    // a mark, none.
    let p = hand.place(200.0, 300.0);
    hand.run("gauge.show", json!({ "rule": SMALL }));
    hand.click(p);
    assert_eq!(label(&hand).last(), Some(&x_only("10.9")));
    hand.run("gauge.show", json!({ "rule": INCH }));
    hand.click(p);
    assert_eq!(label(&hand).last(), Some(&both("6.3", "8.7")));
    hand.run("gauge.show", json!({ "rule": MARK }));
    hand.click(p);
    assert_eq!(typed(&hand), None, "a mark");
}

/// `gauge.reset` puts the gauge's options back to a fresh install's values:
/// color, Fading, snap and estimate for the application, out of the stored form; the direction and
/// the size of its own window alone, a held band as Height and Free in the bar leave it. The
/// kept sizes, the region and the deeper zoom stay; where all is at its default, nothing changes.
#[test]
fn the_gauge_reset() {
    let mut hand = Hand::new("gauge-reset");
    let second = hand.bench.session.open_window();
    for (id, settings) in [
        ("gauge.keep", json!({ "size": 2, "name": "Cap" })),
        ("gauge.snap", json!({ "on": false })),
        ("gauge.estimate", json!({ "on": true })),
        ("gauge.color", json!({ "color": "red" })),
        ("gauge.fading", json!({ "percent": 80 })),
        ("gauge.show", json!({ "angle": 24 })),
        ("tool.deeper", json!({ "tool": GAUGE, "on": true })),
        ("gauge.set", set(300.0, 310.0)),
    ] {
        hand.run(id, settings);
    }
    hand.bench
        .run_in(second, "gauge.show", json!({ "angle": 90 }));
    let sizes = hand.bench.session.gauge_sizes().to_vec();
    let deeper = (hand.bench.session.start_arrangement().deeper_tools).clone();
    assert_eq!(deeper, [GAUGE], "the gauge's deeper zoom on");
    let before = gauge(&hand.bench);
    assert!(before.held.is_some() && before.size.is_some(), "{before:?}");
    hand.run("gauge.reset", json!({}));
    let state = gauge(&hand.bench);
    assert_eq!(
        (state.angle, state.size, state.rule, state.held),
        (Some(0.0), None, None, None)
    );
    assert!(state.epoch > before.epoch, "one in progress ends");
    assert_eq!(
        gauge_in(&hand.bench.session, second).angle,
        Some(90.0),
        "another window keeps its own"
    );
    let session = &hand.bench.session;
    let options = (
        session.gauge_color().name(),
        session.gauge_fading(),
        session.gauge_snap(),
        session.gauge_estimate(),
    );
    assert_eq!(options, ("blue".to_string(), 50, true, false));
    assert_eq!(session.gauge_sizes(), sizes, "the kept sizes stay");
    assert_eq!(session.start_arrangement().deeper_tools, deeper);
    let stored: Value = serde_json::from_str(&session.start_arrangement().to_json()).unwrap();
    // The gauge's entry of `extension_settings`, its keys named as they were.
    let entry = &stored["extension_settings"][GAUGE];
    let stored = |key: &str| entry.get(&key["gauge_".len()..]);
    for key in [
        "gauge_color",
        "gauge_fading",
        "gauge_snap",
        "gauge_estimate",
    ] {
        assert!(stored(key).is_none(), "{key} stored");
    }
    assert!(stored("gauge_sizes").is_some(), "gauge_sizes not stored");

    // Free at 24° with a band held: turned to level about its middle, its size kept.
    let mut at = set(300.0, 310.0);
    at["angle"] = json!(24.0);
    at["next"] = json!(true);
    hand.run("gauge.set", at);
    let device = hand.bench.view().device().unwrap();
    let middle = |band: &Band| {
        let [a, b] =
            [band.from, band.to].map(|line| crate::view::apply(device, [line.at.x, line.at.y]));
        [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
    };
    let band = hand.held();
    assert_eq!(gauge(&hand.bench).angle, Some(24.0), "{band:?}");
    hand.run("gauge.reset", json!({}));
    let state = gauge(&hand.bench);
    let turned = state.held.expect("turned, not dropped");
    assert_eq!(turned.angle, 0.0);
    let [was, now] = [&band, &turned].map(|band| gauged(device, band).size);
    assert!((now - was).abs() < 1e-9, "{was} {now}");
    let [m, n] = [middle(&band), middle(&turned)];
    assert!(
        (m[0] - n[0]).abs() < 1e-9 && (m[1] - n[1]).abs() < 1e-9,
        "about its middle"
    );
    hand.run("gauge.reset", json!({}));
    assert_eq!(
        gauge(&hand.bench),
        state,
        "all at its default: nothing changes"
    );
}

/// A menu's rows in English, a check as "✓ " or "□ " before its label, a separator as "-", a
/// submenu's label with " ▸" and its rows after it, each with "  " before it.
fn menu_rows(entries: &[MenuEntry]) -> Vec<String> {
    let mut r = crate::Registrar::new();
    r.add(&crate::ViewExtension).unwrap();
    let english = |text: &Text| {
        let line = Content::Label(text.clone());
        crate::panels::lines(r.text_tables(), &line).concat()
    };
    let mut rows = Vec::new();
    for entry in entries {
        match entry {
            MenuEntry::Run { label, checked, .. } => {
                let check = match checked {
                    Some(true) => "✓ ",
                    Some(false) => "□ ",
                    None => "",
                };
                rows.push(format!("{check}{}", english(label)));
            }
            MenuEntry::Submenu { label, entries } => {
                rows.push(format!("{} ▸", english(label)));
                rows.extend(menu_rows(entries).iter().map(|row| format!("  {row}")));
            }
            MenuEntry::Separator => rows.push("-".to_string()),
        }
    }
    rows
}

/// What the bar's star runs; `None` where it does not stand.
fn save_run(bench: &Bench) -> Option<Invocation> {
    let cx = ToolView::new(&bench.session, bench.window);
    let bar = gauge_tool(bench).options(&cx)?;
    items(&bar).into_iter().find_map(|item| match item {
        Content::Press { run, .. } if run.id == "gauge.keep" => Some(run.clone()),
        _ => None,
    })
}

/// a right click on the held band
/// opens the gauge's menu, the band and the epoch unchanged; Save in it where the bar's star stands
/// and running the same; the switches checked as they are; no color and no Fading in it. The
/// bar's last needed item is the look line of the gauge's color and its Fading in effect.
/// A right drag still moves the band, and a right click off it is the surface's.
#[test]
fn the_bands_menu() {
    let mut hand = Hand::new("gauge-menu");
    let band = json!({ "page": 1, "from_x": 50, "from_y": 50, "to_x": 50, "to_y": 170 });
    hand.run("gauge.set", band);
    let (held, epoch) = (hand.held(), gauge(&hand.bench).epoch);
    let view = hand.bench.view();
    let surface = |x: f64, y: f64| view.area_point(view.shown_point(x, y).unwrap()).unwrap();
    let (middle, to) = (surface(50.0, 110.0), surface(50.0, 170.0));
    let from = surface(50.0, 50.0);
    let [wide, _] = view.page_size().expect("the boxes");
    let page = [0.0, wide].map(|x| view.area_point([x, 0.0]).unwrap()[0]);
    let off = [to[0], to[1] + 50.0 * (to[1] - middle[1]).signum()];
    let menu = |hand: &mut Hand, by: f64| {
        let at = [middle[0] + by, middle[1]];
        match hand.drag(RIGHT, middle, at, false) {
            Reply::Menu(entries) => entries,
            other => panic!("a menu, not {other:?}"),
        }
    };
    let entries = menu(&mut hand, 2.0);
    let meant = [
        "Save 42.33 mm",
        "-",
        "✓ Snap to Edges",
        "□ Type Size Estimate",
        "-",
        "Reset Size Gauge",
    ];
    assert_eq!(menu_rows(&entries), meant);
    // the menu key's are the same, at the band's box, the page wide; none with nothing held.
    let asked = |hand: &Hand| {
        hand.tool
            .menu(&ToolView::new(&hand.bench.session, hand.bench.window))
    };
    let of = asked(&hand).map(|menu| {
        assert_eq!(menu.entries, entries);
        menu.of
    });
    let meant = [page[0], from[1].min(to[1]), page[1], from[1].max(to[1])];
    let near = |of: [f64; 4]| of.iter().zip(meant).all(|(a, b)| (a - b).abs() < 1e-6);
    assert!(of.is_some_and(near), "{of:?}, not {meant:?}");
    let save = match &entries[0] {
        MenuEntry::Run { run, .. } => Some(run.clone()),
        _ => None,
    };
    assert_eq!(
        save,
        save_run(&hand.bench),
        "Save runs what the bar's star runs"
    );
    assert_eq!((hand.held(), gauge(&hand.bench).epoch), (held, epoch));

    // the bar's last needed item, the gauge's own color and Fading, by its own
    // commands.
    hand.run("gauge.fading", json!({ "percent": 40 }));
    let cx = ToolView::new(&hand.bench.session, hand.bench.window);
    let Some(Content::Bar { needed, .. }) = gauge_tool(&hand.bench).options(&cx) else {
        panic!("the bar");
    };
    let color = hand.bench.session.gauge_color();
    let look = look_line((color, GAUGE_COLOR), (40, GAUGE_FADING));
    assert_eq!(needed.last(), Some(&look), "the look line last");

    // Kept: no Save, and no separator left first; the bar shows the name's field.
    hand.run("gauge.keep", json!({}));
    let rows = menu_rows(&menu(&mut hand, 2.0));
    assert_eq!(rows.first().map(String::as_str), Some("✓ Snap to Edges"));
    assert!(!rows.iter().any(|row| row.starts_with("Save")), "{rows:?}");
    let cx = ToolView::new(&hand.bench.session, hand.bench.window);
    let bar = gauge_tool(&hand.bench).options(&cx).expect("the bar");
    let name = items(&bar).into_iter().any(
        |item| matches!(item, Content::Entry { label, .. } if *label == message("gauge-name")),
    );
    assert!(name, "the name's field");

    // A right drag moves the band, with no menu; a right click off it is the surface's.
    let at = [middle[0], middle[1] + 5.0];
    let drag = hand.drag(RIGHT, middle, at, false);
    assert!(
        matches!(&drag, Reply::Run(run) if run.id == "gauge.set"),
        "{drag:?}"
    );
    assert_ne!(hand.held(), held, "the band moved");
    let reply = hand.send(PointerKind::Down, RIGHT, off, false);
    assert_eq!(reply, Reply::Ignored);
    hand.run("gauge.clear", json!({}));
    assert_eq!(asked(&hand), None, "nothing held");
}

/// the direction's button shows and switches the direction
/// in effect, on at Height and at Width, Height and off at any other angle; the angle's button is
/// on there and empties the field of degrees in every state.
#[test]
fn the_direction_buttons() {
    let mut hand = Hand::new("gauge-direction");
    let buttons = |hand: &Hand| {
        let cx = ToolView::new(&hand.bench.session, hand.bench.window);
        let bar = gauge_tool(&hand.bench).options(&cx).expect("the bar");
        let Content::Bar { needed, .. } = bar else {
            panic!("a bar");
        };
        let press = |item: &Content| match item {
            Content::Press { icon, run, on, .. } => (*icon, run.clone(), *on),
            other => panic!("a button, not {other:?}"),
        };
        (press(&needed[0]), press(&needed[1]))
    };
    let show = |settings: Value| Invocation {
        id: "gauge.show".to_string(),
        settings,
    };
    let take = show(json!({ "take": true }));
    let states = [
        (json!({ "angle": 0.0 }), GAUGE_ICON, 90.0, true),
        (json!({ "angle": 90.0 }), WIDTH_ICON, 0.0, true),
        (json!({ "angle": 24.0 }), GAUGE_ICON, 0.0, false),
        (json!({ "take": true }), GAUGE_ICON, 0.0, false),
    ];
    for (settings, icon, to, on) in states {
        hand.run("gauge.show", settings.clone());
        let (direction, angle) = buttons(&hand);
        let meant = (icon, show(json!({ "angle": to })), on);
        assert_eq!(direction, meant, "the direction at {settings}");
        assert_eq!(
            angle,
            (ANGLE_ICON, take.clone(), !on),
            "the angle at {settings}"
        );
    }
}





#[test]
fn gauge_settings_from_before() {
    let stub = Stub::inks();
    let folder = Folder::new("gauge-from-before");
    let size = json!({ "name": "Cap", "mm": 1.5, "upright": true });
    let old_keys = [
        ("gauge_sizes", json!([size])),
        ("gauge_color", json!("red")),
        ("gauge_fading", json!(30)),
        ("gauge_snap", json!(false)),
        ("gauge_estimate", json!(true)),
        ("gauge_region", json!("us")),
    ];
    let mut form: Value = serde_json::from_str(&Arrangement::defaults(&[]).to_json()).unwrap();
    for (key, value) in &old_keys {
        form[*key] = value.clone();
    }
    let old = Arrangement::from_json(&form.to_string()).expect("the old form");
    let mut bench = Bench::new(stub.clone(), 2);
    // The application's order: the extensions registered, then the store read.
    (bench.registrar.give_points(&mut bench.session)).expect("the points");
    bench.session.set_start_arrangement(old.merge(&[]));
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    bench.drain(&stub);
    bench.run("tool.pick", json!({ "id": GAUGE }));
    bench.drain(&stub);
    let tool = gauge_tool(&bench);
    let mut hand = Hand {
        bench,
        stub,
        folder,
        tool,
    };

    // Shown: the band in the old color and Fading; the old sizes, catch and estimate.
    hand.run("gauge.set", set(500.0, 520.0));
    let look = hand.marks().into_iter().find_map(|mark| match mark.shape {
        Shape::Band { fading, .. } => Some((mark.style, fading)),
        _ => None,
    });
    assert_eq!(look, Some((Style::Color(MarkColor::READY[0].rgb()), 30)));
    let session = &hand.bench.session;
    let shown = (
        kept(session, hand.bench.window),
        session.gauge_snap(),
        session.gauge_estimate(),
    );
    let cap = ("Cap".to_string(), "1.5000".to_string(), true);
    assert_eq!(shown, (vec![cap], false, true));

    // Saved: a change goes to the entry alone.
    hand.run("gauge.fading", json!({ "percent": 40 }));
    let text = hand.bench.session.start_arrangement().to_json();
    let saved: Value = serde_json::from_str(&text).unwrap();
    for (key, _) in &old_keys {
        assert!(saved.get(key).is_none(), "{key}: never written again");
    }
    let entry = json!({
        "sizes": [size],
        "color": "red",
        "fading": 40,
        "snap": false,
        "estimate": true,
    });
    assert_eq!(saved["extension_settings"][GAUGE], entry);
    let entries = saved["extension_settings"].as_object().unwrap();
    assert!(entries.keys().all(|id| id == GAUGE), "{entries:?}");
}

/// A page of shows that differ by their inks, each of its own size in Helvetica, default user
/// space: 10 pt in the spot Red at (5, 85); 11 pt filled Red and stroked Green at (5, 70); 12 pt in
/// `All` at (5, 55); 13 pt stroked Red and filled by an uncolored pattern with no color of its
/// own, whose inks the engine does not know, at (5, 40); 9 pt in Green at (5, 20) under 8 pt in
/// Red.
fn letter_inks_pdf() -> Vec<u8> {
    let spaces = [("R", "Red"), ("G", "Green"), ("A", "All")]
        .map(|(key, name)| format!("/{key} {}", separation(name, [0.0, 1.0, 1.0, 0.0])))
        .join(" ");
    let resources = format!(
        "/Resources << /Font << /F1 5 0 R >> /ColorSpace << {spaces} >> /Pattern << /U 6 0 R >> >>"
    );
    let content = "/R cs 1 scn BT /F1 10 Tf 5 85 Td (first) Tj ET\n\
        /G CS 1 SCN BT 2 Tr /F1 11 Tf 5 70 Td (both) Tj ET\n\
        /A cs 1 scn BT 0 Tr /F1 12 Tf 5 55 Td (all) Tj ET\n\
        /R CS 1 SCN /Pattern cs /U scn BT 2 Tr /F1 13 Tf 5 40 Td (unknown) Tj ET\n\
        /G cs 1 scn BT 0 Tr /F1 9 Tf 5 20 Td (under) Tj ET\n\
        /R cs 1 scn BT /F1 8 Tf 5 20 Td (over) Tj ET\n";
    let font = "/Type /Font /Subtype /Type1 /BaseFont /Helvetica";
    let pattern = "/PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 2 2] /XStep 2 /YStep 2 \
        /Resources << >>";
    page_pdf(
        "",
        &resources,
        content,
        &[(font, None), (pattern, Some(b"0 0 1 1 re f"))],
    )
}

impl Hand {
    /// The size the type-size box reads over the show of [`letter_inks_pdf`] on the baseline `y`.
    fn size_read(&self, y: f64) -> Option<f64> {
        let at = (self.bench.view().shown_point(7.0, y + 2.0)).expect("the boxes");
        let found = self.bench.session.gauge_letter(self.bench.window, at);
        found.map(|(run, ..)| run.size.round())
    }

    fn eye(&mut self, ink: &str, on: bool) {
        self.bench
            .run("ink.visible", json!({ "ink": ink, "on": on }));
    }
}

/// the type-size box passes over a show whose inks are all switched off in the window.
#[test]
fn type_size_follows_the_inks_shown() {
    let bytes = letter_inks_pdf();
    let mut h = Hand::engine_on("gauge-letter-inks", 1.0, ("letter-inks.pdf", &bytes));
    h.bench.run("tool.pick", json!({ "id": GAUGE }));
    h.bench.drain(&h.stub);
    let [first, both, all, unknown, under] = [85.0, 70.0, 55.0, 40.0, 20.0];

    // One spot ink: passed over while it is off, found once on again.
    assert_eq!(h.size_read(first), Some(10.0));
    assert_eq!(h.size_read(under), Some(8.0), "the later of the two");
    h.eye("Red", false);
    assert_eq!(h.size_read(first), None, "its ink off");
    assert_eq!(
        h.size_read(under),
        Some(9.0),
        "the shown one under the hidden"
    );
    assert_eq!(h.size_read(both), Some(11.0), "the stroke's ink shown");
    assert_eq!(h.size_read(all), Some(12.0));
    h.eye("Red", true);
    assert_eq!(h.size_read(first), Some(10.0), "shown again");

    // One ink alone by a right click.
    h.bench.run("ink.alone", json!({ "ink": "Green" }));
    assert_eq!(h.size_read(first), None, "Green alone");
    assert_eq!(h.size_read(both), Some(11.0));
    assert_eq!(h.size_read(all), Some(12.0));
    h.bench.run("ink.all", json!({}));

    // Every ink off: `All` has no plate left; a show whose inks are not all known is read.
    let names: Vec<String> = (h.bench.view().inks.list().iter())
        .map(|ink| ink.name.clone())
        .collect();
    assert!(names.len() > 2, "{names:?}");
    for name in &names {
        h.eye(name, false);
    }
    assert_eq!(h.size_read(all), None, "`All` with every ink off");
    assert_eq!(h.size_read(both), None, "both its inks off");
    assert_eq!(h.size_read(unknown), Some(13.0), "inks not known");

    // DeviceCMYK: black text counts by Black alone, its plates at 0 % not; white by all four.
    let bytes = page_pdf(
        "",
        "/Resources << /Font << /F1 5 0 R >> >>",
        "0 0 0 1 k BT /F1 10 Tf 5 85 Td (black) Tj ET\n\
         0 0 0 0 k BT /F1 11 Tf 5 70 Td (white) Tj ET\n",
        &[("/Type /Font /Subtype /Type1 /BaseFont /Helvetica", None)],
    );
    let mut h = Hand::engine_on("gauge-letter-black", 1.0, ("letter-black.pdf", &bytes));
    h.bench.run("tool.pick", json!({ "id": GAUGE }));
    h.bench.drain(&h.stub);
    assert_eq!(h.size_read(first), Some(10.0));
    h.eye("Black", false);
    assert_eq!(h.size_read(first), None, "black text, Black off");
    assert_eq!(h.size_read(both), Some(11.0), "white text");

    // Gray under an RGB page group is converted to the four process inks: read with Black off,
    // passed over with all four off.
    let bytes = page_pdf(
        "",
        "/Group << /S /Transparency /CS /DeviceRGB >> /Resources << /Font << /F1 5 0 R >> >>",
        "0 g BT /F1 10 Tf 5 85 Td (gray) Tj ET\n",
        &[("/Type /Font /Subtype /Type1 /BaseFont /Helvetica", None)],
    );
    let mut h = Hand::engine_on("gauge-letter-group", 1.0, ("letter-group.pdf", &bytes));
    h.bench.run("tool.pick", json!({ "id": GAUGE }));
    h.bench.drain(&h.stub);
    h.eye("Black", false);
    assert_eq!(h.size_read(first), Some(10.0), "on the other plates");
    for name in ["Cyan", "Magenta", "Yellow"] {
        h.eye(name, false);
    }
    assert_eq!(h.size_read(first), None, "all four off");
}



#[test]
fn the_gauge_passes_over_what_is_hidden() {
    let bytes = drawn::covered_page();
    let mut h = Hand::engine_on("gauge-hidden", 1.0, ("covered.pdf", &bytes));
    h.bench.run("tool.pick", json!({ "id": GAUGE }));
    h.bench.drain(&h.stub);
    let (word, mut side) = (h.surface([117.0, 45.0]), h.surface([50.0, 80.5]));
    side[1] -= 3.0;
    let reads = |h: &mut Hand| {
        h.moved(word);
        let font = h.popup().map(|popup| letter_row(&popup).1[0].1.clone());
        h.moved(side);
        (font, caught_line(h).1.is_some())
    };
    assert_eq!(reads(&mut h), (None, true));

    let window = h.bench.window;
    let id = h.bench.view().document().expect("a document");
    let names = drawn::paint_names(&h.bench.session.documents[&id].document, 1);
    let [_, rectangle, _, cover] = names.as_slice() else {
        panic!("four objects: {names:?}")
    };
    let hidden: ifpdf_view_drawing::PaintNames =
        [rectangle, cover].map(Clone::clone).into_iter().collect();
    let set = Some((hidden.clone(), ifpdf_view_extension::Native::new(hidden)));
    (h.bench.session).leave_out(window, "tests", id.0, 1, set);
    h.bench.drain(&h.stub);
    assert_eq!(reads(&mut h), (Some("Helvetica".to_string()), false));
}
