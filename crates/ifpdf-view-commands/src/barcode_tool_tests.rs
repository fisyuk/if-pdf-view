//! the frame dragged by the tool's events, no window, on the
//! stub of the barcode tests; the searches of the page when the tool is chosen.

use ifpdf_view_document::testing::{SEAMLESS_PAGE, SEAMLESS_TRIM, seamless_pdf};

use super::*;
use crate::extension::{
    Button, KeyEvent, Mark, Overlay, PageRect, PointerEvent, PointerKind, Reply, Shape,
    SurfacePoint, Tag, Tool, ToolContext, ToolView,
};
use crate::frame_tool::FrameDrag;
use crate::keys::{Key, Mods};
use crate::session::meter::shown_rect;
use crate::view::{apply, invert};

fn points(mm: f64) -> f64 {
    mm * 72.0 / 25.4
}

/// The tools known, the Barcode tool picked.
pub(super) fn picked(bench: &mut Bench) {
    let tools = bench.registrar.tools().map(|(_, spec)| spec.id).collect();
    let panels = bench
        .registrar
        .panels()
        .map(|(source, panel)| (source, panel.spec()))
        .collect();
    bench.session.set_points(tools, panels).expect("the points");
    bench.run("tool.pick", json!({ "id": crate::BARCODE }));
}

/// A press, a move or a release of the primary button at a surface point.
fn send(bench: &Bench, tool: &mut dyn Tool, kind: PointerKind, at: [f64; 2]) -> Reply {
    let view = &bench.session.views[&bench.window];
    let button = matches!(kind, PointerKind::Down | PointerKind::Up).then_some(Button::Primary);
    let e = PointerEvent {
        kind,
        button,
        mods: Mods::default(),
        surface: SurfacePoint { x: at[0], y: at[1] },
        page: view.user_point(at),
    };
    tool.pointer(&mut ToolContext::new(&bench.session, bench.window), &e)
}

/// The tool of Barcodes' frame, as registered.
pub(super) fn barcode(bench: &Bench) -> Box<dyn Tool> {
    (bench.registrar.make_tool(crate::BARCODE)).expect("the tool Barcode")
}

pub(super) fn escape(bench: &Bench, tool: &mut dyn Tool) -> Reply {
    let e = KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
        text: String::new(),
    };
    tool.key(&mut ToolContext::new(&bench.session, bench.window), &e)
}

/// A drag from `a` to `b` on the surface: what its release runs.
fn drag(bench: &Bench, tool: &mut dyn Tool, a: [f64; 2], b: [f64; 2]) -> Reply {
    assert_eq!(send(bench, tool, PointerKind::Down, a), Reply::Handled);
    let middle = [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])];
    assert_eq!(send(bench, tool, PointerKind::Move, middle), Reply::Handled);
    assert_eq!(send(bench, tool, PointerKind::Move, b), Reply::Handled);
    send(bench, tool, PointerKind::Up, b)
}

/// The rectangle a `barcodes.frame` run holds, its sides in order.
fn framed(reply: &Reply) -> PageRect {
    let Reply::Run(invocation) = reply else {
        panic!("not a run: {reply:?}")
    };
    assert_eq!(invocation.id, "barcodes.frame");
    let s = &invocation.settings;
    let get = |k: &str| s[k].as_f64().unwrap();
    PageRect {
        page: s["page"].as_u64().unwrap() as usize,
        left: get("left").min(get("right")),
        bottom: get("bottom").min(get("top")),
        right: get("left").max(get("right")),
        top: get("bottom").max(get("top")),
    }
}

fn same(a: PageRect, b: PageRect) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
    a.page == b.page
        && near(a.left, b.left)
        && near(a.bottom, b.bottom)
        && near(a.right, b.right)
        && near(a.top, b.top)
}

/// The surface point of a point of the page's default user space, by the view as it is now.
fn surface(bench: &Bench, [x, y]: [f64; 2]) -> [f64; 2] {
    let view = &bench.session.views[&bench.window];
    view.area_point(view.shown_point(x, y).unwrap()).unwrap()
}

/// from either corner, and with the view turned by 90° and mirrored, the frame is the same
/// rectangle of the page; 3 pixels are a click; out of the page it is cut; Escape and another
/// page in the middle read nothing.
#[test]
fn the_frame_is_the_rectangle_of_the_page_dragged() {
    let mut bench = Bench::of("drag", &layers_pdf());
    let w = bench.window;
    picked(&mut bench);
    let mut tool = barcode(&bench);
    let tool = tool.as_mut();
    // A rectangle of user space in the window's first block, through the view's device.
    let device = bench.session.views[&w].device().unwrap();
    let back = invert(device).unwrap();
    let [left, top] = apply(back, [points(10.0), points(8.0)]);
    let [right, bottom] = apply(back, [points(40.0), points(30.0)]);
    let rect = PageRect {
        page: 1,
        left: left.min(right),
        bottom: bottom.min(top),
        right: left.max(right),
        top: bottom.max(top),
    };
    for turned in [false, true] {
        if turned {
            bench.run("view.turn.clockwise", json!({}));
            bench.run("view.mirror", json!({}));
            bench.settle();
        }
        let a = surface(&bench, [rect.left, rect.top]);
        let b = surface(&bench, [rect.right, rect.bottom]);
        for (from, to) in [(a, b), (b, a)] {
            let got = framed(&drag(&bench, tool, from, to));
            assert!(same(got, rect), "turned {turned}: {got:?}, not {rect:?}");
        }
    }
    bench.run("view.turn.counterclockwise", json!({}));
    bench.run("view.mirror", json!({}));
    bench.settle();
    let a = surface(&bench, [rect.left, rect.top]);

    // 3 pixels: a click, no command.
    assert_eq!(send(&bench, tool, PointerKind::Down, a), Reply::Handled);
    let by = [a[0] + 3.0, a[1]];
    assert_eq!(send(&bench, tool, PointerKind::Up, by), Reply::Handled);

    // Out of the page: the moving corner stays at its last point on the page, and a frame given
    // past the page's edge is held cut to it.
    let b = surface(&bench, [rect.right, rect.bottom]);
    let corner = {
        let view = &bench.session.views[&w];
        view.area_point([0.5, 0.5]).unwrap()
    };
    let out = corner.map(|side| side - 5000.0);
    assert_eq!(send(&bench, tool, PointerKind::Down, b), Reply::Handled);
    assert_eq!(
        send(&bench, tool, PointerKind::Move, corner),
        Reply::Handled
    );
    assert_eq!(send(&bench, tool, PointerKind::Move, out), Reply::Handled);
    let reply = send(&bench, tool, PointerKind::Up, out);
    let got = framed(&reply);
    let view = &bench.session.views[&w];
    let [l, t, ..] = shown_rect(view, got).unwrap();
    assert!((l - 0.5).abs() < 1e-6 && (t - 0.5).abs() < 1e-6, "{l}, {t}");
    let [x, y] = apply(back, [-100.0, -100.0]);
    let Reply::Run(mut invocation) = reply else {
        panic!("a run")
    };
    let far = |side: f64, other: f64, value: f64| if side < other { value } else { side };
    let s = &mut invocation.settings;
    let (left, right) = (s["left"].as_f64().unwrap(), s["right"].as_f64().unwrap());
    let (bottom, top) = (s["bottom"].as_f64().unwrap(), s["top"].as_f64().unwrap());
    s["left"] = json!(far(left, right, x.min(left)));
    s["right"] = json!(far(right, left, x.min(right)));
    s["top"] = json!(if top > bottom { y.max(top) } else { top });
    s["bottom"] = json!(if bottom > top { y.max(bottom) } else { bottom });
    bench.run(&invocation.id, invocation.settings);
    let view = &bench.session.views[&w];
    let held = bench.session.code_frame(w).unwrap().0.rect;
    let [l, t, ..] = shown_rect(view, held).unwrap();
    assert!(
        l.abs() < 1e-6 && t.abs() < 1e-6,
        "cut at the page's corner: {l}, {t}"
    );
    bench.settle();

    // Escape, then another page, in the middle of a drag: nothing is read.
    let b = surface(&bench, [rect.right, rect.bottom]);
    for page in [false, true] {
        assert_eq!(send(&bench, tool, PointerKind::Down, a), Reply::Handled);
        assert_eq!(send(&bench, tool, PointerKind::Move, b), Reply::Handled);
        if page {
            bench.go(2);
            bench.go(1);
        } else {
            assert_eq!(escape(&bench, tool), Reply::Handled, "the press ends");
        }
        let up = send(&bench, tool, PointerKind::Up, b);
        assert_eq!(up, Reply::Ignored, "another page {page}");
    }
}

/// The marks of the frames of the codes the tool shows.
fn code_frames(bench: &Bench, tool: &dyn Tool) -> Vec<[[f64; 2]; 4]> {
    let mut out = Overlay::default();
    tool.overlay(&ToolView::new(&bench.session, bench.window), &mut out);
    let marks: Vec<Mark> = out.marks;
    marks
        .into_iter()
        .filter_map(|mark| match mark.shape {
            Shape::Frame { corners, .. } => Some(corners),
            _ => None,
        })
        .collect()
}

/// in a copy of `seamless_pdf()` the frame stops at the seam; it is read at home, its
/// answer that of the same frame at home, and its codes' frames stand moved by the copy.
#[test]
fn a_frame_in_a_copy_is_read_at_home() {
    let stub = Arc::new(Stub::default());
    *stub.page.lock().unwrap() = SEAMLESS_PAGE.map(|mm| points(f64::from(mm)));
    let mut bench = Bench::with(stub.clone(), stub, "seamless", &seamless_pdf());
    let w = bench.window;
    bench.session.set_area(w, 900.0, 400.0, 1.0);
    bench.session.set_zoom(w, Zoom::Scale(1.0), None);
    bench.run("repeat.on", json!({ "on": true }));
    bench.settle();
    picked(&mut bench);
    let mut tool = barcode(&bench);
    let tool = tool.as_mut();
    let device = bench.session.views[&w].device().unwrap();
    let back = invert(device).unwrap();
    // Shown millimeters from the page's top left to user space.
    let user = |[x, y]: [f64; 2]| apply(back, [points(x), points(y)]);
    let across = f64::from(SEAMLESS_TRIM[2] - SEAMLESS_TRIM[0]);
    let seam = f64::from(SEAMLESS_TRIM[2]);

    // At home around the first code, then the same in the copy to the right of it.
    let mut answers = Vec::new();
    for shift in [0.0, across] {
        let a = surface(&bench, user([17.0 + shift, 14.0]));
        let b = surface(&bench, user([58.0 + shift, 30.0]));
        let reply = drag(&bench, tool, a, b);
        let Reply::Run(invocation) = reply else {
            panic!("a run")
        };
        bench.run(&invocation.id, invocation.settings);
        bench.settle();
        let (frame, found) = bench.session.code_frame(w).unwrap();
        assert!(matches!(frame.state, FrameState::Read), "{:?}", frame.state);
        let corners: Vec<[[f64; 2]; 4]> = found.codes.iter().map(|code| code.page).collect();
        assert_eq!(corners.len(), 1, "the first code: {shift}");
        answers.push((corners, code_frames(&bench, tool)));
    }
    let [(home, home_marks), (copy, copy_marks)] = <[_; 2]>::try_from(answers).unwrap();
    assert_eq!(home, copy, "the copy's answer is that of the frame at home");
    assert_eq!(home_marks, home, "at home the frames stand on the codes");
    let shift = points(across);
    for (moved, at) in copy_marks.iter().zip(&home) {
        for (m, h) in moved.iter().zip(at) {
            let [x, y] = apply(device, *m);
            let [hx, hy] = apply(device, *h);
            assert!(
                (x - hx - shift).abs() < 1e-3 && (y - hy).abs() < 1e-6,
                "{m:?} {h:?}"
            );
        }
    }

    // A drag from the page itself into the copy to its right stops at the seam.
    let a = surface(&bench, user([30.0, 20.0]));
    let b = surface(&bench, user([seam + 20.0, 40.0]));
    let rect = framed(&drag(&bench, tool, a, b));
    let view = &bench.session.views[&w];
    let [_, _, right, _] = shown_rect(view, rect).unwrap();
    assert!((right - points(seam)).abs() < 1e-3, "{right} at the seam");
}

/// a code found in a frame drawn on a page shown at an angle has its
/// frame and its pop-up where it is. Defect: both moved by what lies between the two pages.
#[test]
fn a_code_is_framed_where_it_is_at_an_angle() {
    let stub = Arc::new(Stub::default());
    *stub.page.lock().unwrap() = SEAMLESS_PAGE.map(|mm| points(f64::from(mm)));
    let mut bench = Bench::with(stub.clone(), stub, "askew", &seamless_pdf());
    let w = bench.window;
    bench.session.set_area(w, 900.0, 700.0, 1.0);
    bench.session.set_zoom(w, Zoom::Scale(1.0), None);
    picked(&mut bench);
    let back = invert(bench.session.views[&w].device().unwrap()).unwrap();
    let corners = [[17.0, 14.0], [58.0, 30.0]].map(|[x, y]| apply(back, [points(x), points(y)]));
    let tilt = ifpdf_view_document::Tilt::of(30_000).expect("within 45 degrees");
    (bench.session).look(w, None, |orientation, _| (orientation, tilt));
    bench.settle();

    let mut tool = barcode(&bench);
    let [a, b] = corners.map(|corner| surface(&bench, corner));
    let Reply::Run(run) = drag(&bench, tool.as_mut(), a, b) else {
        panic!("a run")
    };
    bench.run(&run.id, run.settings);
    bench.settle();
    let (_, found) = bench.session.code_frame(w).unwrap();
    let codes: Vec<[[f64; 2]; 4]> = found.codes.iter().map(|code| code.page).collect();
    assert_eq!(codes.len(), 1, "the first code");
    let tags = tags(&bench, &FrameDrag::new(Finder::BARCODES));
    let boxes: Vec<[[f64; 2]; 4]> = tags.iter().map(|tag| tag.corners).collect();
    for (what, shown) in [
        ("the frame", code_frames(&bench, tool.as_ref())),
        ("the box", boxes),
    ] {
        assert_eq!(shown.len(), 1, "{what}");
        for (one, other) in shown[0].iter().zip(&codes[0]) {
            let off = (one[0] - other[0]).hypot(one[1] - other[1]);
            assert!(off < 1e-6, "{what}: {one:?} for {other:?}");
        }
    }
}

/// The tool and the check of a window.
fn hand(bench: &Bench, window: WindowId) -> (String, Option<&'static str>) {
    let tool = bench.session.tool(window).unwrap_or_default().to_string();
    (tool, bench.session.view(window).and_then(|view| view.check))
}

/// The id of the stand-in's check and of the tool it holds.
const SHELF: &str = "shop.shelf";

/// A module's stand-in: a check of Find that holds a tool of its own, and does nothing.
struct Shelf;

impl wire::Guest for Shelf {
    fn declare(&self) -> wire::Declaration {
        let texts = [("en", "Shelf"), ("ru", "Полка")].map(|(language, name)| wire::TextTable {
            language: language.to_string(),
            ftl: format!(
                "shop = {name}\ncheck-shop-shelf = {name}\n    .menu = {name}\n\
                 tool-shop-shelf = {name}\n    .description = {name}\n"
            ),
        });
        wire::Declaration {
            about: wire::About {
                id: "shop".to_string(),
                version: "1.0".to_string(),
                author: "The Shop".to_string(),
                name: "shop".to_string(),
                about: "shop".to_string(),
            },
            texts: texts.to_vec(),
            tools: vec![wire::ToolDecl {
                id: SHELF.to_string(),
                chord: None,
                icon: wire::Icon::default(),
                toolbar: None,
                shape: wire::PointerShape::Cross,
                aim: false,
                twice: None,
                reads: Vec::new(),
                ..wire::ToolDecl::default()
            }],
            checks: vec![wire::CheckDecl {
                id: SHELF.to_string(),
                group: wire::CheckGroup::Find,
                icon: wire::Icon::default(),
                tool: Some(SHELF.to_string()),
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::CheckStatus { .. } => {
                wire::Response::Text(wire::Text::Plain(String::new()))
            }
            wire::Request::CheckOverlay { .. } | wire::Request::Overlay { .. } => {
                wire::Response::Marks(Vec::new())
            }
            wire::Request::Options { .. } => wire::Response::Content(None),
            wire::Request::Shape { .. } => wire::Response::Shape(wire::PointerShape::Cross),
            _ => wire::Response::Done,
        })
    }
}

/// The real checks, tools and panels and the stand-in's, Tape in the hand of the bench's window; a
/// second window beside it.
fn sections(name: &str) -> (Bench, WindowId) {
    let mut registrar = own();
    (registrar.guest_module(Arc::new(|| Box::new(Shelf)))).expect("the stand-in registers");
    let mut bench = Bench::of_registrar(registrar, name, &inks_pdf(), Stub::default());
    bench.registrar.give_points(&mut bench.session).unwrap();
    let other = bench.session.open_window();
    bench.run("tool.pick", json!({ "id": crate::TAPE }));
    (bench, other)
}

/// The marks of the check on and whether its words stand in the status line.
fn marked(bench: &Bench) -> (usize, bool) {
    let (session, w) = (&bench.session, bench.window);
    let mut out = Overlay::default();
    if let Some(check) = session.check(w) {
        check.overlay(&crate::PanelView::new(session, w), &mut out);
    }
    let said = match session.check_status(w) {
        Some(crate::Text::Plain(text)) => !text.is_empty(),
        Some(crate::Text::Join(parts)) => !parts.is_empty(),
        Some(_) => true,
        None => false,
    };
    (out.marks.len(), said || session.codes_status(w).is_some())
}

/// The check's lines: the tool's button's run, and the heading and the list.
fn lines(bench: &Bench) -> (crate::Invocation, Vec<crate::Content>) {
    let (session, w) = (&bench.session, bench.window);
    let settings = session
        .check(w)
        .unwrap()
        .settings(&crate::PanelView::new(session, w));
    let button = settings.iter().find_map(|line| match line {
        crate::Content::Tool { run, .. } => Some(run.clone()),
        _ => None,
    });
    let kept = settings.iter().filter(|line| {
        matches!(
            line,
            crate::Content::Heading { .. } | crate::Content::List(_)
        )
    });
    (button.expect("the tool's button"), kept.cloned().collect())
}

/// the sections' tools. A section's opening puts its
/// tool in the hand and keeps the one before, its closing gives it back; one rule keeps a tool;
/// the session's own puts move no hand but off the other section's tool; the marks and words go
/// with the tool; a row takes the tool back and reads nothing; a check put on stands in sight; the
/// second window's hand never moves.
#[test]
fn a_section_holds_its_tool() {
    use crate::{COVERAGE, HAND, QUALITY, TAPE};
    let (mut bench, other) = sections("sections");
    let w = bench.window;
    let pick = |bench: &mut Bench, id: &str, on: bool| {
        bench.run("check.pick", json!({ "id": id, "on": on }));
    };
    let tool = |bench: &mut Bench, id: &str| {
        bench.run("tool.pick", json!({ "id": id }));
    };
    let s = |tool: &str, check: Option<&'static str>| (tool.to_string(), check);

    // Opened, switched, closed.
    pick(&mut bench, BARCODES, true);
    assert_eq!(hand(&bench, w), s(crate::BARCODE, Some(BARCODES)));
    pick(&mut bench, SHELF, true);
    assert_eq!(hand(&bench, w), s(SHELF, Some(SHELF)));
    pick(&mut bench, SHELF, false);
    assert_eq!(hand(&bench, w), s(TAPE, None), "the tool before given back");

    // Another tool picked: the section stays, the frame goes; closed, the hand stays.
    pick(&mut bench, BARCODES, true);
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    bench.settle();
    assert_eq!(bench.framed().0, "Read");
    tool(&mut bench, HAND);
    assert_eq!(hand(&bench, w), s(HAND, Some(BARCODES)));
    assert_eq!(bench.framed().0, "none", "the frame gone");
    pick(&mut bench, BARCODES, false);
    assert_eq!(hand(&bench, w), s(HAND, None), "the tool picked stays");

    // One rule: the button keeps the tool it replaced.
    tool(&mut bench, TAPE);
    pick(&mut bench, BARCODES, true);
    tool(&mut bench, HAND);
    let (button, _) = lines(&bench);
    bench.run(&button.id, button.settings);
    assert_eq!(hand(&bench, w), s(crate::BARCODE, Some(BARCODES)));
    pick(&mut bench, BARCODES, false);
    assert_eq!(
        hand(&bench, w),
        s(HAND, None),
        "the tool the button replaced"
    );

    // The session's put over the stand-in's tool gives the kept tool back, the frame read and held.
    bench.open("sections-shelf", &inks_pdf());
    tool(&mut bench, TAPE);
    pick(&mut bench, SHELF, true);
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    bench.settle();
    assert_eq!(hand(&bench, w), s(TAPE, Some(BARCODES)));
    assert_eq!(bench.framed().0, "Read", "the frame just read held");

    // `tool.pick` of a section's tool puts its check on in place of another.
    pick(&mut bench, BARCODES, false);
    tool(&mut bench, TAPE);
    pick(&mut bench, COVERAGE, true);
    tool(&mut bench, SHELF);
    assert_eq!(hand(&bench, w), s(SHELF, Some(SHELF)));
    pick(&mut bench, COVERAGE, true);
    assert_eq!(hand(&bench, w), s(TAPE, Some(COVERAGE)));

    // The session's put with no check: the hand stays.
    bench.open("sections-hand", &inks_pdf());
    tool(&mut bench, HAND);
    pick(&mut bench, COVERAGE, false);
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    bench.settle();
    assert_eq!(hand(&bench, w), s(HAND, Some(BARCODES)));
    assert_eq!(bench.framed().0, "Read");

    // The section opened and its tool picked read nothing.
    pick(&mut bench, BARCODES, false);
    bench.open("sections-opened", &inks_pdf());
    let from = bench.stub.count();
    pick(&mut bench, BARCODES, true);
    tool(&mut bench, HAND);
    tool(&mut bench, crate::BARCODE);
    bench.settle();
    assert_eq!(bench.stub.count(), from, "nothing asked");

    // The marks and words go with the tool and come back with the button and with a row.
    bench.frame_page();
    bench.run("barcodes.clear", json!({}));
    let (marks, said) = marked(&bench);
    assert!(marks > 0 && said, "{marks} {said}");
    let (button, kept) = lines(&bench);
    tool(&mut bench, HAND);
    assert_eq!(marked(&bench), (0, false), "another tool: neither");
    assert_eq!(lines(&bench).1, kept, "the heading and the list kept");
    bench.run(&button.id, button.settings.clone());
    assert_eq!(marked(&bench), (marks, true), "the button: both back");
    tool(&mut bench, HAND);
    bench.run("barcodes.show", json!({ "row": 1 }));
    assert_eq!(hand(&bench, w), s(crate::BARCODE, Some(BARCODES)));
    assert_eq!(marked(&bench).0, marks, "a row: the marks back");
    pick(&mut bench, BARCODES, false);
    assert_eq!(hand(&bench, w), s(HAND, None), "the row kept Hand");

    // A row of another page reads nothing.
    bench.open("sections-row", &inks_pdf());
    bench.go(2);
    bench.frame_page();
    bench.go(1);
    bench.settle();
    pick(&mut bench, BARCODES, true);
    tool(&mut bench, HAND);
    let from = bench.stub.count();
    bench.run("barcodes.show", json!({ "row": 1, "page": 2 }));
    bench.settle();
    assert_eq!(bench.session.views[&w].page, 2);
    assert_eq!(bench.stub.count(), from, "no read asked");

    // A check put on stands in sight, the side panel shown and Quality Control unfolded.
    for check in [COVERAGE, BARCODES] {
        bench.run("window.side", json!({ "shown": false }));
        bench.run(
            "window.section.fold",
            json!({ "id": QUALITY, "folded": true }),
        );
        pick(&mut bench, check, true);
        let arrangement = bench.session.arrangement(w).unwrap();
        let section = arrangement.layout.sections.iter().find(|x| x.id == QUALITY);
        let shown = section.is_some_and(|x| x.open && !x.folded);
        assert!(arrangement.layout.side && shown, "{check}");
    }

    assert_eq!(hand(&bench, other), s(HAND, None), "window 2 unchanged");
}

/// The pop-ups of the frame held in the bench's window, as its drag gives them.
fn tags(bench: &Bench, drag: &FrameDrag) -> Arc<[Tag]> {
    let view = ToolView::new(&bench.session, bench.window);
    drag.tags(&view).expect("a frame held")
}

/// Barcodes at work in another window leaves the pop-ups of this one as they are, equal ones the
/// same: new ones would lose the hover under a pointer at rest.
#[test]
fn another_window_leaves_the_pop_ups() {
    let (mut bench, other) = sections("sections-tags");
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    bench.settle();
    assert_eq!(bench.framed().1.len(), 1, "a code read");
    let drag = FrameDrag::new(Finder::BARCODES);
    let before = tags(&bench, &drag);
    let window = std::mem::replace(&mut bench.window, other);
    bench.run("barcodes.rows", json!({ "all": true }));
    bench.window = window;
    let after = tags(&bench, &drag);
    assert!(Arc::ptr_eq(&before, &after), "the same pop-ups");
}

/// The message of the layers off in a text, its number.
fn layers_off(content: &Content) -> Option<&str> {
    match content {
        Content::Label(Text::Message { key, args })
        | Content::Note(Text::Message { key, args }) => {
            let of = *key == crate::TextKey::message("codes-layers-off");
            of.then(|| args.first().map(|(_, n)| n.as_str())).flatten()
        }
        _ => None,
    }
}

/// A frame that finds nothing names the layers off in its window, once they are known: in its
/// pop-up, which the end of the census alone brings up to date, and under the list with the pop-ups
/// off.
#[test]
fn a_frame_that_finds_nothing_names_the_layers_off() {
    let mut bench = Bench::of("frame-layers-off", &layers_pdf());
    let w = bench.window;
    let id = bench.session.views[&w].document.expect("a document");
    let known = bench.session.info.insert(id, InfoState::Reading);
    bench.frame([2.0, 2.0, 8.0, 6.0]);
    bench.settle();
    assert_eq!(bench.framed(), ("Read".to_string(), Vec::new()));
    let drag = FrameDrag::new(Finder::BARCODES);
    // The number under "No barcode found", which stands first and with nothing else.
    let said = |bench: &Bench| {
        let tags = tags(bench, &drag);
        let [Tag { rows, .. }] = &*tags else {
            panic!("one pop-up: {tags:?}");
        };
        let Content::List(rows) = rows else {
            panic!("its lines: {rows:?}");
        };
        let none = Content::Label(Text::Key(crate::TextKey::message("codes-none-frame")));
        assert_eq!(rows.first(), Some(&none));
        let off: Vec<_> = rows[1..].iter().map(layers_off).collect();
        off.into_iter()
            .map(|n| n.expect("no other line").to_string())
            .collect::<Vec<_>>()
    };
    assert!(said(&bench).is_empty(), "before the census");
    bench.session.info.insert(id, known.expect("the census"));
    // Deutsch, Dieline and Old version; Notes does not count.
    assert_eq!(said(&bench), ["3"]);
    bench.layer_named("Artwork", false);
    bench.settle();
    assert_eq!(said(&bench), ["4"]);
    bench.run("layer.all", json!({}));
    bench.settle();
    assert!(said(&bench).is_empty(), "all shown");
    bench.run("layer.all", json!({}));
    bench.run("barcodes.popups", json!({ "on": false }));
    bench.settle();
    let settings = (bench.barcodes).settings(&PanelView::new(&bench.session, w));
    let list = settings.iter().find_map(|line| match line {
        Content::List(rows) => rows.last(),
        _ => None,
    });
    assert_eq!(list.and_then(layers_off), Some("4"));

    // The status line says both, and the list of the command counts the layers.
    let status = |bench: &Bench| {
        let said = bench.session.codes_status(w).expect("the frame's words");
        ["status-frame-none", "codes-layers-off", "\"4\""]
            .map(|part| format!("{said:?}").contains(part))
    };
    assert_eq!(status(&bench), [true; 3]);
    assert_eq!(bench.list()["layers_off"], 4);
    bench.run("layer.all", json!({}));
    bench.settle();
    assert_eq!(status(&bench), [true, false, false]);
    assert_eq!(bench.list()["layers_off"], 0);
}
