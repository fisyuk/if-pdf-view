//! the canvases over the pages of several panes, and what ends a
//! press and a part.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use ifpdf_view_commands::Periods;
use ifpdf_view_extension::canvas::Over;

use super::mouse::{Boards, IN, MAIN, MIDDLE, NOTHING, Rig, bordered, told};
use super::*;
use crate::testing::{pump, rect};
use crate::view::tests::{File, Stub, three_pages};

/// The board of each document window.
#[derive(Clone, Default)]
struct ByWindow(Arc<Mutex<BTreeMap<u64, Board>>>);

impl ByWindow {
    fn of(&self, window: SessionId) -> Board {
        let mut boards = self.0.lock().expect("whole");
        boards.entry(window.0).or_insert_with(bordered).clone()
    }

    /// A window whose every page has a board of its own.
    fn rig(&self, name: &str, file: &File) -> Rig {
        let own = self.clone();
        let boards: Boards = Box::new(move |at| own.of(at.window));
        Rig::of(name, Arc::new(Stub), file, vec![("cover", boards)])
    }
}

fn at_page(board: &Board) -> PageAt {
    board.told().page.expect("there is a page")
}

fn over(rig: &Rig) -> Vec<WidgetId> {
    crate::frame::canvases(&rig.bench.state).collect()
}

/// Each pane has a part of its own with its own map, and a press in the one that is not active makes
/// it active: what the press runs goes to its document.
#[test]
fn each_pane_has_its_own_canvas() {
    let boards = ByWindow::default();
    let files = ["pane-a", "pane-b"].map(|name| File::new(name, &three_pages()));
    let mut rig = boards.rig("canvas-of-a-pane", &files[0]);
    rig.bench.open_tab(files[1].path());
    rig.run("window.panes", json!({ "count": 2 }));
    let active = rig.bench.window;
    let panes = rig.bench.shell.session().panes(active).to_vec();
    assert_eq!(panes.len(), 2);
    for (pane, window) in panes.iter().enumerate() {
        let surface = rect(&rig.bench, rig.bench.state.bodies()[pane].surface);
        let page = at_page(&boards.of(*window));
        assert_eq!(page.seen, [surface.x0, surface.y0, surface.x1, surface.y1]);
        // The page's middle is in its own pane.
        let middle = Affine::new(page.map) * Point::new(150.0, 200.0);
        assert!(surface.contains(middle), "{middle:?} in {surface:?}");
    }

    let pane = panes.iter().position(|window| *window != active);
    let pane = pane.expect("another pane");
    let other = boards.of(panes[pane]);
    let (here, there) = (boards.of(active), other);
    told(&here);
    told(&there);
    let from = in_window(&rig.bench.harness, rig.canvas(pane, 0), IN);
    rig.to(from);
    rig.down(MAIN, 1);
    assert_eq!(rig.bench.window, panes[pane], "it is the active one");
    rig.to(from + Vec2::new(12.0, 0.0));
    rig.up(MAIN);
    assert_eq!(told(&there), ["Over", "Down", "Step", "End"]);
    assert_eq!(told(&here), NOTHING);
    let ran = std::mem::take(&mut *rig.ran.lock().expect("whole"));
    assert_eq!(ran, [Some(panes[pane].0)]);
}

/// A press whose canvas goes is taken back once; the part stays while its document is there.
#[test]
fn what_takes_a_canvas_away_ends_its_press() {
    let boards = ByWindow::default();
    let files = ["gone-a", "gone-b"].map(|name| File::new(name, &three_pages()));
    let mut rig = boards.rig("canvas-that-goes", &files[0]);
    let first = rig.bench.window;
    rig.bench.open_tab(files[1].path());
    let window = rig.bench.window;
    let board = boards.of(window);
    let press = |rig: &mut Rig| {
        rig.to(in_window(&rig.bench.harness, rig.canvas(0, 0), IN));
        board.order();
        rig.down(MAIN, 1);
    };

    let id = "cover";
    press(&mut rig);
    rig.run("app.extension", json!({ "id": id, "on": false }));
    assert!(over(&rig).is_empty());
    rig.up(MAIN);
    assert_eq!(board.order(), ["Down", "Cancel"]);
    rig.run("app.extension", json!({ "id": id, "on": true }));
    assert_eq!(over(&rig).len(), 1);
    let order = board.order();
    assert!(order.contains(&"Show".to_string()), "{order:?}");
    assert!(!order.contains(&"Gone".to_string()), "{order:?}");

    press(&mut rig);
    rig.run("window.tab.previous", json!({}));
    assert_eq!(rig.bench.window, first);
    rig.up(MAIN);
    let order = board.order();
    assert_eq!(order, ["Down", "Cancel"]);
    rig.run("window.tab.next", json!({}));
    assert_eq!(rig.bench.window, window);
    let order = board.order();
    assert!(order.contains(&"Show".to_string()), "{order:?}");
    assert!(!order.contains(&"Gone".to_string()), "{order:?}");

    press(&mut rig);
    // As the application closes one tab of several.
    rig.bench.shell.close_window(window);
    rig.bench.window = first;
    pump(&mut rig.bench);
    rig.up(MAIN);
    assert_eq!(board.order(), ["Down", "Cancel", "Gone"]);
}

/// A new version of the file waits for the release of a press, and a part that takes its picture off
/// as the page comes with another document has it in no frame over the new page.
#[test]
fn a_new_version_comes_with_another_document() {
    let boards = ByWindow::default();
    let file = File::new("canvas-new-version", &three_pages());
    let mut rig = boards.rig("canvas-version", &file);
    let window = rig.bench.window;
    let board = boards.of(window);
    let quick = Duration::from_millis(5);
    rig.run("app.changed", json!({ "do": "reload" }));
    (rig.bench.shell.session_mut()).watch_files(Periods {
        idle: quick,
        close: quick,
        short: 4 * quick,
        long: 4 * quick,
    });
    let document = |board: &Board| at_page(board).document;
    let stood = document(&board);

    let (canvas, blue) = (rig.canvas(0, 0), [0, 0, 255, 255]);
    board.change(&mut rig.bench.harness, canvas, |canvas| {
        let all = form::Rect {
            rect: [0.0, 0.0, 300.0, 400.0],
            fill: Some(Paint::Data(blue)),
            ..form::Rect::default()
        };
        canvas.layers = vec![Layer {
            id: 1,
            over: Over::Page,
            things: [all.into()].into(),
            ..Layer::default()
        }];
    });
    board.told().does = Box::new(|canvas, act| match act {
        Act::Placed => {
            canvas.layers.clear();
            Answer::shown()
        }
        _ => Answer::passed(),
    });
    let shows = |rig: &mut Rig| {
        let frame = rig.bench.harness.render();
        frame.pixels().filter(|pixel| pixel.0 == blue).count() > 1000
    };
    rig.bench.shell.focus_on(window, None);
    rig.to(in_window(&rig.bench.harness, canvas, IN));
    rig.down(MAIN, 1);
    // Its release ends the toolkit's capture, and not the press.
    rig.down(MIDDLE, 1);
    rig.up(MIDDLE);
    told(&board);
    assert!(shows(&mut rig));
    let page = ("<< >>".to_string(), b"0 0 10 10 re f".to_vec());
    let pages = ifpdf_view_document::testing::pages_pdf(400.0, 500.0, &[page]);
    std::fs::write(file.path(), pages).expect("the file is written");
    // Much longer than it takes to come with no press: a slow machine passes here, it never fails.
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(500) {
        pump(&mut rig.bench);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        (document(&board), told(&board)),
        (stood, Vec::new()),
        "it waits"
    );
    assert!(shows(&mut rig));
    rig.up(MAIN);
    loop {
        let view = rig.bench.shell.session().view(window);
        let came = view.expect("a view").pages() == 1;
        assert_eq!(shows(&mut rig), !came, "over the page of its own document");
        if came {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the version comes"
        );
        std::thread::sleep(Duration::from_millis(1));
        pump(&mut rig.bench);
    }
    assert_ne!(document(&board), stood);
    assert_eq!(told(&board), ["End", "Placed"]);
}

/// The page that goes to another place of the window with its size kept is told with its new map; over
/// the tab Differences no part is called.
#[test]
fn a_canvas_goes_with_its_pane() {
    let boards = ByWindow::default();
    let files = ["moved-a", "moved-b"].map(|name| File::new(name, &three_pages()));
    let mut rig = boards.rig("canvas-that-moves", &files[0]);
    let board = boards.of(rig.bench.window);
    for place in ["drawer", "side"] {
        rig.run("window.width", json!({ "place": place, "width": 300.0 }));
    }
    let drawer = |open: bool| json!({ "id": ifpdf_view_commands::MESSAGES, "open": open });
    rig.run(WINDOW_DRAWER.as_str(), drawer(true));
    rig.run("window.side", json!({ "shown": false }));
    let (before, surface) = (at_page(&board), rig.bench.state.bodies()[0].surface);
    let stood = rect(&rig.bench, surface);
    told(&board);
    let (window, shell) = (rig.bench.window, &mut rig.bench.shell);
    for (id, settings) in [
        (WINDOW_DRAWER.as_str(), drawer(false)),
        ("window.side", json!({ "shown": true })),
    ] {
        shell.run(
            window,
            ifpdf_view_commands::Invocation {
                id: id.to_string(),
                settings,
            },
        );
    }
    pump(&mut rig.bench);
    rig.bench.harness.redraw();
    let now = rect(&rig.bench, surface);
    assert_eq!((now.size(), now.y0), (stood.size(), stood.y0));
    assert!(now.x0 < stood.x0, "{now:?}, {stood:?}");
    let after = at_page(&board);
    assert_eq!(told(&board), ["Placed"]);
    assert_eq!(after.map[4] - before.map[4], now.x0 - stood.x0);
    assert_eq!(after.seen[0], now.x0);

    // The two files linked, their tab Differences.
    rig.bench.open_tab(files[1].path());
    let other = rig.bench.window;
    rig.run("view.link", json!({ "window": window.0 }));
    let all = [board, boards.of(other)];
    for board in &all {
        board.order();
    }
    rig.run("window.tab.differences", json!({}));
    let shown = rig.bench.window;
    assert!(rig.bench.shell.session().is_differences(shown));
    assert!(over(&rig).is_empty());
    for board in &all {
        assert_eq!(board.order(), NOTHING);
    }
}
