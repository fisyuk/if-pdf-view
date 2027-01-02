//! More drawers than the window is high stay within their place, as icons and as tabs.

use std::sync::{Arc, Mutex};

use ifpdf_view_commands::{Attendant, Attending, Turn, ViewExtension, WindowId};

use super::*;

/// A module with so many panels to work in, and an arrangement with a column for them.
struct Many(usize);

fn id(n: usize) -> String {
    format!("many.p{n}")
}

impl wire::Guest for Many {
    fn declare(&self) -> wire::Declaration {
        let text = |n| format!("word-many-p{n} = Panel {n}\npanel-many-p{n} = Panel {n}\n");
        let texts: String = (0..self.0).map(text).collect();
        let panel = |n| {
            let face = wire::PanelFace {
                word: Some(format!("word-many-p{n}")),
                ..Default::default()
            };
            wire::PanelDecl::new(id(n), wire::PanelPlace::Work(face))
        };
        wire::Declaration {
            about: wire::About {
                id: "many".to_string(),
                version: "1.0".to_string(),
                name: "many-name".to_string(),
                about: "many-name".to_string(),
                ..Default::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: format!("many-name = Many\n{texts}"),
            }],
            panels: (0..self.0).map(panel).collect(),
            arrangements: vec![wire::ArrangementDecl {
                id: "many.view".to_string(),
                hidden: Vec::new(),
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
            wire::Request::Panel { .. } => wire::Response::Content(Some(wire::Content::List(
                vec![wire::Content::Note(words("Nothing here"))],
            ))),
            _ => wire::Response::Done,
        })
    }
}

/// Puts the window into the arrangement once.
struct Arranges(Arc<Mutex<Option<WindowId>>>);

impl Attendant for Arranges {
    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        if let Some(window) = self.0.lock().unwrap().take() {
            cx.arrange(window, Some("many.view"));
        }
        Turn::default()
    }
}

/// A window of 1200 by 700 with so many drawers over View's own: icons, or tabs in a `column`.
fn with(count: usize, column: bool) -> Bench {
    let arrange = Arc::new(Mutex::new(None));
    let own = Arc::clone(&arrange);
    let mut registrar = Registrar::new();
    registrar.add(&ViewExtension).unwrap();
    let guest = Arc::new(move || -> Box<dyn wire::Guest> { Box::new(Many(count)) });
    let attends = move |r: &mut Registrar| r.attendant(Box::new(Arranges(own)));
    (registrar.guest_module_with(guest, Box::new(attends))).unwrap();
    let size = (1200, 700);
    let mut bench =
        crate::testing::bench_at("ifPDF View", registrar, Arc::new(Stub), size, 1.0, None);
    if column {
        *arrange.lock().unwrap() = Some(bench.window);
        pump(&mut bench);
        shows(&mut bench, 0);
    }
    bench
}

fn shows(bench: &mut Bench, n: usize) {
    let open = json!({ "id": id(n), "open": true });
    super::super::run(bench, WINDOW_DRAWER.as_str(), open);
    pump(bench);
}

/// The icons of the drawers, or their tabs, from the top.
fn icons(bench: &Bench) -> Vec<WidgetId> {
    let strip = bench.state.bound.iter();
    let strip = strip.filter(|(part, ..)| *part == Part::Strip);
    strip.map(|(_, id, _)| *id).collect()
}

fn places(bench: &Bench) -> Vec<Rect> {
    icons(bench).iter().map(|id| rect(bench, *id)).collect()
}

fn status(bench: &Bench) -> Rect {
    rect(bench, bench.harness.get_widget(STATUS_LINE).id())
}

/// The pixels in `area`.
fn drawn(bench: &mut Bench, area: Rect) -> Vec<[u8; 4]> {
    let picture = bench.harness.render();
    let [x0, y0, x1, y1] = [area.x0, area.y0, area.x1, area.y1].map(|at| at as u32);
    let all = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y)));
    all.map(|(x, y)| picture.get_pixel(x, y).0).collect()
}

/// Whether what is at `at` is a drawer's icon or tab, or a part of one.
fn on_icon(bench: &Bench, at: Point) -> bool {
    let icons = icons(bench);
    let root = bench.harness.root_widget();
    let under = root
        .as_dyn()
        .find_widget_under_pointer(at)
        .expect("something");
    let whole = |id: &WidgetId| {
        *id == under.id() || {
            let icon = bench.harness.get_widget_with_id(*id);
            icon.children().iter().any(|part| part.id() == under.id())
        }
    };
    icons.iter().any(whole)
}

/// The icon or the tab is whole between the top of their place and the status line.
fn whole(bench: &Bench, n: usize) -> bool {
    let strip = bench.harness.get_widget(super::super::super::STRIP_SCROLL);
    let words = bench.harness.get_widget(super::super::super::WORDS_SCROLL);
    let place = match strip.ctx().is_stashed() {
        true => words.id(),
        false => strip.id(),
    };
    let own = places(bench)[n];
    rect(bench, place).y0 <= own.y0 && own.y1 <= status(bench).y0
}

fn wheel(bench: &mut Bench, at: Point, by: f64) {
    bench.harness.mouse_move(at);
    bench.harness.mouse_wheel(Vec2::new(0.0, by));
    pump(bench);
}

/// As many as run over, as icons and as tabs.
const OVER: [(usize, bool); 2] = [(16, false), (75, true)];

/// None of them lies on the status line, and the wheel brings the last one and the first one into view, in
/// the same columns as before.
#[test]
fn more_drawers_than_there_is_room_for_end_at_the_status_line() {
    for (count, column) in OVER {
        let mut bench = with(count, column);
        let (was, status) = (places(&bench), status(&bench));
        let (first, last) = (was[0], *was.last().unwrap());
        assert!(last.y1 > status.y0, "{column}: they run over");
        let few = drawn(&mut with(1, column), status);
        assert!(
            drawn(&mut bench, status) == few,
            "{column}: something on the status line"
        );
        let end = was.len() - 1;
        wheel(&mut bench, first.center(), -100_000.0);
        assert!(whole(&bench, end), "{column}: the last one");
        let now = places(&bench)[end];
        assert_eq!(
            [now.x0, now.x1],
            [last.x0, last.x1],
            "{column}: the bar takes no width"
        );
        assert!(on_icon(&bench, now.center()));
        wheel(&mut bench, first.center(), 100_000.0);
        assert_eq!(places(&bench), was, "{column}");
        // A press on an icon under the bar is the icon's.
        let at = Point::new(first.x1 - 1.0, first.center().y);
        click_at(&mut bench, (at.x, at.y));
        assert!(data(&bench).strip[0].open, "{column}: pressed");
        assert_eq!(places(&bench), was, "{column}: no scroll by the bar");
    }
}

/// What gets the focus or is opened comes into view.
#[test]
fn a_drawer_that_is_opened_or_gets_the_focus_comes_into_view() {
    for (count, column) in OVER {
        let mut bench = with(count, column);
        let top = places(&bench)[0].y0;
        let end = places(&bench).len() - 1;
        let first = end + 1 - count;
        shows(&mut bench, count - 1);
        assert!(whole(&bench, end), "{column}: opened");
        shows(&mut bench, 0);
        assert!(whole(&bench, first), "{column}: opened");

        // Tab comes to the first icon, or to the tab that is open, from where it is scrolled out.
        let at = Point::new(places(&bench)[0].center().x, top + 20.0);
        wheel(&mut bench, at, -100_000.0);
        let to = if column { first } else { 0 };
        assert!(!whole(&bench, to), "{column}");
        assert!(bench.harness.render_root().focus_on(None));
        let stands = |bench: &mut Bench| {
            let on = bench.harness.focused_widget_id()?;
            let on = super::super::super::stands_at(&mut bench.harness, on);
            icons(bench).iter().position(|id| *id == on)
        };
        let tabs = (0..80).find_map(|_| {
            strike(&mut bench, Chord::new(Mods::NONE, Key::Tab));
            stands(&mut bench)
        });
        assert_eq!(tabs, Some(to), "{column}");
        assert!(whole(&bench, to), "{column}: Tab");
        for key in [Key::Down, Key::Up] {
            for _ in 0..end {
                strike(&mut bench, Chord::new(Mods::NONE, key));
                let at = stands(&mut bench).expect("on one of them");
                assert!(whole(&bench, at), "{column}: {key:?} to {at}");
            }
        }
    }
}

/// A screen reader is told of nothing that scrolls around the drawers, and the focus stands on them alone.
#[test]
fn what_is_told_of_the_drawers_stays() {
    for (count, column) in OVER {
        let mut bench = with(count, column);
        bench.harness.redraw();
        let first = icons(&bench)[0];
        let tree = bench.harness.access_tree().state();
        let node = tree.node_by_tree_local_id(first.into(), TreeId::ROOT);
        let over = std::iter::successors(node.expect("a node").parent(), |node| node.parent());
        let roles = over.map(|node| node.role());
        let told: Vec<Role> = roles
            .filter(|role| *role != Role::GenericContainer)
            .collect();
        let strip = if column { Role::TabList } else { Role::Toolbar };
        assert_eq!(told, [strip, Role::Window]);

        // The way of Tab through the whole window comes to one of them, and to nothing around it.
        let mut stops = Vec::new();
        for _ in 0..80 {
            strike(&mut bench, Chord::new(Mods::NONE, Key::Tab));
            let Some(on) = bench.harness.focused_widget_id() else {
                continue;
            };
            if stops.contains(&on) {
                break;
            }
            stops.push(on);
        }
        let place = rect(&bench, first);
        let here = |id: &&WidgetId| {
            let own = rect(&bench, **id);
            own.contains(place.center()) || icons(&bench).contains(id)
        };
        assert_eq!(stops.iter().filter(here).count(), 1, "{column}");
    }
}
