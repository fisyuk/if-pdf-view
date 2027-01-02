//! Another long list in a panel begins at its top, and the panel stays.

use std::sync::{Arc, Mutex};

use ifpdf_view_extension::kinds;

use super::*;

/// What the panel shows: its long list by its name and its number of rows, and what makes the panel of it.
struct Found {
    list: (&'static str, u32),
    around: fn(wire::Content) -> Vec<wire::Content>,
}

/// A module with two drawers, the list in the first.
struct Finds(Arc<Mutex<Found>>);

const FINDS: [&str; 2] = ["finds.list", "finds.notes"];

fn notes(of: &str, count: usize) -> Vec<wire::Content> {
    let note = |n| wire::Content::Note(words(&format!("{of} {n}")));
    (0..count).map(note).collect()
}

fn again() -> wire::Content {
    wire::Content::Button {
        label: words("Again"),
        run: wire::Invocation::new("finds.again", json!({})),
        enabled: true,
        tip: None,
    }
}

impl wire::Guest for Finds {
    fn declare(&self) -> wire::Declaration {
        let icon = || wire::PanelPlace::Drawer(wire::Icon("M4 4h16v16H4z".to_string()));
        wire::Declaration {
            about: wire::About {
                id: "finds".to_string(),
                version: "1.0".to_string(),
                name: "finds-name".to_string(),
                about: "finds-name".to_string(),
                ..Default::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "finds-name = Finds\npanel-finds-list = Finds\npanel-finds-notes = Notes\n\
                      command-finds-again = Again\n"
                    .to_string(),
            }],
            commands: vec![wire::CommandDecl {
                id: "finds.again".to_string(),
                settings: json!({ "type": "object", "properties": {} }),
                output: json!({ "type": "object" }),
                ..Default::default()
            }],
            panels: FINDS.map(|id| wire::PanelDecl::new(id, icon())).to_vec(),
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let found = self.0.lock().unwrap();
        let (id, count) = found.list;
        let row = |n: u32| {
            let row = kinds::Row {
                items: vec![wire::Content::Label(words(&format!("{id} {n}")))],
                run: Some(wire::Invocation::new("finds.again", json!({}))),
                tree: Some(wire::TreeItem {
                    level: 1,
                    expanded: None,
                    parent: None,
                }),
                ..Default::default()
            };
            Some(row.into())
        };
        Ok(match request {
            wire::Request::Panel { panel, .. } if panel == FINDS[1] => {
                wire::Response::Content(Some(wire::Content::List(notes("Note", 90))))
            }
            wire::Request::Panel { .. } => {
                let list = (found.around)(kinds::Rows::new(id, count).into());
                wire::Response::Content(Some(wire::Content::List(list)))
            }
            wire::Request::Rows { from, to, .. } => {
                wire::Response::Rows((from..to).map(row).collect())
            }
            wire::Request::Run { .. } => wire::Response::Output(json!({})),
            _ => wire::Response::Done,
        })
    }
}

impl Extension for Finds {
    fn name(&self) -> &'static str {
        "finds-host"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        let of = Arc::clone(&self.0);
        r.guest_module(Arc::new(move || Box::new(Finds(Arc::clone(&of)))))
    }
}

/// Where the pointer is as the list changes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Page,
    List,
    Button,
}

struct Run {
    bench: Bench,
    found: Arc<Mutex<Found>>,
}

impl Run {
    /// A window with the list "one" of 500 rows in the drawer, scrolled by `down`.
    fn new(around: fn(wire::Content) -> Vec<wire::Content>, down: f64, at: At) -> Run {
        let list = ("one", 500);
        let found = Arc::new(Mutex::new(Found { list, around }));
        let finds = Finds(Arc::clone(&found));
        let bench = bench_with(Arc::new(Stub), 1200, 700, &[&finds]);
        let mut run = Run { bench, found };
        run.open(0);
        turn(&mut run.bench, DRAWER_SCROLL, -down);
        let at = match at {
            At::Page => Point::new(800.0, 400.0),
            At::List => run.view().center(),
            At::Button => run.button().center(),
        };
        run.bench.harness.mouse_move(at);
        pump(&mut run.bench);
        run
    }

    fn open(&mut self, panel: usize) {
        let open = json!({ "id": FINDS[panel], "open": true });
        super::super::run(&mut self.bench, WINDOW_DRAWER.as_str(), open);
        pump(&mut self.bench);
    }

    fn shows(&mut self, id: &'static str, count: u32) {
        self.found.lock().unwrap().list = (id, count);
        pump(&mut self.bench);
    }

    fn view(&self) -> Rect {
        rect(
            &self.bench,
            self.bench.harness.get_widget(DRAWER_SCROLL).id(),
        )
    }

    fn list(&self) -> Rect {
        rect(
            &self.bench,
            self.bench.state.list_of(Part::Drawer).expect("a list"),
        )
    }

    fn button(&self) -> Rect {
        let mut bound = self.bench.state.drawer.items.iter().flatten();
        let again = |bound: &Bound| matches!(bound, Bound::Run(run) if run.id == "finds.again");
        let button = bound.find(|(_, bound)| again(bound)).expect("the button");
        rect(&self.bench, button.0)
    }

    fn offset(&self) -> f64 {
        self.bench
            .harness
            .get_widget(DRAWER_SCROLL)
            .inner()
            .offset()
    }

    /// The name of the first row in view.
    fn first(&self) -> String {
        in_view(&self.bench, Part::Drawer, 0.0)[0].0.clone()
    }
}

/// The button, its outcome and the list.
fn over(list: wire::Content) -> Vec<wire::Content> {
    [vec![again()], notes("Outcome", 3), vec![list]].concat()
}

/// The list, the button under it and its outcome.
fn under_it(list: wire::Content) -> Vec<wire::Content> {
    [notes("Head", 1), vec![list, again()], notes("Outcome", 40)].concat()
}

/// From `down` with the pointer `at`, through the lists of these numbers of rows, each another one.
fn through(
    around: fn(wire::Content) -> Vec<wire::Content>,
    (down, at): (f64, At),
    counts: &[u32],
) -> Run {
    let mut run = Run::new(around, down, at);
    for (count, id) in counts.iter().zip(["two", "three", "four"]) {
        run.shows(id, *count);
    }
    run
}

/// The top of the list in view: nothing moves, wherever the pointer is.
#[test]
fn another_list_in_view_moves_nothing() {
    for at in [At::Button, At::List, At::Page] {
        let mut run = Run::new(over, 20.0, at);
        let was = (run.offset(), run.button(), run.list().y0);
        assert!(was.0 > 0.0 && was.2 > run.view().y0);
        run.shows("two", 400);
        assert_eq!((run.offset(), run.button(), run.list().y0), was, "{at:?}");
        assert_eq!(run.first(), "two 0");
    }
}

/// The list scrolled far down: the new one stands with its top at the top of the view, not the panel.
#[test]
fn another_list_scrolled_away_begins_at_its_top() {
    for at in [At::List, At::Page] {
        let run = through(over, (5000.0, at), &[400]);
        assert_eq!(run.first(), "two 0", "{at:?}");
        assert!((run.list().y0 - run.view().y0).abs() <= 1.0, "{at:?}");
        assert!(run.offset() > 20.0, "the panel is not at its top");
    }
}

/// The offset that brings the button under the list of [`under_it`] into the middle of the view.
fn to_button() -> f64 {
    let run = Run::new(under_it, 0.0, At::Page);
    (run.button().y0 - run.view().center().y).round()
}

/// The button under the list stays under the pointer, whatever the new list's length, as far as the panel
/// can be scrolled.
#[test]
fn a_button_under_another_list_stays() {
    let down = to_button();
    for count in [500, 300, 700] {
        let mut run = Run::new(under_it, down, At::Button);
        let was = run.button();
        run.shows("two", count);
        assert_eq!(run.button(), was, "{count}");
    }
    let run = through(under_it, (down, At::Button), &[3]);
    assert_eq!(run.offset(), 0.0, "nothing to scroll by");
}

/// A short time with an empty list between the two ends where the one change does.
#[test]
fn an_empty_list_between_two_changes_nothing() {
    let button = to_button();
    for (around, down, at) in [
        (over as fn(_) -> _, 20.0, At::Button),
        (over, 20.0, At::List),
        (over, 20.0, At::Page),
        (over, 5000.0, At::List),
        (over, 5000.0, At::Page),
        (under_it, button, At::Button),
    ] {
        for last in [500, 400] {
            let once = through(around, (down, at), &[last]);
            let twice = through(around, (down, at), &[0, last]);
            let name = format!("{at:?}, {down}, {last}");
            assert!(
                (once.offset() - twice.offset()).abs() <= 1.0,
                "{name}: {} and {}",
                once.offset(),
                twice.offset()
            );
            assert!(
                (once.button().y0 - twice.button().y0).abs() <= 1.0,
                "{name}"
            );
        }
    }
}

/// A run that ended with few rows or with none is over: the long list of the next one, which the person
/// asked for with the panel at its top, moves nothing.
#[test]
fn a_list_after_a_run_that_ended_short_moves_nothing() {
    type Act = fn(&mut Run);
    let acts: [(&str, u32, Act); 4] = [
        ("nothing", 3, |_| {}),
        ("a press", 0, |run| {
            run.bench.harness.mouse_move(run.button().center());
            let press = Some(PointerButton::Primary);
            run.bench.harness.mouse_button_press(press);
            run.bench.harness.mouse_button_release(press);
        }),
        ("a key", 0, |run| {
            strike(&mut run.bench, Chord::new(Mods::NONE, Key::Tab));
        }),
        ("the wheel", 0, |run| {
            turn(&mut run.bench, DRAWER_SCROLL, 50.0);
        }),
    ];
    for (name, count, act) in acts {
        let mut run = through(over, (5000.0, At::Page), &[count]);
        assert_eq!(run.offset(), 0.0, "{name}: all of it is in view");
        act(&mut run);
        pump(&mut run.bench);
        run.bench.harness.mouse_move(Point::new(800.0, 400.0));
        pump(&mut run.bench);
        let was = run.button().y0;
        run.shows("last", 400);
        assert_eq!((run.offset(), run.button().y0), (0.0, was), "{name}");
    }
}

/// Another panel begins at its top, with a list or without.
#[test]
fn another_panel_begins_at_its_top() {
    let mut run = Run::new(over, 5000.0, At::List);
    run.open(1);
    assert_eq!(run.offset(), 0.0);
    turn(&mut run.bench, DRAWER_SCROLL, -500.0);
    assert!(run.offset() > 0.0);
    run.open(0);
    assert_eq!(run.offset(), 0.0);
}
