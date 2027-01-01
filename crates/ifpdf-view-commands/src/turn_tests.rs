//! Tabs of one window: what a turn leaves, what goes along
//! with it and what a hidden tab does not ask.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ifpdf_view_document::testing::inks_pdf;
use serde_json::{Value, json};

use super::super::Kind;
use super::super::held_frame::Finder;
use super::{A4, Bench, Folder, Stub, pdf};
use crate::extension::{Content, PageRect, Panel, PanelSpec, PanelView};
use crate::{Around, BARCODE, COVERAGE, HAND, Icon, METER, Mode, Pressure, Session, WindowId};

#[path = "panes_tests.rs"]
mod panes;

impl Bench {
    /// A turn whose picture is on the screen, as the application shows it in the same round.
    fn turn(&mut self, tab: WindowId) -> bool {
        let turned = self.session.turn(tab);
        self.session.refreshed();
        turned
    }

    fn run_tab(&mut self, tab: WindowId, id: &str, settings: Value) {
        self.window = tab;
        self.run(id, settings);
    }
}

/// Two documents of inks in one row, each drawn: the first is shown.
fn two(stub: &Arc<Stub>, folder: &Folder, file: &[u8]) -> (Bench, [WindowId; 2]) {
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_rest(Duration::ZERO);
    let a = bench.window;
    bench.session.set_area(a, 800.0, 600.0, 1.0);
    bench.open(&folder.file("a.pdf", file));
    bench.drain(stub);
    let b = bench.session.open_tab(a);
    bench.window = b;
    bench.open(&folder.file("b.pdf", file));
    bench.drain(stub);
    bench.window = a;
    (bench, [a, b])
}

fn drawer(bench: &mut Bench, tab: WindowId, panel: Option<&str>) {
    let open = bench.session.arrange(tab, |arrangement, _| {
        arrangement.drawer = panel.map(str::to_string);
        Ok(())
    });
    open.expect("the drawer");
}

fn check(session: &Session, tab: WindowId) -> Option<&'static str> {
    session.view(tab).and_then(|view| view.check())
}

/// what stands on the page is each document's, the panels round it and the hand are the row's.
#[test]
fn a_turn_keeps_the_documents_apart_and_the_window_one() {
    let folder = Folder::new("turn-keeps");
    let stub = Stub::inks();
    let (mut bench, [a, b]) = two(&stub, &folder, &inks_pdf());
    bench.run_tab(a, "view.zoom.set", json!({ "scale": 2.0 }));
    bench.run_tab(a, "ink.visible", json!({ "ink": "Cyan", "on": false }));
    let point = json!({ "page": 1, "x": 100.0, "y": 100.0 });
    bench.run_tab(a, "meter.point", point);
    bench.drain(&stub);
    let seen = |s: &Session, tab: WindowId| {
        let view = s.view(tab).expect("a view");
        let held = format!("{:?}", view.meter.mark);
        let inks = format!("{:?}", view.shown_inks());
        (view.page(), view.zoom(), view.origin(), inks, held)
    };
    let first = seen(&bench.session, a);
    assert!(bench.turn(b) && !bench.turn(b));
    let second = seen(&bench.session, b);
    assert!(first.1 != second.1 && first.3 != second.3 && first.4 != second.4);

    drawer(&mut bench, b, Some(crate::PAGES));
    bench.run_tab(
        b,
        "window.width",
        json!({ "place": "side", "width": 333.0 }),
    );
    let arranged = bench.session.arrangement(b).cloned();
    assert_ne!(arranged.as_ref(), Some(&crate::Arrangement::defaults(&[])));
    bench.turn(a);
    bench.drain(&stub);
    assert_eq!(bench.session.arrangement(a), arranged.as_ref());
    assert_eq!(
        [seen(&bench.session, a), seen(&bench.session, b)],
        [first.clone(), second]
    );

    // A window of its own takes all of it along, the panels as a copy.
    assert!(bench.session.move_tab(a, None, None));
    assert!(!bench.session.hidden(a) && !bench.session.hidden(b));
    assert_eq!(seen(&bench.session, a), first);
    assert_eq!(bench.session.arrangement(a), arranged.as_ref());
    drawer(&mut bench, a, None);
    assert_eq!(bench.session.arrangement(b), arranged.as_ref());
    assert!(bench.session.command_available(a, "window.arrange.side"));
    assert!(bench.session.merge_windows(b));
    assert_eq!(bench.session.tabs(b), [b, a]);
    assert!(bench.session.hidden(a));
    assert!(
        !bench.session.command_available(b, "window.arrange.side"),
        "one window"
    );
}

/// the hand is the row's, and a turn is no pick.
#[test]
fn the_tool_and_the_check_go_along_with_a_turn() {
    let folder = Folder::new("turn-hand");
    let stub = Stub::inks();
    let (mut bench, [a, b]) = two(&stub, &folder, &inks_pdf());
    let s = |bench: &Bench, tab| bench.session.tool(tab).map(str::to_string);
    (bench.registrar.give_points(&mut bench.session)).expect("View's points");
    bench.run("tool.pick", json!({ "id": METER }));
    // The hidden document could not have it: the row keeps it.
    let gate: crate::ToolGate = Arc::new(move |_, window| window != b);
    bench.session.set_gates([(METER, gate)].into());
    bench.session.poll(&bench.jobs);
    assert_eq!(s(&bench, b).as_deref(), Some(METER));
    bench.session.set_gates([].into());

    bench.run("check.pick", json!({ "id": COVERAGE, "on": true }));
    bench.turn(b);
    assert_eq!(check(&bench.session, b), Some(COVERAGE));
    bench.run_tab(b, "check.pick", json!({ "id": COVERAGE, "on": false }));
    bench.turn(a);
    assert_eq!(check(&bench.session, a), None);

    // `b` in outlines keeps them, and the row the check.
    let outlines = |session: &mut Session, tab, on: bool| {
        let id = crate::WIREFRAME.as_str();
        session.set_mode(tab, if on { Mode::Of(id) } else { Mode::Preview });
    };
    bench.turn(b);
    outlines(&mut bench.session, b, true);
    bench.turn(a);
    bench.run_tab(a, "check.pick", json!({ "id": COVERAGE, "on": true }));
    bench.turn(b);
    let view = bench.session.view(b).expect("a view");
    assert_eq!(
        (view.mode.id(), view.check()),
        (crate::WIREFRAME.as_str(), None)
    );
    outlines(&mut bench.session, b, true);
    bench.turn(a);
    assert_eq!(
        check(&bench.session, a),
        Some(COVERAGE),
        "a mode set where it was off"
    );
    bench.turn(b);
    outlines(&mut bench.session, b, false);
    assert_eq!(
        check(&bench.session, b),
        Some(COVERAGE),
        "only the mode kept it off"
    );
    // Its extension goes while the tab in outlines is shown.
    outlines(&mut bench.session, b, true);
    bench.turn(a);
    bench.run_tab(a, "check.pick", json!({ "id": COVERAGE, "on": true }));
    bench.turn(b);
    bench.session.give_way(|id| id == COVERAGE);
    bench.turn(a);
    assert_eq!(
        [check(&bench.session, a), check(&bench.session, b)],
        [None; 2]
    );

    // A section's tool in hand and the side panel put away: a turn leaves it away.
    bench.run("tool.pick", json!({ "id": BARCODE }));
    let side = bench.session.arrange(a, |arrangement, _| {
        arrangement.side = false;
        Ok(())
    });
    side.expect("the side panel");
    let rect = PageRect {
        page: 1,
        left: 60.0,
        bottom: 60.0,
        right: 200.0,
        top: 200.0,
    };
    let codes = Finder::BARCODES;
    bench.session.hold_frame(a, codes, rect).expect("a frame");
    _ = bench.session.take_arrangement_change();
    bench.turn(b);
    assert_eq!(s(&bench, b).as_deref(), Some(BARCODE));
    assert!(bench.session.arrangement(b).is_some_and(|a| !a.layout.side));
    assert_eq!(bench.session.take_arrangement_change(), None);
    bench.run_tab(b, "tool.pick", json!({ "id": HAND }));
    bench.turn(a);
    assert_eq!(s(&bench, a).as_deref(), Some(HAND));
    let view = bench.session.view(a).expect("a view");
    assert!(view.held_frame.frame.is_some(), "it is its document's");

    // A tab shown in a window of its own moves into another: it has the check of that one at once.
    outlines(&mut bench.session, b, false);
    for on in [true, false] {
        assert!(bench.session.move_tab(b, None, None));
        bench.run_tab(a, "check.pick", json!({ "id": COVERAGE, "on": on }));
        bench.run_tab(b, "check.pick", json!({ "id": COVERAGE, "on": !on }));
        assert_ne!(check(&bench.session, a), check(&bench.session, b));
        assert!(bench.session.move_tab(b, Some(a), None));
        assert!(!bench.session.hidden(b));
        let moved = check(&bench.session, b);
        assert_eq!(moved, on.then_some(COVERAGE));
        bench.turn(a);
        assert_eq!(check(&bench.session, a), moved);
    }
}

/// The place among the windows in front, and the tab shown after a closing.
#[test]
fn a_hidden_tab_is_in_front_before_the_one_shown() {
    let folder = Folder::new("turn-front");
    let stub = Stub::new(A4, false);
    let (mut bench, [a, b]) = two(&stub, &folder, &pdf(&[[595, 842]]));
    let own = bench.session.open_window();
    let c = bench.session.open_tab(b);
    assert_eq!(bench.session.tabs(a), [a, b, c]);
    assert_eq!(bench.session.windows_by_front(), [b, c, a, own]);
    bench.session.set_front(a);
    bench.turn(c);
    assert_eq!(bench.session.windows_by_front(), [b, own, a, c]);
    assert!(bench.session.close_window(c));
    assert_eq!(bench.session.shown_tab(b), Some(a));
    assert_eq!(bench.session.windows_by_front(), [b, own, a]);
    assert!(bench.session.close_window(own) && bench.session.rows().len() == 1);
}

/// a tab left while it draws begins nothing more, wakes nobody, and has its picture at once when
/// it is shown again.
#[test]
fn a_hidden_tab_asks_nothing() {
    let folder = Folder::new("turn-quiet");
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    (bench.registrar.give_points(&mut bench.session)).expect("the finders");
    bench.session.set_rest(Duration::ZERO);
    bench.session.set_around(Around::One);
    let a = bench.window;
    bench.session.set_area(a, 800.0, 600.0, 1.0);
    let path = folder.file("a.pdf", &pdf(&[[595, 842]; 3]));
    bench.open(&path);
    bench.drain(&stub);
    let b = bench.session.open_tab(a);
    bench.window = b;
    // An opening in a hidden tab ends, and it draws nothing.
    let calls = stub.calls();
    bench.open(&folder.file("b.pdf", &pdf(&[[595, 842]])));
    bench.drain(&stub);
    assert_eq!(bench.view().document_name(), Some("b.pdf"));
    assert!(bench.view().shown().is_none() && stub.calls() == calls);

    // `a` is left amid a picture, with a frame that is read.
    bench.run_tab(a, "view.zoom.set", json!({ "scale": 3.0 }));
    bench.poll_until(|_| stub.calls() > calls);
    let picture = bench.view().shown().cloned().expect("a picture");
    let rect = PageRect {
        page: 1,
        left: 60.0,
        bottom: 60.0,
        right: 200.0,
        top: 200.0,
    };
    let codes = Finder::BARCODES;
    // A row of Messages was shown, too: its frame would blink.
    bench.session.set_reduced_motion(|| false);
    let by = crate::Invocation::bare("barcodes.show");
    bench.session.show_place(a, None, rect, by);
    bench.session.hold_frame(a, codes, rect).expect("a frame");
    assert!(bench.session.tool_reads(), "a frame is read");
    bench.turn(b);
    let pages = |job: &super::super::Running| {
        job.window == a && !matches!(job.kind, Kind::Host) && job.log.stop.is_none()
    };
    assert!(
        !bench.session.running.iter().any(pages),
        "its jobs are stopped"
    );
    assert!(!bench.session.tool_reads(), "its frame holds nobody back");
    let begun = stub.calls();
    bench.window = b;
    bench.drain(&stub);
    assert!(bench.view().shown().is_some(), "the one shown is drawn");
    let start = crate::hang_tests::start();
    while bench
        .session
        .wake_at()
        .is_some_and(|at| at > Instant::now())
    {
        bench.session.poll(&bench.jobs);
        start.check("no wake is left");
    }
    bench.drain(&stub);
    assert_eq!(bench.session.wake_at(), None);
    let of_b = |index: usize| stub.call(index).0 == 1 && stub.call(index).1 == bench.view().ppi();
    assert!((begun..stub.calls()).all(of_b), "a call of the hidden tab");

    // The same picture at once.
    let calls = stub.calls();
    bench.turn(a);
    bench.window = a;
    let there = bench.view().shown().expect("the picture it had");
    assert!(Arc::ptr_eq(there, &picture) && stub.calls() == calls);
    bench.session.poll(&bench.jobs);
    let there = bench.view().shown().expect("until the new one");
    assert!(Arc::ptr_eq(there, &picture));
    let ppi = bench.view().ppi();
    bench.drain(&stub);
    assert_eq!(bench.view().shown().map(|image| image.ppi), Some(ppi));

    // With its tiles gone it is drawn again, and no rougher picture comes before the new one.
    let picture = bench.view().shown().cloned().expect("a picture");
    assert!(!bench.view().shown_quick, "sharp");
    bench.turn(b);
    drop(bench.session.cache.trim_later());
    let calls = stub.calls();
    bench.turn(a);
    let start = crate::hang_tests::start();
    while Arc::ptr_eq(bench.view().shown().expect("a picture"), &picture) {
        start.check("the new picture");
        stub.open_all();
        bench.session.poll(&bench.jobs);
    }
    assert!(stub.calls() > calls && !bench.view().shown_quick);
}

/// a hidden tab goes along with the one it is linked with, and asks nothing.
#[test]
fn a_hidden_tab_follows_its_link() {
    let folder = Folder::new("turn-link");
    let stub = Stub::new(A4, false);
    let (mut bench, [a, b]) = two(&stub, &folder, &pdf(&[[595, 842]; 3]));
    bench.run("view.link", json!({ "window": b.0 }));
    bench.run("view.zoom.set", json!({ "scale": 3.0 }));
    bench.run("view.page.go", json!({ "page": 2 }));
    bench.session.pan(a, -120.0, -80.0);
    bench.drain(&stub);
    let place = |s: &Session, tab: WindowId| {
        let view = s.view(tab).expect("a view");
        (view.page(), view.scale(), view.origin())
    };
    assert!(
        bench
            .session
            .view(b)
            .is_some_and(|view| view.shown().is_none())
    );
    let first = place(&bench.session, a);
    bench.turn(b);
    assert_eq!(place(&bench.session, b), first);
    assert_eq!(first.0, 2);
}

/// a tab opened hidden waits for its level until somebody waits for it, holds up neither the
/// level of the tab shown nor its small pages, and a turn away ends no wait.
#[test]
fn a_hidden_tab_waits_until_it_is_shown() {
    let (open, setup) = (crate::Prepare::Open, (A4, 520.0, 64, true));
    let file = pdf(&[[595, 842]; 6]);
    let make = |stub: Arc<Stub>| -> Arc<dyn ifpdf_view_drawing::Render> { stub };
    let (mut bench, stub, folder, _store) =
        super::prepare_sized("turn-level", open, setup, &file, make, |_| {});
    bench.session.set_rest(Duration::ZERO);
    let a = bench.window;
    let ends = |bench: &mut Bench, stub: &Stub, tab: WindowId| {
        let start = crate::hang_tests::start();
        while bench.session.waiting(tab) {
            stub.open_all();
            bench.session.poll(&bench.jobs);
            start.check("the wait ends");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    ends(&mut bench, &stub, a);
    bench.drain(&stub);
    let c = bench.session.open_tab(a);
    bench.window = c;
    bench.open(&folder.file("c.pdf", &pdf(&[[595, 842]])));
    bench.drain(&stub);
    assert!(bench.session.waiting(c), "nobody has looked at it");
    let calls = stub.calls();

    // The one shown goes on, with the small pages of the row's drawer: of `a` alone.
    drawer(&mut bench, a, Some(crate::PAGES));
    for tab in [a, c] {
        let near = crate::Near {
            pages: 1..=1,
            cells: 1..=1,
            scale: 1.0,
        };
        bench.session.set_near(tab, near);
    }
    let near: Vec<WindowId> = (bench.session.nears().iter()).map(|near| near.0).collect();
    assert_eq!(near, [a]);
    bench.run_tab(a, "view.page.go", json!({ "page": 6 }));
    bench.drain(&stub);
    let (_, high) = super::level_ppis(&bench);
    let of = |index: usize| (stub.call(index).0, stub.call(index).1) == (6, high);
    assert!((calls..stub.calls()).any(of), "its level");

    bench.turn(c);
    assert!(bench.session.waiting(c));
    bench.turn(a);
    super::polls(&mut bench);
    assert!(bench.session.waiting(c), "a turn away ends no wait");
    bench.turn(c);
    let calls = stub.calls();
    ends(&mut bench, &stub, c);
    let of = |index: usize| (stub.call(index).0, stub.call(index).1) == (1, high);
    assert!((calls..stub.calls()).any(of), "its level is drawn");
}

/// a repeat that waits for its ink waits for it no more once its tab is hidden, and a reload
/// goes on there: a person asked for it.
#[test]
fn a_hidden_tab_reads_no_ink_and_ends_its_reload() {
    use super::breaks::settle;
    use ifpdf_view_document::testing::staggered_pdf;
    let folder = Folder::new("turn-reads");
    let mut bench = Bench::new(Arc::new(ifpdf_view_drawing::EngineRender), 2);
    super::inks::points(&mut bench);
    let a = bench.window;
    bench.session.set_area(a, 480.0, 320.0, 1.0);
    let path = folder.file("staggered.pdf", &staggered_pdf());
    bench.open(&path);
    settle(&mut bench);
    bench.run("repeat.on", json!({}));
    settle(&mut bench);
    let b = bench.session.open_tab(a);
    bench.run("repeat.stagger", json!({ "on": true, "ink": "Die cut" }));
    bench.turn(b);
    settle(&mut bench);
    let cut = |bench: &Bench| bench.view().repetition().and_then(|repeat| repeat.cut);
    assert!(cut(&bench).is_none() && bench.session.die_jobs.is_empty());
    assert_eq!(bench.session.wake_at(), None);

    let before = bench.view().document;
    let mut version = staggered_pdf();
    version.extend_from_slice(b"% another version\n");
    std::fs::write(&path, version).expect("the file written again");
    let runs = |bench: &Bench, kind| bench.session.running.iter().any(|job| job.kind == kind);
    bench.run("file.reload", json!({}));
    // The file is read first. A job that runs is ended by a poll alone, and a turn is none.
    let start = crate::hang_tests::start();
    while !runs(&bench, Kind::Reload) {
        start.check("the file is read");
        bench.session.poll(&bench.jobs);
    }
    bench.turn(a);
    bench.turn(b);
    settle(&mut bench);
    assert_ne!(bench.view().document, before, "reloaded");
    bench.turn(a);
    settle(&mut bench);
    assert!(cut(&bench).is_some(), "read once it is shown");

    // So does an opening begun while the tab was shown.
    bench.open(&folder.file("next.pdf", &pdf(&[[595, 842]])));
    assert!(runs(&bench, Kind::Opening));
    bench.turn(b);
    settle(&mut bench);
    assert_eq!(bench.view().document_name(), Some("next.pdf"));
}

/// of the hidden tabs' pictures the limit keeps those shown last, and critical pressure none;
/// the grounds stay.
#[test]
fn the_tab_shown_longest_ago_gives_its_picture_up() {
    let folder = Folder::new("turn-limit");
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_rest(Duration::ZERO);
    let first = bench.window;
    bench.session.set_area(first, 800.0, 600.0, 1.0);
    let mut tabs = vec![first];
    for _ in 1..4 {
        let last = tabs[tabs.len() - 1];
        tabs.push(bench.session.open_tab(last));
    }
    let [a, b, c, d] = tabs[..] else {
        panic!("four tabs");
    };
    for tab in [c, a, d, b] {
        bench.turn(tab);
        bench.window = tab;
        let name = format!("{}.pdf", tab.0);
        bench.open(&folder.file(&name, &pdf(&[[595, 842]])));
        bench.drain(&stub);
        bench.run("view.zoom.set", json!({ "scale": 3.0 }));
        bench.drain(&stub);
    }
    let has = |bench: &Bench| {
        [a, b, c, d].map(|tab| {
            let view = &bench.session.views[&tab];
            (view.shown().is_some(), view.ground.image.is_some())
        })
    };
    assert_eq!(has(&bench), [(true, true); 4]);
    let bytes = |tab: WindowId| {
        bench.session.views[&tab]
            .shown()
            .map(|it| it.rgba.len() as u64)
    };
    let two = bytes(a)
        .zip(bytes(d))
        .map(|(a, d)| a + d)
        .expect("pictures");
    bench.session.set_hidden_limit(two);
    bench.session.poll(&bench.jobs);
    let left = [(true, true), (true, true), (false, true), (true, true)];
    assert_eq!(has(&bench), left, "the third was shown longest ago");
    bench.session.on_pressure(Pressure::Critical);
    let left = [(false, true), (true, true), (false, true), (false, true)];
    assert_eq!(has(&bench), left, "the one shown keeps its own");
    // It draws anew when it is shown.
    bench.turn(c);
    bench.window = c;
    bench.drain(&stub);
    assert!(bench.view().shown().is_some());
}

/// A drawer to work in, of nobody's guest: it gives an arrangement the column.
struct Worked;

impl Panel for Worked {
    fn spec(&self) -> PanelSpec {
        PanelSpec::drawer("view.worked", Icon::NONE).worked_in()
    }

    fn content(&self, _: &PanelView<'_>) -> Content {
        Content::List(Vec::new())
    }
}

/// what fills a drawer goes by the one that stands, with nothing stored too.
#[test]
fn what_fills_a_drawer_goes_by_the_one_that_stands() {
    use crate::panels::OBJECTS;
    let folder = Folder::new("turn-stands");
    let stub = Stub::inks();
    let file = folder.file("stands.pdf", &inks_pdf());
    type Reads = fn(&Session, WindowId) -> bool;
    let readers: [(&str, Reads); 3] = [
        (crate::PAGES, |session, window| session.pages_open(window)),
        (OBJECTS, |session, window| {
            session.objects_key(window).is_some()
        }),
        (crate::MESSAGES, |session, window| {
            session.messages_open(window)
        }),
    ];
    for (first, reads) in readers {
        let mut bench = Bench::new(stub.clone(), 2);
        bench.registrar.panel(Box::new(Worked)).expect("registers");
        bench
            .registrar
            .give_points(&mut bench.session)
            .expect("they hold");
        let drawers = bench
            .session
            .panels()
            .iter()
            .filter(|panel| panel.is_drawer());
        let hidden = drawers
            .map(|panel| panel.id.to_string())
            .filter(|id| id != first && id != "view.worked");
        let hidden = hidden.collect();
        bench
            .registrar
            .arrangement("view.work", hidden)
            .expect("registers");
        bench
            .registrar
            .give_points(&mut bench.session)
            .expect("they hold");
        bench.open(&file);
        bench.drain(&stub);
        let window = bench.window;
        assert!(
            !reads(&bench.session, window),
            "{first} in the usual arrangement"
        );
        bench.session.words.insert(window, "view.work");
        bench.drain(&stub);
        assert_eq!(
            bench.session.layout(window).expect("its layout").drawer,
            None
        );
        assert!(reads(&bench.session, window), "{first}");
    }
}

/// New Tab with no window, in an empty one, on one document, with an empty tab there already
/// and on two documents. Defects: a second empty tab, an empty one beside an empty window, the tab
/// at the end of the row and not right of the one shown.
#[test]
fn a_new_tab_is_empty_and_one() {
    const NEW: &str = "window.tab.new";
    let folder = Folder::new("turn-new-tab");
    let stub = Stub::inks();
    let mut bench = Bench::new(stub.clone(), 2);
    let mut cx = crate::RunContext::new(&mut bench.session, None, &bench.jobs);
    let refused = (bench.registrar.registry()).run_json(&mut cx, NEW, json!({}));
    assert_eq!(refused.expect_err("no window").code, "command.window");

    let a = bench.window;
    assert!(!bench.session.command_available(a, NEW), "gray");
    bench.run(NEW, json!({}));
    assert_eq!(bench.session.tabs(a), [a], "an empty window");

    let (mut bench, [a, b]) = two(&stub, &folder, &inks_pdf());
    bench.session.close_window(b);
    assert!(bench.session.command_available(a, NEW));
    bench.run(NEW, json!({}));
    let [first, empty] = bench.session.tabs(a)[..] else {
        panic!("two tabs");
    };
    assert_eq!((first, bench.session.shown_tab(a)), (a, Some(empty)));
    assert!(bench.session.is_empty(empty));
    bench.run_tab(empty, NEW, json!({}));
    assert_eq!(bench.session.shown_tab(a), Some(empty), "shown already");
    bench.turn(a);
    bench.run_tab(a, NEW, json!({}));
    assert_eq!(bench.session.tabs(a), [a, empty], "the one there is");
    assert_eq!(bench.session.shown_tab(a), Some(empty));

    let (mut bench, [a, b]) = two(&stub, &folder, &inks_pdf());
    bench.run_tab(a, NEW, json!({}));
    let shown = bench.session.shown_tab(a).expect("a tab");
    assert_eq!(bench.session.tabs(a), [a, shown, b]);
    assert!(bench.session.is_empty(shown));
}
