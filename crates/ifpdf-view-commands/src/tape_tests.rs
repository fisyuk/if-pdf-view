




use std::sync::Arc;

use ifpdf_view_document::testing::{
    SNAPS_CREASE, SNAPS_INSET, SNAPS_PAGE, SNAPS_UPRIGHT, inks_pdf, snaps_pdf,
};
use ifpdf_view_drawing::{EngineRender, PageBoxes};
use serde_json::{Value, json};

use super::breaks::settle;
use super::{Bench, Folder, STUB_BOXES, Stub};
use crate::extension::{
    Aim, Button, Content, KeyEvent, Mark, Overlay, PagePoint, PointerEvent, PointerKind,
    PointerShape, Reply, Shape, Space, SurfacePoint, Text, Tool, ToolContext, ToolView,
};
use crate::keys::{Key, Mods};
use crate::tape::{TAPE, measure};
use crate::units::{Units, length};
use ifpdf_view_extension::{self as wire, SnapKind};

/// The stub's page: A4, user y up, `device` [1, 0, 0, −1, 0, 842].
const SIZE: [f64; 2] = [595.0, 842.0];

fn shown([x, y]: [f64; 2]) -> [f64; 2] {
    let d = STUB_BOXES.device;
    [d[0] * x + d[2] * y + d[4], d[1] * x + d[3] * y + d[5]]
}

/// A shown point clamped to the page, then through `device`⁻¹ (the stub's is its own inverse).
fn user([x, y]: [f64; 2]) -> PagePoint {
    let [x, y] = shown([x.clamp(0.0, SIZE[0]), y.clamp(0.0, SIZE[1])]);
    PagePoint { page: 1, x, y }
}

fn open_bench(stub: &Arc<Stub>, folder: &Folder) -> Bench {
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    bench.drain(stub);
    in_hand(bench)
}

/// `bench` with its points given, its guests told of the window, and the Tape Measure in hand.
pub(super) fn in_hand(mut bench: Bench) -> Bench {
    let tools = bench.registrar.tools().map(|(_, spec)| spec.id).collect();
    let panels = bench
        .registrar
        .panels()
        .map(|(source, panel)| (source, panel.spec()))
        .collect();
    bench.session.set_points(tools, panels).expect("the points");
    // The guests, which hear of a window's news.
    let registrar = &bench.registrar;
    registrar
        .give_points(&mut bench.session)
        .expect("the points");
    bench.run("tool.pick", json!({ "id": TAPE }));
    bench
}

/// The Tape Measure's tool, made as a window's tool is.
type TapeMeasure = Box<dyn Tool>;

fn tool_of(bench: &Bench) -> TapeMeasure {
    bench.registrar.make_tool(TAPE).expect("the Tape Measure")
}

/// A held line, its ends in the default user space of one page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TapeLine {
    pub from: PagePoint,
    pub to: PagePoint,
}

/// A window's tape as the guest shows it: the held line and the label's three flags.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct TapeState {
    pub held: Option<TapeLine>,
    sizes: bool,
    ends: bool,
    clockwise: bool,
}

/// The window's tape by the guest's own requests, the Tape Measure taken as in hand: the held line
/// is the line its overlay draws with no line in progress, the flags its options' toggles.
pub(super) fn state(bench: &Bench) -> TapeState {
    let hosted = (bench.registrar.guests().iter())
        .find(|hosted| hosted.id() == TAPE)
        .expect("the tape's guest");
    let window = bench.window.0;
    let ask = |request| hosted.ask_as(&bench.session, TAPE, request);
    let tool = TAPE.to_string();
    let marks = match ask(wire::Request::Overlay {
        window,
        tool: tool.clone(),
    }) {
        Ok(wire::Response::Marks(marks)) => marks,
        other => panic!("{other:?}"),
    };
    let held = marks
        .iter()
        .find_map(|mark| match (mark.space, &mark.shape) {
            (wire::Space::Page(page), wire::Shape::Line([ax, ay], [bx, by])) => Some(TapeLine {
                from: PagePoint {
                    page,
                    x: *ax,
                    y: *ay,
                },
                to: PagePoint {
                    page,
                    x: *bx,
                    y: *by,
                },
            }),
            _ => None,
        });
    let items = match ask(wire::Request::Options { window, tool }) {
        Ok(wire::Response::Content(Some(wire::Content::Bar { needed, .. }))) => needed,
        other => panic!("{other:?}"),
    };
    let on = |i: usize| matches!(items[i], wire::Content::Toggle { on: true, .. });
    TapeState {
        held,
        sizes: on(1),
        ends: on(2),
        clockwise: on(3),
    }
}

fn set(from: [f64; 2], to: [f64; 2]) -> Value {
    json!({ "page": 1, "from_x": from[0], "from_y": from[1], "to_x": to[0], "to_y": to[1] })
}

fn english(texts: &[Text]) -> Vec<String> {
    let mut r = crate::Registrar::new();
    r.add(&crate::ViewExtension).unwrap();
    let content = Content::List(texts.iter().cloned().map(Content::Label).collect());
    crate::panels::lines(r.text_tables(), &content)
        .iter()
        .map(|line| line.trim().to_string())
        .collect()
}

fn overlay(bench: &Bench, tool: &TapeMeasure) -> Vec<Mark> {
    let mut out = Overlay::default();
    tool.overlay(&ToolView::new(&bench.session, bench.window), &mut out);
    out.marks
}

/// The overlay's label: its anchor, its start and its English lines.
fn label(marks: &[Mark]) -> Option<([f64; 2], [f64; 2], Vec<String>)> {
    marks.iter().find_map(|mark| match &mark.shape {
        Shape::Label { at, from, lines } => Some((*at, *from, english(lines))),
        _ => None,
    })
}

pub(super) fn lines(bench: &Bench) -> Vec<String> {
    label(&overlay(bench, &tool_of(bench)))
        .map(|(_, _, lines)| lines)
        .unwrap_or_default()
}

/// the commands, their readings and the line's lifetime.
#[test]
fn the_tape_commands() {
    let stub = Stub::inks();
    let folder = Folder::new("tape-commands");
    let mut bench = open_bench(&stub, &folder);
    let (from, to) = ([100.0, 700.0], [300.0, 500.0]);
    let out = bench.try_run("tape.set", set(from, to)).expect("tape.set");
    let (a, b) = (shown(from), shown(to));
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let distance = dx.hypot(dy);
    let angle = (-dy).atan2(dx).to_degrees();
    let expected = [
        ("distance", distance),
        ("angle", angle),
        ("width", dx.abs()),
        ("height", dy.abs()),
    ];
    for (name, value) in expected {
        let got = out[name].as_f64().expect(name);
        assert!((got - value).abs() < 1e-9, "{name}: {got} against {value}");
    }
    for (name, [x, y]) in [("from", a), ("to", b)] {
        assert!((out[name][0].as_f64().unwrap() - x).abs() < 1e-9, "{out}");
        assert!((out[name][1].as_f64().unwrap() - y).abs() < 1e-9, "{out}");
    }
    let point = |[x, y]: [f64; 2]| PagePoint { page: 1, x, y };
    let line = TapeLine {
        from: point(from),
        to: point(to),
    };
    assert_eq!(state(&bench).held, Some(line));
    let distance_line = |unit: Units| {
        format!(
            "Distance {} {}",
            length(distance, unit),
            if unit == Units::Inches { "in" } else { "mm" }
        )
    };
    assert_eq!(lines(&bench)[0], distance_line(Units::Millimeters));

    // Settings and the view.
    bench.run("view.units", json!({ "unit": "in" }));
    assert_eq!(lines(&bench)[0], distance_line(Units::Inches));
    bench.run("view.units", json!({ "unit": "mm" }));
    assert_eq!(lines(&bench).len(), 2);
    bench.run("tape.show", json!({ "sizes": true }));
    assert_eq!(lines(&bench).len(), 3);
    bench.run("tape.show", json!({ "ends": true }));
    assert_eq!(lines(&bench).len(), 5);
    let shown = format!("{angle:.2}").replace('-', "−");
    assert_eq!(lines(&bench)[1], format!("Angle {shown}°"));
    bench.run("tape.show", json!({ "clockwise": true }));
    assert_eq!(lines(&bench)[1], format!("Angle {:.2}°", -angle));
    let before = lines(&bench);
    bench.run("view.turn.clockwise", json!({}));
    bench.run("view.zoom.in", json!({}));
    assert_eq!(lines(&bench), before, "the view changes no reading");

    // Errors.
    let code = |bench: &mut Bench, settings: Value| bench.try_run("tape.set", settings).err();
    let outside = code(&mut bench, set(from, [SIZE[0] + 1.0, 500.0]));
    assert_eq!(outside.map(|e| e.code), Some("tape.outside"));
    let mut page_2 = set(from, to);
    page_2["page"] = json!(2);
    assert_eq!(
        code(&mut bench, page_2).map(|e| e.code),
        Some("command.settings")
    );

    // Lifetime.
    bench.run("view.page.go", json!({ "page": 2 }));
    assert_eq!(state(&bench).held, None, "a page change");
    bench.run("view.page.go", json!({ "page": 1 }));
    bench.run("tape.set", set(from, to));
    bench.open(&folder.file("again.pdf", &inks_pdf()));
    bench.drain(&stub);
    let tape = state(&bench);
    assert_eq!(tape.held, None, "an opening");
    assert!(tape.sizes && tape.ends && tape.clockwise, "the flags kept");
    bench.run("tape.set", set(from, to));
    bench.run("tool.pick", json!({ "id": "view.hand" }));
    assert_eq!(state(&bench).held, Some(line), "kept under the Hand");
    assert!(overlay(&bench, &tool_of(&bench)).is_empty());
    bench.run("tool.pick", json!({ "id": TAPE }));
    assert_eq!(lines(&bench).len(), 5, "drawn again");

    // No document.
    let mut empty = Bench::new(stub.clone(), 1);
    empty.run("tape.show", json!({ "sizes": true }));
    assert!(state(&empty).sizes);
    let out = empty.try_run("tape.set", set(from, to)).expect("Ok");
    assert_eq!(out, json!({}));
    empty.run("tape.clear", json!({}));
    let expected = TapeState {
        sizes: true,
        ..Default::default()
    };
    assert_eq!(state(&empty), expected);
    the_line_through_the_seam();
}

/// over a repeat of 60 × 40 mm a line goes from an element to the same one of
/// the right neighbor and measures the frame; its ends stay on what is shown, with Shift too, and a
/// line with an end off the page goes with the repeat, one on the page stays. The Size Gauge's band
/// the same: in a copy it is taken, made anew of a kept size there, and goes with the repeat.
fn the_line_through_the_seam() {
    use PointerKind::{Down, Move};
    let mm = |by: f64| by / 25.4 * 72.0;
    let [left, top] = [300.0, 400.0];
    let frame = [left, top, left + mm(60.0), top + mm(40.0)];
    let stub = Stub::known(Stub {
        boxes: PageBoxes {
            trim: super::shown(true, frame),
            ..STUB_BOXES
        },
        ..Arc::into_inner(Stub::inks()).unwrap()
    });
    let folder = Folder::new("tape-seam");
    let mut bench = open_bench(&stub, &folder);
    let y = SIZE[1] - top - 10.0;
    let element = [left + 160.0, y];
    let neighbor = [element[0] + mm(60.0), y];
    assert!(neighbor[0] > SIZE[0], "past the page's edge");
    let line = |bench: &Bench| state(bench).held;
    let refused = |bench: &mut Bench, to: [f64; 2]| {
        let refused = bench.try_run("tape.set", set(element, to));
        assert_eq!(refused.expect_err("off the stage").code, "tape.outside");
    };
    refused(&mut bench, neighbor);
    // A band whose lines stand `size` mm apart about the element of the neighbor.
    let band = |size: f64| {
        let mut lines = set(
            [neighbor[0] - mm(size / 2.0), y],
            [neighbor[0] + mm(size / 2.0), y],
        );
        lines["upright"] = json!(true);
        lines
    };
    let off = bench.try_run("gauge.set", band(4.0));
    assert_eq!(off.expect_err("off the page").code, "gauge.outside");
    bench.run("repeat.on", json!({}));
    bench.drain(&stub);
    let out = bench.try_run("tape.set", set(element, neighbor));
    let distance = out.expect("set")["distance"].as_f64().expect("a length");
    assert!((distance - mm(60.0)).abs() < 1e-9, "{distance}");
    assert_eq!(lines(&bench)[0], "Distance 60.00 mm");
    refused(&mut bench, [left + mm(120.0) + 1.0, y]);
    let mut tool = tool_of(&bench);
    let press = place(&bench, [left - 40.0, top + 10.0]);
    let over = place(&bench, [left + 310.0, top + 14.0]);
    send(&bench, &mut tool, Down, press, true);
    send(&bench, &mut tool, Move, over, true);
    let level = drawn(&bench, &tool);
    let end = PagePoint {
        page: 1,
        x: left + 310.0,
        y,
    };
    assert!(end.x > SIZE[0] && near(level.to, end), "{level:?}");
    escape(&bench, &mut tool, false);

    bench.run("gauge.set", band(4.0));
    bench.run("gauge.keep", json!({ "size": 6.0 }));
    let held = super::gauge::gauge_in(&bench.session, bench.window)
        .held
        .expect("a band");
    for (line, by) in [(held.from, -3.0), (held.to, 3.0)] {
        let off = line.at.x - neighbor[0] - mm(by);
        assert!(off.abs() < 1e-9, "{off} off the place about its middle");
    }

    bench.run("repeat.on", json!({}));
    assert_eq!(line(&bench), None, "an end in a copy");
    assert_eq!(
        super::gauge::gauge_in(&bench.session, bench.window).held,
        None,
        "a band in a copy"
    );
    bench.run("repeat.on", json!({}));
    bench.run("tape.set", set(element, [left + 10.0, y]));
    let on_the_page = line(&bench);
    bench.run("repeat.on", json!({}));
    assert!(on_the_page.is_some() && line(&bench) == on_the_page);
}

/// A pointer event at a surface point, its page point as the shell gives it.
fn send(
    bench: &Bench,
    tool: &mut TapeMeasure,
    kind: PointerKind,
    at: [f64; 2],
    shift: bool,
) -> Reply {
    send_by(bench, tool, Button::Primary, kind, at, shift)
}

/// As [`send`], a press or release of `button`.
fn send_by(
    bench: &Bench,
    tool: &mut TapeMeasure,
    button: Button,
    kind: PointerKind,
    at: [f64; 2],
    shift: bool,
) -> Reply {
    let view = bench.view();
    let button = matches!(kind, PointerKind::Down | PointerKind::Up).then_some(button);
    let e = PointerEvent {
        kind,
        button,
        mods: Mods {
            shift,
            ..Mods::default()
        },
        surface: SurfacePoint { x: at[0], y: at[1] },
        page: view.user_point(at),
    };
    tool.pointer(&mut ToolContext::new(&bench.session, bench.window), &e)
}

fn escape(bench: &Bench, tool: &mut TapeMeasure, shift: bool) -> Reply {
    let e = KeyEvent {
        key: Key::Escape,
        mods: Mods {
            shift,
            ..Mods::default()
        },
        text: String::new(),
    };
    tool.key(&mut ToolContext::new(&bench.session, bench.window), &e)
}

fn ran(reply: &Reply) -> (&str, &Value) {
    match reply {
        Reply::Run(invocation) => (invocation.id.as_str(), &invocation.settings),
        other => panic!("not a run: {other:?}"),
    }
}

/// The ends a `tape.set` run gives.
fn ends(reply: &Reply) -> (PagePoint, PagePoint) {
    let (id, s) = ran(reply);
    assert_eq!(id, "tape.set");
    let page = s["page"].as_u64().unwrap() as usize;
    let get = |k: &str| s[k].as_f64().unwrap();
    (
        PagePoint {
            page,
            x: get("from_x"),
            y: get("from_y"),
        },
        PagePoint {
            page,
            x: get("to_x"),
            y: get("to_y"),
        },
    )
}

/// The surface point a shown point stands at, and the expected end under a surface point.
fn place(bench: &Bench, s: [f64; 2]) -> [f64; 2] {
    bench.view().area_point(s).unwrap()
}

fn under(bench: &Bench, at: [f64; 2]) -> PagePoint {
    user(bench.view().page_point(at).unwrap())
}

fn near(a: PagePoint, b: PagePoint) -> bool {
    a.page == b.page && (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9
}

/// the tool's events.
#[test]
fn the_tapes_events() {
    use PointerKind::{Down, Move, Up};
    let stub = Stub::inks();
    let folder = Folder::new("tape-events");
    let mut bench = open_bench(&stub, &folder);
    let mut tool = tool_of(&bench);
    let p0 = place(&bench, [100.0, 100.0]);
    let p1 = [p0[0] + 20.0, p0[1]];

    // A drag.
    assert_eq!(send(&bench, &mut tool, Down, p0, false), Reply::Handled);
    send(&bench, &mut tool, Move, p1, false);
    let marks = overlay(&bench, &tool);
    let count = |f: &dyn Fn(&Mark) -> bool| marks.iter().filter(|m| f(m)).count();
    assert_eq!(
        count(&|m| matches!(m.shape, Shape::Line(..)) && m.space == Space::Page(1)),
        1
    );
    let squares = count(&|m| {
        m.space == Space::Surface
            && matches!(m.shape, Shape::Rectangle { left, bottom, right, top }
                if (right - left - 7.0).abs() < 1e-9 && (bottom - top).abs() - 7.0 < 1e-9)
    });
    assert_eq!(
        squares, 1,
        "the first end's: the free one is the pointer's cross"
    );
    let (at, _, text) = label(&marks).expect("a label");
    let moved = under(&bench, p1);
    assert!(near(
        PagePoint {
            page: 1,
            x: at[0],
            y: at[1]
        },
        moved
    ));
    assert_eq!(text.len(), 2);
    let up = send(&bench, &mut tool, Up, p1, false);
    let (from, to) = ends(&up);
    assert!(near(from, bench.view().user_point(p0).unwrap()) && near(to, moved));

    // Click, move, zoom, click.
    let first = bench.view().user_point(p0).unwrap();
    send(&bench, &mut tool, Down, p0, false);
    assert_eq!(
        send(&bench, &mut tool, Up, [p0[0] + 1.0, p0[1]], false),
        Reply::Handled
    );
    send(&bench, &mut tool, Move, p1, false);
    let (at, _, _) = label(&overlay(&bench, &tool)).unwrap();
    assert!(near(
        PagePoint {
            page: 1,
            x: at[0],
            y: at[1]
        },
        under(&bench, p1)
    ));
    bench.run("view.zoom.in", json!({}));
    let p2 = [p1[0] + 30.0, p1[1] + 10.0];
    send(&bench, &mut tool, Down, p2, false);
    let (from, _) = ends(&send(&bench, &mut tool, Up, p2, false));
    assert_eq!(from, first, "the first click's page point unchanged");

    // A wheel while following: the Hand's reply, then the end under the pointer's last place.
    send(&bench, &mut tool, Down, p0, false);
    send(&bench, &mut tool, Up, p0, false);
    send(&bench, &mut tool, Move, p1, false);
    let wheel = PointerEvent {
        kind: PointerKind::Wheel {
            dx: 0.0,
            dy: 40.0,
            lines: true,
        },
        button: None,
        mods: Mods::default(),
        surface: SurfacePoint { x: p1[0], y: p1[1] },
        page: None,
    };
    let mut cx = ToolContext::new(&bench.session, bench.window);
    let reply = tool.pointer(&mut cx, &wheel);
    assert_eq!(
        reply,
        crate::viewing::wheel(&cx, &wheel),
        "the Hand's reply"
    );
    let (id, settings) = ran(&reply);
    let (id, settings) = (id.to_string(), settings.clone());
    bench.run(&id, settings);
    let (at, _, _) = label(&overlay(&bench, &tool)).expect("still following");
    assert!(near(
        PagePoint {
            page: 1,
            x: at[0],
            y: at[1]
        },
        under(&bench, p1)
    ));
    assert_eq!(escape(&bench, &mut tool, false), Reply::Handled);

    // A page or a file between the clicks.
    for opening in [false, true] {
        let p0 = place(&bench, [100.0, 100.0]);
        send(&bench, &mut tool, Down, p0, false);
        send(&bench, &mut tool, Up, p0, false);
        if opening {
            bench.open(&folder.file("between.pdf", &inks_pdf()));
            bench.drain(&stub);
        } else {
            bench.run("view.page.go", json!({ "page": 2 }));
            bench.run("view.page.go", json!({ "page": 1 }));
        }
        send(
            &bench,
            &mut tool,
            Move,
            place(&bench, [200.0, 200.0]),
            false,
        );
        assert!(overlay(&bench, &tool).is_empty(), "opening {opening}");
    }

    // Escape.
    assert_eq!(escape(&bench, &mut tool, false), Reply::Ignored, "nothing");
    let (a, b) = ([100.0, 700.0], [300.0, 500.0]);
    bench.run("tape.set", set(a, b));
    let held = state(&bench).held.unwrap();
    let only_held = |bench: &Bench, tool: &TapeMeasure| {
        let marks = overlay(bench, tool);
        let lines: Vec<_> = marks
            .iter()
            .filter_map(|m| match m.shape {
                Shape::Line(a, b) => Some((a, b)),
                _ => None,
            })
            .collect();
        lines == [([held.from.x, held.from.y], [held.to.x, held.to.y])] && marks.len() == 4
    };
    let p0 = place(&bench, [50.0, 50.0]);
    for shift in [false, true] {
        send(&bench, &mut tool, Down, p0, shift);
        send(&bench, &mut tool, Move, p1, shift);
        assert_eq!(escape(&bench, &mut tool, shift), Reply::Handled);
        assert!(only_held(&bench, &tool), "drawn again");
    }
    send(&bench, &mut tool, Down, p0, false);
    send(&bench, &mut tool, Up, p0, false);
    assert_eq!(
        escape(&bench, &mut tool, false),
        Reply::Handled,
        "following"
    );
    assert!(only_held(&bench, &tool));
    let shifted = escape(&bench, &mut tool, true);
    assert_eq!(shifted, Reply::Ignored, "Shift+Escape keeps the held line");
    assert_eq!(ran(&escape(&bench, &mut tool, false)).0, "tape.clear");

    // A right press: it cancels a line in progress and leaves a held one.
    let right = |bench: &Bench, tool: &mut TapeMeasure, at: [f64; 2]| {
        let e = PointerEvent {
            kind: Down,
            button: Some(Button::Secondary),
            mods: Mods::default(),
            surface: SurfacePoint { x: at[0], y: at[1] },
            page: bench.view().user_point(at),
        };
        tool.pointer(&mut ToolContext::new(&bench.session, bench.window), &e)
    };
    send(&bench, &mut tool, Down, p0, false);
    send(&bench, &mut tool, Up, p0, false);
    assert_eq!(right(&bench, &mut tool, p1), Reply::Handled);
    assert!(only_held(&bench, &tool), "no end mark of the canceled line");
    assert_eq!(send(&bench, &mut tool, Down, p1, false), Reply::Handled);
    let up = send(&bench, &mut tool, Up, p1, false);
    assert_eq!(up, Reply::Handled, "a new first click, not a second");
    escape(&bench, &mut tool, false);
    assert_eq!(right(&bench, &mut tool, p1), Reply::Ignored);
    assert_eq!(state(&bench).held, Some(held), "a held line stays");

    // Grabbing: 4 px from an end.
    let to_place = place(&bench, shown(b));
    let from_place = place(&bench, shown(a));
    let q = place(&bench, [400.0, 400.0]);
    for (end, grab_to) in [(to_place, true), (from_place, false)] {
        let press = [end[0] + 4.0, end[1]];
        send(&bench, &mut tool, Down, press, false);
        send(&bench, &mut tool, Move, q, false);
        let (from, to) = ends(&send(&bench, &mut tool, Up, q, false));
        if grab_to {
            assert!(near(from, held.from) && near(to, under(&bench, q)));
        } else {
            assert!(near(from, under(&bench, q)) && near(to, held.to));
        }
    }
    let press = [to_place[0] + 4.0, to_place[1]];
    send(&bench, &mut tool, Down, press, false);
    let up = send(&bench, &mut tool, Up, [press[0] + 2.0, press[1]], false);
    assert_eq!(up, Reply::Handled, "a grab without a move");
    assert_eq!(state(&bench).held, Some(held));
    assert!(only_held(&bench, &tool));
    let press = [to_place[0] + 20.0, to_place[1]];
    send(&bench, &mut tool, Down, press, false);
    let (from, _) = ends(&send(&bench, &mut tool, Up, q, false));
    assert!(
        near(from, bench.view().user_point(press).unwrap()),
        "a new line"
    );

    // Shift.
    bench.run("tape.show", json!({ "sizes": true }));
    let start = place(&bench, [100.0, 300.0]);
    let fixed = bench.view().user_point(start).unwrap();
    for (d, level) in [([100.0, 3.0], true), ([100.0, 90.0], false)] {
        send(&bench, &mut tool, Down, start, true);
        let end = [start[0] + d[0], start[1] + d[1]];
        send(&bench, &mut tool, Move, end, true);
        let text = label(&overlay(&bench, &tool)).unwrap().2;
        let (from, to) = ends(&send(&bench, &mut tool, Up, end, true));
        assert_eq!(from, fixed);
        let (f, t) = (shown([from.x, from.y]), shown([to.x, to.y]));
        if level {
            assert!((t[1] - f[1]).abs() < 1e-9, "{f:?} {t:?}");
            assert_eq!(text[1], "Angle 0.00°");
            assert!(text[2].ends_with("Height 0.00 mm"), "{text:?}");
        } else {
            assert!(((t[0] - f[0]).abs() - (t[1] - f[1]).abs()).abs() < 1e-9);
        }
    }

    // Off the page: past the right edge, with and without Shift.
    let edge = place(&bench, [SIZE[0], 300.0]);
    for shift in [false, true] {
        send(&bench, &mut tool, Down, start, shift);
        let past = [edge[0] + 50.0, start[1]];
        send(&bench, &mut tool, Move, past, shift);
        let up = send(&bench, &mut tool, Up, past, shift);
        let (_, to) = ends(&up);
        assert!(
            (shown([to.x, to.y])[0] - SIZE[0]).abs() < 1e-9,
            "shift {shift}"
        );
        let (id, settings) = ran(&up);
        let (id, settings) = (id.to_string(), settings.clone());
        assert!(bench.try_run(&id, settings).is_ok());
    }

    // Shift past the bottom edge on the down-right ray: the end stops where the ray meets the
    // edge, still at 45°.
    let low = place(&bench, [100.0, 700.0]);
    send(&bench, &mut tool, Down, low, true);
    let past = [low[0] + 300.0, low[1] + 300.0];
    send(&bench, &mut tool, Move, past, true);
    let (from, to) = ends(&send(&bench, &mut tool, Up, past, true));
    let (f, t) = (shown([from.x, from.y]), shown([to.x, to.y]));
    assert!(t[0] > f[0], "down right: {f:?} {t:?}");
    assert!(
        ((t[0] - f[0]).abs() - (t[1] - f[1]).abs()).abs() < 1e-9,
        "{f:?} {t:?}"
    );
    assert!((t[1] - SIZE[1]).abs() < 1e-9, "on the bottom edge: {t:?}");
}




#[test]
fn the_right_drag_of_an_end() {
    use PointerKind::{Down, Move, Up};
    let stub = Stub::inks();
    let folder = Folder::new("tape-right");
    let mut bench = open_bench(&stub, &folder);
    let mut tool = tool_of(&bench);
    let right = |bench: &Bench, tool: &mut TapeMeasure, kind: PointerKind, at: [f64; 2]| {
        send_by(bench, tool, Button::Secondary, kind, at, false)
    };
    let a = place(&bench, [100.0, 100.0]);
    let moved = [a[0] + 30.0, a[1]];
    let b = place(&bench, [300.0, 200.0]);

    // In progress: A placed, dragged 30 px by the right button, then B clicked.
    send(&bench, &mut tool, Down, a, false);
    send(&bench, &mut tool, Up, a, false);
    assert_eq!(right(&bench, &mut tool, Down, a), Reply::Handled);
    right(&bench, &mut tool, Move, moved);
    let up = right(&bench, &mut tool, Up, moved);
    assert_eq!(up, Reply::Handled, "no line set yet");
    send(&bench, &mut tool, Down, b, false);
    let (from, to) = ends(&send(&bench, &mut tool, Up, b, false));
    assert!(near(from, under(&bench, moved)), "A moved: {from:?}");
    assert!(near(to, under(&bench, b)));

    // In progress: a right click 2 px from A leaves the line as it was.
    send(&bench, &mut tool, Down, a, false);
    send(&bench, &mut tool, Up, a, false);
    let beside = [a[0] + 2.0, a[1]];
    assert_eq!(right(&bench, &mut tool, Down, beside), Reply::Handled);
    let up = right(&bench, &mut tool, Up, [beside[0] + 2.0, beside[1]]);
    assert_eq!(up, Reply::Handled);
    send(&bench, &mut tool, Down, b, false);
    let set = send(&bench, &mut tool, Up, b, false);
    let (from, _) = ends(&set);
    assert!(near(from, under(&bench, a)), "A kept: {from:?}");

    // The held line: B dragged by the right button.
    let (id, settings) = ran(&set);
    bench.run(id, settings.clone());
    let held = state(&bench).held.unwrap();
    let to_place = place(&bench, shown([held.to.x, held.to.y]));
    let press = [to_place[0] + 4.0, to_place[1]];
    let q = place(&bench, [400.0, 400.0]);
    assert_eq!(right(&bench, &mut tool, Down, press), Reply::Handled);
    right(&bench, &mut tool, Move, q);
    let (from, to) = ends(&right(&bench, &mut tool, Up, q));
    assert!(near(from, held.from) && near(to, under(&bench, q)));
}

/// Holds a line between two shown points of the stub's page.
fn hold(bench: &mut Bench, a: [f64; 2], b: [f64; 2]) -> TapeLine {
    let (a, b) = (user(a), user(b));
    bench.run("tape.set", set([a.x, a.y], [b.x, b.y]));
    state(bench).held.expect("a held line")
}

/// The line the overlay draws.
fn drawn(bench: &Bench, tool: &TapeMeasure) -> TapeLine {
    let marks = overlay(bench, tool);
    let line = marks
        .iter()
        .find_map(|mark| match (mark.space, &mark.shape) {
            (Space::Page(page), Shape::Line([ax, ay], [bx, by])) => Some(TapeLine {
                from: PagePoint {
                    page,
                    x: *ax,
                    y: *ay,
                },
                to: PagePoint {
                    page,
                    x: *bx,
                    y: *by,
                },
            }),
            _ => None,
        });
    line.expect("a line")
}


#[test]
fn the_right_drag_of_the_line() {
    use PointerKind::{Down, Leave, Move, Up};
    let stub = Stub::inks();
    let folder = Folder::new("tape-whole");
    let mut bench = open_bench(&stub, &folder);
    bench.run("view.zoom.set", json!({ "scale": 1.0 }));
    let mut tool = tool_of(&bench);
    let by = |bench: &Bench, tool: &mut TapeMeasure, kind, at, shift| {
        send_by(bench, tool, Button::Secondary, kind, at, shift)
    };
    // The shown ends moved by a vector, as the line the tool gives.
    let moved = |line: (PagePoint, PagePoint), a: [f64; 2], b: [f64; 2], d: [f64; 2]| {
        near(line.0, user([a[0] + d[0], a[1] + d[1]]))
            && near(line.1, user([b[0] + d[0], b[1] + d[1]]))
    };
    let ([ax, ay], [bx, by_]) = ([200.0, 300.0], [300.0, 300.0]);
    let (a, b) = ([ax, ay], [bx, by_]);
    let held = hold(&mut bench, a, b);
    let middle = place(&bench, [250.0, 300.0]);
    let at = |dx: f64, dy: f64| [middle[0] + dx, middle[1] + dy];

    // A drag from 5 px beside the line: live, by the pointer's way, and kept by the release.
    assert_eq!(
        by(&bench, &mut tool, Down, at(0.0, 5.0), false),
        Reply::Handled
    );
    assert_eq!(
        by(&bench, &mut tool, Move, at(30.0, -35.0), false),
        Reply::Handled
    );
    let line = drawn(&bench, &tool);
    assert!(moved((line.from, line.to), a, b, [30.0, -40.0]), "{line:?}");
    let shape = tool.shape(&ToolView::new(&bench.session, bench.window));
    assert_eq!(shape, PointerShape::Move);
    let up = by(&bench, &mut tool, Up, at(30.0, -35.0), false);
    assert!(moved(ends(&up), a, b, [30.0, -40.0]), "{up:?}");

    // With Shift only the larger part of the move.
    for (d, kept) in [([40.0, 15.0], [40.0, 0.0]), ([15.0, -40.0], [0.0, -40.0])] {
        by(&bench, &mut tool, Down, middle, true);
        let up = by(&bench, &mut tool, Up, at(d[0], d[1]), true);
        assert!(moved(ends(&up), a, b, kept), "Shift {d:?}: {up:?}");
    }

    // Past the page's top left and bottom right corners the whole line stops at its edges.
    let far = [SIZE[0] - bx, SIZE[1] - by_];
    for (d, kept) in [(-900.0, [-ax, -ay]), (900.0, far)] {
        by(&bench, &mut tool, Down, middle, false);
        let up = by(&bench, &mut tool, Up, at(d, d), false);
        assert!(moved(ends(&up), a, b, kept), "{d}: {up:?}");
    }

    // The left button on the line begins a new one there.
    send(&bench, &mut tool, Down, middle, false);
    let (from, to) = ends(&send(&bench, &mut tool, Up, at(40.0, 50.0), false));
    assert!(near(from, user([250.0, 300.0])) && near(to, user([290.0, 350.0])));

    // A click, 2 px: nothing changes.
    by(&bench, &mut tool, Down, middle, false);
    let up = by(&bench, &mut tool, Up, at(2.0, 0.0), false);
    assert_eq!(up, Reply::Handled, "a click");
    assert_eq!(drawn(&bench, &tool), held);

    // Escape, a lost focus and the left button put the line back; the releases run nothing.
    for what in ["Escape", "a lost focus", "the left button"] {
        by(&bench, &mut tool, Down, middle, false);
        by(&bench, &mut tool, Move, at(50.0, 50.0), false);
        assert_ne!(drawn(&bench, &tool), held, "{what}");
        let reply = match what {
            "Escape" => escape(&bench, &mut tool, false),
            "a lost focus" => send(&bench, &mut tool, Leave, at(50.0, 50.0), false),
            _ => send(&bench, &mut tool, Down, at(50.0, 50.0), false),
        };
        assert_eq!(reply, Reply::Handled, "{what}");
        assert_eq!(drawn(&bench, &tool), held, "{what}");
        for button in [Button::Primary, Button::Secondary] {
            let up = send_by(&bench, &mut tool, button, Up, at(50.0, 50.0), false);
            assert_eq!(up, Reply::Ignored, "{what}");
        }
    }

    // 4 px from an end: that end alone. 7 px beside the line: nothing.
    let press = place(&bench, [bx - 4.0, by_]);
    by(&bench, &mut tool, Down, press, false);
    let q = [press[0] + 20.0, press[1] + 50.0];
    let (from, to) = ends(&by(&bench, &mut tool, Up, q, false));
    assert!(near(from, held.from) && near(to, under(&bench, q)));
    assert_eq!(
        by(&bench, &mut tool, Down, at(0.0, 7.0), false),
        Reply::Ignored
    );

    // A short line at 1 px a point: its length, the press from its start, whether it takes the
    // whole line. Of 15 px the middle third does, though in an end's reach; of 10 px nothing.
    for (length, press, whole) in [(15.0, 5.5, true), (15.0, 4.0, false), (10.0, 5.5, false)] {
        let b = [ax + length, ay];
        hold(&mut bench, a, b);
        let press = place(&bench, [ax + press, ay]);
        by(&bench, &mut tool, Down, press, false);
        let up = by(&bench, &mut tool, Up, [press[0], press[1] + 60.0], false);
        let line = ends(&up);
        assert_eq!(moved(line, a, b, [0.0, 60.0]), whole, "{length} px: {up:?}");
        let one = near(line.0, user(a)) != near(line.1, user(b));
        assert_eq!(one, !whole, "{length} px: {up:?}");
    }
}

/// a line carried whole keeps its length and angle to the last bit through the
/// whole drag and after it, at three zooms, on a page under `/Rotate` 90, its view turned and
/// mirrored; over a repeat it goes on past the page's edge.
#[test]
fn a_carried_line_keeps_its_readings() {
    use PointerKind::{Down, Move, Up};
    let stub = Stub::inks();
    let folder = Folder::new("tape-readings");
    // The page's device matrix and size: as the stub has it, and under `/Rotate` 90.
    let pages = [
        (STUB_BOXES.device, SIZE),
        ([0.0, 1.0, 1.0, 0.0, 0.0, 0.0], [SIZE[1], SIZE[0]]),
    ];
    for (device, size) in pages {
        for (turned, repeats) in [(false, false), (true, false), (true, true)] {
            let mut bench = open_bench(&stub, &folder);
            let [width, height] = size;
            // Repeated, the page's lower right quarter: its copies go on half a page past the edges.
            let quarter = [width / 2.0, height / 2.0, width, height];
            bench.session.with_view(bench.window, |view| {
                view.size = Some(size);
                view.boxes = Some(Ok(PageBoxes {
                    device,
                    crop: super::shown(false, [0.0, 0.0, width, height]),
                    shown: super::shown(false, [0.0, 0.0, width, height]).rect,
                    trim: super::shown(true, quarter),
                    ..STUB_BOXES
                }));
            });
            if repeats {
                bench.run("repeat.on", json!({}));
            }
            let far = if repeats { 1.6 } else { 1.0 };
            if turned {
                bench.run("view.turn.clockwise", json!({}));
                bench.run("view.mirror", json!({}));
            }
            bench.run("tape.set", set([251.3, 353.7], [337.9, 401.1]));
            let before = state(&bench).held.expect("a held line");
            let stage = bench.view().stage().expect("a stage");
            let before = measure(device, stage, before.from, before.to);
            for scale in [0.7, 1.3, 6.1] {
                bench.run("view.zoom.set", json!({ "scale": scale }));
                let mut tool = tool_of(&bench);
                let line = state(&bench).held.expect("a held line");
                let now = measure(device, stage, line.from, line.to);
                let half = [0, 1].map(|i| (now.from[i] + now.to[i]) / 2.0);
                let press = place(&bench, half);
                let right = |tool: &mut TapeMeasure, kind, at| {
                    send_by(&bench, tool, Button::Secondary, kind, at, false)
                };
                assert_eq!(right(&mut tool, Down, press), Reply::Handled);
                let same = |line: TapeLine, what: &str| {
                    let m = measure(device, stage, line.from, line.to);
                    assert_eq!(
                        (m.distance, m.angle, m.width, m.height),
                        (before.distance, before.angle, before.width, before.height),
                        "{what}: {device:?}, turned {turned}, {scale}"
                    );
                };
                let mut at = press;
                for step in 1..=60 {
                    let step = f64::from(step);
                    at = [press[0] + 1.7 * far * step, press[1] + 1.1 * far * step];
                    right(&mut tool, Move, at);
                    same(drawn(&bench, &tool), "carried");
                }
                let up = right(&mut tool, Up, at);
                let (id, settings) = ran(&up);
                bench.run(id, settings.clone());
                let held = state(&bench).held.expect("a held line");
                assert_ne!(held, line);
                same(held, "put");
            }
            let held = state(&bench).held.expect("a held line");
            let ends = measure(device, stage, held.from, held.to);
            let past = [ends.from, ends.to].map(|[x, y]| x > width || y > height);
            assert_eq!(past.contains(&true), repeats, "{ends:?}");
        }
    }
}

/// the point the tool says is the point it puts, to the last digit: each event goes to
/// the session first, as the shell gives it, the aim is read, then the press or the release comes at
/// the same place with the same keys.
#[test]
fn the_aim_is_what_the_tape_puts() {
    let stub = Stub::inks();
    let folder = Folder::new("161-t-a1-tape");
    let mut bench = open_bench(&stub, &folder);
    let mut tool = tool_of(&bench);
    let go = |bench: &mut Bench, tool: &mut TapeMeasure, kind, button, at: [f64; 2], shift| {
        let e = PointerEvent {
            kind,
            button,
            mods: Mods {
                shift,
                ..Mods::default()
            },
            surface: SurfacePoint { x: at[0], y: at[1] },
            page: bench.view().user_point(at),
        };
        bench.session.pointer(bench.window, &e);
        let reply = tool.pointer(&mut ToolContext::new(&bench.session, bench.window), &e);
        if let Reply::Run(run) = &reply {
            bench.run(&run.id, run.settings.clone());
        }
        reply
    };
    let aim = |bench: &Bench, tool: &TapeMeasure| match tool
        .aim(&ToolView::new(&bench.session, bench.window))
    {
        Aim::At { point, line: None } => Some(point),
        Aim::Away => None,
        other => panic!("{other:?}"),
    };
    let (down, up, moved) = (PointerKind::Down, PointerKind::Up, PointerKind::Move);
    let (left, right) = (Some(Button::Primary), Some(Button::Secondary));
    let a = place(&bench, [100.3, 300.7]);
    let b = place(&bench, [231.9, 377.1]);

    // Off the page: nothing, and a press there puts nothing.
    let off = [a[0] - 400.0, a[1]];
    assert!(bench.view().user_point(off).is_none());
    go(&mut bench, &mut tool, moved, None, off, false);
    assert_eq!(aim(&bench, &tool), None);
    assert_eq!(
        go(&mut bench, &mut tool, down, left, off, false),
        Reply::Ignored
    );

    // The first end, then the second by its ray.
    go(&mut bench, &mut tool, moved, None, a, true);
    let first = aim(&bench, &tool);
    for kind in [down, up] {
        go(&mut bench, &mut tool, kind, left, a, true);
    }
    go(&mut bench, &mut tool, moved, None, b, true);
    let second = aim(&bench, &tool);
    assert_ne!(
        second,
        bench.view().user_point(b),
        "the ray's, not the pointer's"
    );
    go(&mut bench, &mut tool, down, left, b, true);
    let (from, to) = ends(&go(&mut bench, &mut tool, up, left, b, true));
    assert_eq!((first, second), (Some(from), Some(to)), "a line by clicks");

    // An end that stands, taken 3 px off it; a release there puts it back.
    let end = place(&bench, shown([to.x, to.y]));
    let beside = [end[0] + 3.0, end[1]];
    go(&mut bench, &mut tool, moved, None, beside, true);
    let taken = aim(&bench, &tool);
    go(&mut bench, &mut tool, down, left, beside, true);
    assert_eq!(taken, Some(drawn(&bench, &tool).to), "an end pressed");
    assert_ne!(taken, Some(to));
    go(&mut bench, &mut tool, up, left, beside, true);

    // The whole line, by its end nearer to where it was taken.
    let near_from = shown([from.x, from.y]);
    let far = shown([to.x, to.y]);
    let third = [0, 1].map(|i| near_from[i] + (far[i] - near_from[i]) * 0.4);
    let at = place(&bench, third);
    go(&mut bench, &mut tool, down, right, at, false);
    let to_there = [at[0] + 21.0, at[1] + 13.0];
    go(&mut bench, &mut tool, moved, None, to_there, false);
    let carried = aim(&bench, &tool);
    let (from, _) = ends(&go(&mut bench, &mut tool, up, right, to_there, false));
    assert_eq!(carried, Some(from), "a line carried");

    // Dragged past the page's edge, and a pan under the resting pointer.
    bench.run("tape.clear", json!({}));
    go(&mut bench, &mut tool, down, left, a, false);
    go(&mut bench, &mut tool, moved, None, off, false);
    let edge = aim(&bench, &tool);
    let (_, to) = ends(&go(&mut bench, &mut tool, up, left, off, false));
    assert_eq!(edge, Some(to), "past the edge");
    bench.run("tape.clear", json!({}));
    bench.run("view.zoom.in", json!({}));
    go(&mut bench, &mut tool, moved, None, b, false);
    let before = aim(&bench, &tool);
    bench.run("view.pan", json!({ "dx": -37.0, "dy": -23.0 }));
    let after = aim(&bench, &tool);
    assert_ne!(before, after, "the page went on under the pointer");
    go(&mut bench, &mut tool, down, left, b, false);
    let (from, _) = ends(&go(&mut bench, &mut tool, up, left, a, false));
    assert_eq!(after, Some(from), "after a pan");
}

/// `snaps_pdf()` whole at 300 ppi, its lines read, the Tape Measure in hand and its tool.
struct Snaps {
    bench: Bench,
    tool: TapeMeasure,
    _folder: Folder,
}

impl Snaps {
    fn new(name: &str) -> Snaps {
        let folder = Folder::new(name);
        let mut bench = Bench::new(Arc::new(EngineRender), 2);
        bench.session.set_area(bench.window, 900.0, 900.0, 1.0);
        bench.open(&folder.file("snaps.pdf", &snaps_pdf()));
        settle(&mut bench);
        bench.run("view.zoom.set", json!({ "scale": 300.0 / 72.0 }));
        let mut bench = in_hand(bench);
        settle(&mut bench);
        let tool = tool_of(&bench);
        Snaps {
            bench,
            tool,
            _folder: folder,
        }
    }

    /// The surface's point `by` pixels beside the shown point `s`.
    fn beside(&self, s: [f64; 2], by: [f64; 2]) -> [f64; 2] {
        let [x, y] = place(&self.bench, s);
        [x + by[0], y + by[1]]
    }

    /// An event as the shell gives it, the session first, and what it runs.
    fn go(&mut self, kind: PointerKind, button: Option<Button>, mods: Mods, at: [f64; 2]) -> Reply {
        let e = PointerEvent {
            kind,
            button,
            mods,
            surface: SurfacePoint { x: at[0], y: at[1] },
            page: self.bench.view().user_point(at),
        };
        self.bench.session.pointer(self.bench.window, &e);
        let mut cx = ToolContext::new(&self.bench.session, self.bench.window);
        let reply = self.tool.pointer(&mut cx, &e);
        if let Reply::Run(run) = &reply {
            self.bench.run(&run.id, run.settings.clone());
        }
        reply
    }

    fn to(&mut self, mods: Mods, at: [f64; 2]) {
        self.go(PointerKind::Move, None, mods, at);
    }

    fn click(&mut self, button: Button, mods: Mods, at: [f64; 2]) -> Reply {
        self.go(PointerKind::Down, Some(button), mods, at);
        self.go(PointerKind::Up, Some(button), mods, at)
    }

    /// A shown point as the page's.
    fn user(&self, s: [f64; 2]) -> PagePoint {
        let at = place(&self.bench, s);
        self.bench.view().user_point(at).expect("on the page")
    }

    fn aim(&self) -> PagePoint {
        match (self.tool).aim(&ToolView::new(&self.bench.session, self.bench.window)) {
            Aim::At { point, line: None } => point,
            other => panic!("{other:?}"),
        }
    }

    /// The places of the page under the overlay's signs, and what each says.
    fn signs(&self) -> Vec<(PagePoint, SnapKind)> {
        let marks = overlay(&self.bench, &self.tool);
        let middle = |a: [f64; 2], b: [f64; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let on_surface = marks.iter().filter(|mark| mark.space == Space::Surface);
        let mut strokes: Vec<[[f64; 2]; 2]> = Vec::new();
        let mut signs = Vec::new();
        for mark in on_surface {
            match &mark.shape {
                Shape::Rectangle {
                    left,
                    bottom,
                    right,
                    top,
                } => signs.push((middle([*left, *bottom], [*right, *top]), SnapKind::End)),
                // A diamond's first corner is over its middle, an hourglass has two there.
                Shape::Polygon(corners) => {
                    let [a, b, c, d] = corners[..] else {
                        panic!("four corners: {corners:?}")
                    };
                    signs.push(if a[1] == b[1] {
                        (middle(a, d), SnapKind::Line)
                    } else {
                        assert_eq!(b[1], d[1], "a diamond");
                        (middle(a, c), SnapKind::Corner)
                    });
                }
                Shape::Line(from, to) => strokes.push([*from, *to]),
                _ => {}
            }
        }
        for pair in strokes.chunks(2) {
            let [one, other] = pair else {
                panic!("a cross: {pair:?}")
            };
            assert_eq!(middle(one[0], one[1]), middle(other[0], other[1]));
            signs.push((middle(one[0], one[1]), SnapKind::Crossing));
        }
        let page = |at| self.bench.view().user_point(at).expect("on the page");
        signs
            .into_iter()
            .map(|(at, kind)| (page(at), kind))
            .collect()
    }

    /// The aim stands at the shown place `meant`, with the sign of its `kind` there and no other.
    #[track_caller]
    fn caught(&self, meant: [f64; 2], kind: SnapKind, what: &str) -> PagePoint {
        let aim = self.aim();
        assert!(by_the_engine(aim, self.user(meant)), "{what}: {aim:?}");
        let signs = self.signs();
        let there: Vec<_> = (signs.iter().filter(|(at, _)| near(*at, aim)))
            .map(|(_, kind)| *kind)
            .collect();
        assert_eq!(there, [kind], "{what}: {signs:?}");
        aim
    }

    /// The aim is the pointer's own place, with no sign there.
    #[track_caller]
    fn free(&self, at: [f64; 2], what: &str) {
        let aim = self.aim();
        let own = self.bench.view().user_point(at).expect("on the page");
        assert!(near(aim, own), "{what}: {aim:?}, the pointer's {own:?}");
        let signs = self.signs();
        assert!(!signs.iter().any(|(at, _)| near(*at, aim)), "{what}");
    }
}

/// One place but for the precision of the engine's lines.
fn by_the_engine(a: PagePoint, b: PagePoint) -> bool {
    a.page == b.page && (a.x - b.x).hypot(a.y - b.y) <= 0.005
}

const PLAIN: Mods = Mods::NONE;
const SHIFT: Mods = Mods {
    shift: true,
    ..Mods::NONE
};

/// `snaps_pdf()`'s crossing of the crease and the first upright line, and that of the second one,
/// shown points.
fn crossings() -> [[f64; 2]; 2] {
    SNAPS_UPRIGHT.0.map(|x| [x, SNAPS_PAGE[1] - SNAPS_CREASE.1])
}




#[test]
fn an_end_snaps_where_it_is_shown() {
    use PointerKind::{Down, Move, Up};
    use SnapKind::Crossing;
    let mut s = Snaps::new("tape-snaps");
    let [one, two] = crossings();
    let (left, right) = (Button::Primary, Button::Secondary);
    // In a gap of the crease's dashes; away from every line.
    let gap = [65.0, one[1]];
    let clear = [62.0, 106.0];

    // By clicks: the first end, then the second on its ray: 40 mm apart, level to the last bit.
    let at = s.beside(one, [4.0, -4.0]);
    s.to(PLAIN, at);
    let first = s.caught(one, Crossing, "the first end");
    assert_eq!(s.click(left, PLAIN, at), Reply::Handled);
    let at = s.beside(two, [3.0, 2.0]);
    s.to(SHIFT, at);
    let second = s.caught(two, Crossing, "the second end, on its ray");
    let stands = s.signs().into_iter().find(|(at, _)| near(*at, first));
    assert_eq!(
        stands.map(|(_, kind)| kind),
        Some(SnapKind::End),
        "an end that stands keeps the square"
    );
    let shown = drawn(&s.bench, &s.tool);
    assert_eq!(
        (shown.from, shown.to),
        (first, second),
        "the overlay's line"
    );
    let (_, _, said) = label(&overlay(&s.bench, &s.tool)).expect("a label");
    assert_eq!(said[..2], ["Distance 40.00 mm", "Angle 0.00°"]);
    let put = ends(&s.click(left, SHIFT, at));
    assert_eq!(put, (first, second), "put as shown");

    // By a drag from a clear place, on a ray of 45°, to the bar's side.
    let at = s.beside(clear, [0.0, 0.0]);
    s.to(PLAIN, at);
    s.free(at, "a clear place");
    s.go(Down, Some(left), SHIFT, at);
    let side = [74.0, 94.0];
    let to = s.beside(side, [3.0, 1.0]);
    s.to(SHIFT, to);
    let end = s.caught(side, SnapKind::Line, "on a ray of 45°");
    let (_, _, said) = label(&overlay(&s.bench, &s.tool)).expect("a label");
    assert_eq!(said[1], "Angle 45.00°");
    let (from, put) = ends(&s.go(Up, Some(left), SHIFT, to));
    assert_eq!(put, end);

    // An end of the held line, by either button.
    for button in [left, right] {
        let at = s.beside(clear, [2.0, 0.0]);
        s.go(Down, Some(button), PLAIN, at);
        let to = s.beside(gap, [0.0, 4.0]);
        s.to(PLAIN, to);
        let moved = s.caught(gap, SnapKind::Line, "an end taken");
        assert_eq!(drawn(&s.bench, &s.tool).from, moved);
        assert_eq!(ends(&s.go(Up, Some(button), PLAIN, to)).0, moved);
        s.bench
            .run("tape.set", set([from.x, from.y], [put.x, put.y]));
    }

    // The first end of a line in progress, by the right button.
    s.bench.run("tape.clear", json!({}));
    let at = s.beside(clear, [0.0, 0.0]);
    s.to(PLAIN, at);
    s.click(left, PLAIN, at);
    s.go(Down, Some(right), PLAIN, at);
    let to = s.beside(one, [-4.0, 3.0]);
    s.to(PLAIN, to);
    let first = s.caught(one, Crossing, "the first end moved");
    assert_eq!(s.signs().len(), 1, "no line yet");
    assert_eq!(s.go(Up, Some(right), PLAIN, to), Reply::Handled);
    assert_eq!(drawn(&s.bench, &s.tool).from, first);
    s.click(right, PLAIN, s.beside(clear, [0.0, 0.0]));

    // A press with no move before it asks itself.
    s.go(Down, Some(left), PLAIN, s.beside(two, [-4.0, 4.0]));
    s.go(Move, None, PLAIN, s.beside(clear, [0.0, 0.0]));
    let line = drawn(&s.bench, &s.tool);
    assert!(by_the_engine(line.from, s.user(two)), "{line:?}");
    assert_eq!(s.signs().len(), 1, "the free end has no sign");
    s.go(Up, Some(left), PLAIN, s.beside(clear, [0.0, 0.0]));

    // A corner of the trim box, the boxes shown.
    s.bench.run("tape.clear", json!({}));
    s.bench.run("view.boxes", json!({}));
    let corner = [SNAPS_INSET[0], SNAPS_INSET[1]];
    s.to(PLAIN, s.beside(corner, [3.0, 3.0]));
    s.caught(corner, SnapKind::Corner, "the trim box");
}

/// Test 3, what frees an end and what moves none: Primary, the switch, an arrow's place; a click on
/// an end or on the line; a zoom under the resting pointer, where the overlay asks nothing.
#[test]
fn an_end_is_let_go() {
    use PointerKind::{Down, Nudge, Up};
    let mut s = Snaps::new("tape-snaps-free");
    let [one, _] = crossings();
    let (left, right) = (Button::Primary, Button::Secondary);
    let at = s.beside(one, [4.0, -4.0]);
    let primary = Mods {
        primary: true,
        ..Mods::NONE
    };
    s.to(primary, at);
    s.free(at, "Primary held");
    s.bench.run("tape.snap", json!({ "on": false }));
    s.to(PLAIN, at);
    s.free(at, "the switch off");
    s.bench.run("tape.snap", json!({ "on": true }));
    s.to(PLAIN, at);
    s.caught(one, SnapKind::Crossing, "on again");

    // An arrow takes a caught end on from where it stands, and leaves it free there.
    let step = Nudge {
        dx: 1.0,
        dy: 0.0,
        takes: true,
    };
    let stands = place(&s.bench, shown_of(&s.bench, s.aim()));
    let Reply::Nudged { at: to, run: None } = s.go(step, None, PLAIN, at) else {
        panic!("a step from the catch");
    };
    assert!((to[0] - stands[0] - 1.0).abs() < 1e-9 && (to[1] - stands[1]).abs() < 1e-9);
    s.to(PLAIN, to);
    s.free(to, "at an arrow's place");

    // A zoom under the resting pointer: the end is the pointer's again, and nothing asks.
    let far = s.beside([62.0, 106.0], [0.0, 0.0]);
    s.to(PLAIN, far);
    s.click(left, PLAIN, far);
    s.to(PLAIN, at);
    s.caught(one, SnapKind::Crossing, "the second end");
    let asked = |s: &Snaps| {
        let guests = s.bench.registrar.guests();
        let tape = guests.iter().find(|hosted| hosted.id() == TAPE);
        let request = wire::Request::Overlay {
            window: s.bench.window.0,
            tool: TAPE.to_string(),
        };
        (tape.expect("the tape's guest"))
            .snaps_asked(&s.bench.session, TAPE, request)
            .1
    };
    assert_eq!(asked(&s), 0, "drawn from what is kept");
    s.bench.run("view.zoom.in", json!({}));
    assert_eq!(asked(&s), 0, "nor after a zoom");
    s.free(at, "after a zoom");
    escape(&s.bench, &mut s.tool, false);
    s.bench
        .run("view.zoom.set", json!({ "scale": 300.0 / 72.0 }));
    settle(&mut s.bench);

    // A click on an end 2 pixels beside a crossing, and one on the line with an end 4 beside the
    // crease: nothing moves, not under the button either.
    let px = 72.0 / 300.0;
    let ends = [[one[0] + 2.0 * px, one[1]], [100.0, one[1] - 4.0 * px]];
    let [a, b] = ends.map(|end| s.user(end));
    s.bench.run("tape.set", set([a.x, a.y], [b.x, b.y]));
    let held = state(&s.bench).held;
    for button in [left, right] {
        let on = s.beside(ends[0], [1.0, 0.0]);
        s.to(PLAIN, on);
        let aim = s.aim();
        s.go(Down, Some(button), PLAIN, on);
        assert_eq!(drawn(&s.bench, &s.tool).from, aim, "as the aim showed it");
        assert_eq!(s.go(Up, Some(button), PLAIN, on), Reply::Handled);
        assert_eq!(state(&s.bench).held, held, "a click on an end");
    }
    let half = [0, 1].map(|i| (ends[0][i] + ends[1][i]) / 2.0);
    let on = s.beside(half, [0.0, 0.0]);
    s.to(PLAIN, on);
    s.go(Down, Some(right), PLAIN, on);
    let line = drawn(&s.bench, &s.tool);
    assert!(near(line.from, a) && near(line.to, b), "{line:?}");
    assert_eq!(s.go(Up, Some(right), PLAIN, on), Reply::Handled);
    assert_eq!(state(&s.bench).held, held, "a click on the line");
}

/// Arrows that began beside a standing line with the aim alone go by its end and leave it, though the
/// shell says that they take; after a click there, or the mouse moved away and back,
/// an arrow takes it.
#[test]
fn arrows_with_the_aim_alone_leave_an_end() {
    let mut s = Snaps::new("tape-arrows-alone");
    let [one, _] = crossings();
    let px = 72.0 / 300.0;
    // Over 6 pixels from the pointer and within them of the crossing it has caught.
    let end = [one[0] - 3.0 * px, one[1] + 2.0 * px];
    let [a, b] = [end, [end[0], end[1] + 20.0]].map(|at| s.user(at));
    s.bench.run("tape.set", set([a.x, a.y], [b.x, b.y]));
    let held = state(&s.bench).held;
    let step = PointerKind::Nudge {
        dx: 0.25,
        dy: 0.0,
        takes: true,
    };
    let mut at = s.beside(one, [4.0, -4.0]);
    s.to(PLAIN, at);
    s.caught(one, SnapKind::Crossing, "beside the line");
    let Reply::Nudged { at: to, run: None } = s.go(step, None, PLAIN, at) else {
        panic!("a step from the catch");
    };
    at = to;
    for what in ["the second arrow", "the third"] {
        assert_eq!(s.go(step, None, PLAIN, at), Reply::Ignored, "{what}");
        assert_eq!(state(&s.bench).held, held, "{what}");
        at[0] += 0.25;
        s.to(PLAIN, at);
    }
    for kind in [PointerKind::Down, PointerKind::Up] {
        s.go(kind, Some(Button::Primary), PLAIN, at);
    }
    let taken = s.go(step, None, PLAIN, at);
    assert!(matches!(taken, Reply::Nudged { run: Some(_), .. }));
    s.to(PLAIN, [at[0] + 40.0, at[1]]);
    s.to(PLAIN, at);
    let taken = s.go(step, None, PLAIN, at);
    assert!(matches!(taken, Reply::Nudged { run: Some(_), .. }));
}

/// The shown point of a point of the page.
fn shown_of(bench: &Bench, at: PagePoint) -> [f64; 2] {
    bench
        .view()
        .shown_point(at.x, at.y)
        .expect("the page's boxes")
}

/// Test 3, the line carried whole: the end nearer to its line stands on it, with the sign there
/// alone, and every reading stays to the last bit; with Shift along its axis.
#[test]
fn a_carried_line_snaps_by_an_end() {
    use PointerKind::{Down, Up};
    let mut s = Snaps::new("tape-snaps-whole");
    let [_, two] = crossings();
    let right = Some(Button::Secondary);
    let px = 72.0 / 300.0;
    let (from, to) = ([100.3, 70.7], [two[0] - 5.3, 78.9]);
    let [a, b] = [from, to].map(|end| s.user(end));
    s.bench.run("tape.set", set([a.x, a.y], [b.x, b.y]));
    let held = state(&s.bench).held.expect("a held line");
    let (device, stage) = crate::tape::frame(s.bench.view()).expect("the frame");
    let before = measure(device, stage, held.from, held.to);
    let half = [0, 1].map(|i| (from[i] + to[i]) / 2.0);
    for (mods, down) in [(PLAIN, 2.0), (SHIFT, 0.0)] {
        // The end 3 pixels short of the upright line.
        let press = s.beside(half, [0.0, 0.0]);
        let at = s.beside(half, [5.3 / px - 3.0, 2.0]);
        s.to(PLAIN, press);
        s.go(Down, right, PLAIN, press);
        s.to(mods, at);
        let line = drawn(&s.bench, &s.tool);
        let end = shown_of(&s.bench, line.to);
        assert!((end[0] - two[0]).abs() <= 0.005, "{end:?}");
        assert!((end[1] - to[1] - down * px).abs() <= 1e-6, "{end:?}");
        assert!(matches!(s.signs()[..], [(at, SnapKind::Line)] if near(at, line.to)));
        let m = measure(device, stage, line.from, line.to);
        assert_eq!(
            (m.distance, m.angle, m.width, m.height),
            (before.distance, before.angle, before.width, before.height)
        );
        assert_eq!(ends(&s.go(Up, right, mods, at)), (line.from, line.to));
        s.bench.run("tape.set", set([a.x, a.y], [b.x, b.y]));
    }
}
