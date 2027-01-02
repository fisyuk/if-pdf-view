//! a text half typed in a field is taken before a command of
//! the person's, by every road of a command and in every window of the document.

use std::sync::{Arc, Mutex, MutexGuard};

use ifpdf_view_commands::{Chord, Key, Mods, WindowId, WindowRequest};
use ifpdf_view_extension as wire;
use masonry::accesskit::{Action, ActionRequest, TreeId};
use masonry::app::RenderRoot;
use serde_json::json;

use crate::frame::MENUS;
use crate::frame::tests::{label_id, label_in};
use crate::keys::Edit;
use crate::testing::{Bench, Found, chord_strokes, press_at, rect};
use crate::view::tests::{File, three_pages};
use crate::widgets::text_edit::TextEdit;
use crate::{
    App, Attendant, Attending, Button, Error, Extension, Identity, Invocation, Program, Registrar,
    Turn, Window,
};

/// The cutter's table: a panel in a side section, which has a window of its own too.
const SIDE: &str = "cutter.side";
/// The same panel in the middle of a program's window.
const TABLE: &str = "cutter.table";
const NAME: &str = "cutter.name";

const SEE: &str = "cutter.see";
const LOOK: &str = "cutter.look";
const OPEN: &str = "cutter.open";
/// Takes its own button away.
const PASS: &str = "cutter.pass";
const MORE: &str = "cutter.more";
const UNDO: &str = "cutter.undo";
const REDO: &str = "cutter.redo";
const TEXTS: &str = "cutter-name = Cutter\npanel-cutter-side = Side\npanel-cutter-table = Table\n\
    command-cutter-name = Name\ncommand-cutter-see = See the Name\ncommand-cutter-look = Look\n\
    command-cutter-open = Open\ncommand-cutter-pass = Pass\ncommand-cutter-more = More\n\
    command-cutter-undo = Undo the Cut\ncommand-cutter-redo = Redo the Cut\n";

/// The chord of [`SEE`].
const J: Chord = Chord::new(Mods::PRIMARY, Key::J);

#[derive(Default)]
struct State {
    /// The name in effect, one for each panel.
    names: [String; 2],
    /// The name is a number.
    counts: bool,
    /// Another button stands before the field.
    more: bool,
    /// The button that takes itself away stands before the other: [`PASS`].
    passes: bool,
    /// What ran, a name taken as `name <its text>`, the others with the names they saw.
    ran: Vec<String>,
    opens: Option<u64>,
}

#[derive(Clone, Default)]
struct Cutter(Arc<Mutex<State>>);

impl Cutter {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().expect("whole")
    }

    fn ran(&self) -> Vec<String> {
        std::mem::take(&mut self.state().ran)
    }
}

fn plain(text: &str) -> wire::Text {
    wire::Text::Plain(text.to_string())
}

/// The field of the name number `of`, and the buttons.
fn rows(state: &State, of: usize) -> wire::Content {
    let button = |label: &str, id: &str| wire::Content::Button {
        label: plain(label),
        run: wire::Invocation::new(id, json!({})),
        enabled: true,
        tip: None,
    };
    let (label, value, key) = (plain("Name"), &state.names[of], "name".to_string());
    let run = wire::Invocation::new(NAME, json!({ "of": of }));
    let field = if state.counts {
        wire::Content::Amount {
            label,
            value: value.parse().unwrap_or_default(),
            decimals: 0,
            unit: plain("%"),
            tip: None,
            run,
            key,
            enabled: true,
            length: None,
            range: None,
            check: None,
        }
    } else {
        wire::Content::Lines {
            label,
            value: value.clone(),
            run,
            key,
            focus: false,
        }
    };
    let more = state.more.then(|| button("More", MORE));
    let pass = state.passes.then(|| button("Pass", PASS));
    let rows = [more, Some(field), pass, Some(button("See", SEE))];
    wire::Content::List(rows.into_iter().flatten().collect())
}

impl wire::Guest for Cutter {
    fn declare(&self) -> wire::Declaration {
        let chord = |primary: bool, key: &str| wire::Chord {
            mods: wire::Mods {
                primary,
                ..wire::Mods::default()
            },
            key: key.to_string(),
        };
        let commands =
            [NAME, SEE, LOOK, OPEN, PASS, MORE, UNDO, REDO].map(|id| wire::CommandDecl {
                id: id.to_string(),
                settings: json!({
                    "type": "object",
                    "properties": { "of": { "type": "integer" }, "name": {} },
                }),
                output: json!({ "type": "object" }),
                menu: [SEE, LOOK]
                    .contains(&id)
                    .then(|| wire::MenuPlace::mine(wire::Menu::Tools)),
                chord: match id {
                    SEE => Some(chord(true, "J")),
                    LOOK => Some(chord(false, "F7")),
                    _ => None,
                },
                ..wire::CommandDecl::default()
            });
        let face = wire::PanelFace::default();
        let side = wire::PanelDecl {
            window: Some(wire::OwnWindow::new(OPEN)),
            ..wire::PanelDecl::new(SIDE, wire::PanelPlace::Side)
        };
        let table = wire::PanelDecl::new(TABLE, wire::PanelPlace::Work(face));
        wire::Declaration {
            about: wire::About {
                id: "cutter".to_string(),
                name: "cutter-name".to_string(),
                ..wire::About::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: TEXTS.to_string(),
            }],
            commands: commands.into(),
            panels: vec![side, table],
            ..wire::Declaration::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let mut state = self.state();
        Ok(match request {
            wire::Request::Panel { .. } => wire::Response::Content(Some(rows(&state, 0))),
            wire::Request::Window { panel, .. } => {
                let of = usize::from(panel == SIDE);
                wire::Response::Window(Box::new(wire::WindowContent {
                    beside: Some(rows(&state, of)),
                    ..wire::WindowContent::new(plain("Cutter"))
                }))
            }
            wire::Request::Run {
                window,
                command,
                settings,
            } => {
                let seen = match command.as_str() {
                    NAME => {
                        let of = settings["of"].as_u64().expect("a field") as usize;
                        let name = &settings["name"];
                        let name = name.as_str().map_or(name.to_string(), str::to_string);
                        state.names[of].clone_from(&name);
                        format!("name {name}")
                    }
                    OPEN => {
                        state.opens = window;
                        return Ok(wire::Response::Output(json!({})));
                    }
                    PASS => {
                        state.passes = false;
                        PASS.to_string()
                    }
                    id => format!("{id} {}", state.names.join("|")),
                };
                state.ran.push(seen);
                wire::Response::Output(json!({}))
            }
            _ => wire::Response::Done,
        })
    }
}

impl Attendant for Cutter {
    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        if let Some(window) = self.state().opens.take() {
            let (window, panel, on) = (WindowId(window), SIDE, true);
            cx.request(WindowRequest::PanelWindow { window, panel, on });
        }
        Turn {
            changed: true,
            ..Turn::default()
        }
    }
}

impl Extension for Cutter {
    fn name(&self) -> &'static str {
        "acme-cutter"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        let (guest, attendant) = (self.clone(), self.clone());
        let own = move |r: &mut Registrar| r.attendant(Box::new(attendant));
        r.guest_module_with(Arc::new(move || Box::new(guest.clone())), Box::new(own))
    }
}

/// Where the field is: in a section of the document window, in the panel's own window over it or in the
/// middle of a program's window.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Section,
    Own,
    Middle,
}

/// Its window, and its own one of the panel open beside it.
fn opened(middle: bool) -> (Bench, Cutter) {
    let (cutter, identity) = (
        Cutter::default(),
        Identity::new("acme-cutter", "Acme", "1.0"),
    );
    let app: App = if middle {
        let program = Program::new(identity).extension(cutter.clone());
        let window = Window::of(TABLE).undo(UNDO, REDO);
        let program = program.and_then(|program| program.window(window));
        program.expect("it starts").into()
    } else {
        App::new(identity)
            .extension(cutter.clone())
            .expect("it starts")
    };
    let mut bench = Bench::new(app, (1200, 800), 1.0);
    bench.run(OPEN, json!({}));
    assert!(bench.panel_window(SIDE).is_some());
    (bench, cutter)
}

fn field(bench: &mut Bench, at: At) -> Found {
    let run = json!({ "of": usize::from(at == At::Own) });
    let found = match at {
        At::Own => bench.panel_window(SIDE).expect("open").find(NAME, &run),
        _ => bench.find(NAME, &run),
    };
    found[0]
}

/// The tree of the window the field is in.
fn tree(bench: &mut Bench, at: At) -> &mut RenderRoot {
    match at {
        At::Own => bench.own_tree(SIDE),
        _ => bench.harness.render_root(),
    }
}

/// Types `text` in place of what the field shows.
fn types(bench: &mut Bench, at: At, text: &str) {
    let found = field(bench, at);
    if at == At::Own {
        let mut own = bench.panel_window(SIDE).expect("open");
        own.double_click(found);
        own.type_text(text);
    } else {
        bench.double_click(found);
        bench.type_text(text);
    }
}

fn presses(bench: &mut Bench, at: At, chord: Chord) {
    for event in chord_strokes(chord) {
        match at {
            At::Own => bench.panel_window(SIDE).expect("open").key_event(event),
            _ => bench.key_event(event),
        }
    }
}

fn shows(bench: &mut Bench, at: At) -> String {
    let found = field(bench, at).widget;
    let text = tree(bench, at).get_widget(found).expect("the text");
    let text = text.downcast::<TextEdit>().expect("a text");
    text.inner().text()
}

/// What the person does for the command, and which one it is.
#[derive(Clone, Copy, Debug)]
enum Road {
    Chord,
    FunctionKey,
    Menu,
    Bar,
    Reader,
}

fn goes(bench: &mut Bench, at: At, road: Road) -> &'static str {
    match road {
        Road::Chord => presses(bench, at, J),
        Road::FunctionKey => {
            presses(bench, at, Chord::new(Mods::NONE, Key::F7));
            return LOOK;
        }
        Road::Menu => {
            let run = Invocation {
                id: SEE.to_string(),
                settings: json!({}),
            };
            bench.menu((at == At::Own).then_some(SIDE), run);
        }
        Road::Bar => {
            for (at, line) in ["Tools", "See the Name"].into_iter().enumerate() {
                // The list of the menu is a window over the window.
                let line = match at {
                    0 => label_id(bench, MENUS, line),
                    at => {
                        let list = bench.harness.render_root().get_subwindow_root(at).id();
                        label_in(bench, list, line)
                    }
                };
                let line = rect(bench, line).center();
                bench.harness.mouse_move(line);
                press_at(&mut bench.harness, line, Button::Primary, Mods::NONE, 1);
                bench.settle();
            }
        }
        Road::Reader => {
            let none = json!({});
            let button = match at {
                At::Own => bench.panel_window(SIDE).expect("open").find(SEE, &none),
                _ => bench.find(SEE, &none),
            };
            let press = ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node: button[0].widget.into(),
                data: None,
            };
            tree(bench, at).handle_access_event(press);
            bench.settle();
        }
    }
    SEE
}

/// by each road, in each window, the command sees the text typed by half; the field keeps the focus
/// and its caret.
#[test]
fn a_command_sees_what_is_typed() {
    for at in [At::Section, At::Own, At::Middle] {
        for road in [
            Road::Chord,
            Road::FunctionKey,
            Road::Menu,
            Road::Bar,
            Road::Reader,
        ] {
            if matches!((at, road), (At::Own, Road::Bar)) {
                continue;
            }
            let what = format!("{at:?} {road:?}");
            let (mut bench, cutter) = opened(at == At::Middle);
            types(&mut bench, at, "Cut");
            presses(&mut bench, at, Chord::new(Mods::NONE, Key::Left));
            assert_eq!(cutter.ran(), Vec::<String>::new(), "{what}");
            let before = tree(&mut bench, at).focused_widget();

            let id = goes(&mut bench, at, road);
            let sees = if at == At::Own { "|Cut" } else { "Cut|" };
            assert_eq!(
                cutter.ran(),
                ["name Cut".into(), format!("{id} {sees}")],
                "{what}"
            );
            assert_eq!(tree(&mut bench, at).focused_widget(), before, "{what}");
            assert_eq!(shows(&mut bench, at), "Cut", "{what}");
            match at {
                At::Own => bench.panel_window(SIDE).expect("open").type_text("x"),
                _ => bench.type_text("x"),
            }
            assert_eq!(shows(&mut bench, at), "Cuxt", "{what}: the caret");
        }
    }
}

/// an item of the Edit menu acts on the text itself.
#[test]
fn cut_is_of_the_text() {
    for at in [At::Section, At::Own, At::Middle] {
        let (mut bench, cutter) = opened(at == At::Middle);
        types(&mut bench, at, "Cut");
        bench.menu((at == At::Own).then_some(SIDE), Edit::Cut.run());
        assert_eq!(cutter.ran(), Vec::<String>::new(), "{at:?}");
        assert_eq!(shows(&mut bench, at), "Cut", "{at:?}");
    }
}

/// a text typed by half in one window of the document is taken before a command of another.
#[test]
fn the_other_window_gives_its_text() {
    for (typed, acts) in [(At::Section, At::Own), (At::Own, At::Section)] {
        for road in [Road::Chord, Road::Reader] {
            let (mut bench, cutter) = opened(false);
            types(&mut bench, typed, "Cut");
            goes(&mut bench, acts, road);
            let sees = if typed == At::Own { "|Cut" } else { "Cut|" };
            let what = format!("{typed:?} {road:?}");
            assert_eq!(
                cutter.ran(),
                ["name Cut".into(), format!("{SEE} {sees}")],
                "{what}"
            );
            assert_eq!(shows(&mut bench, typed), "Cut", "{what}");
        }
    }
}

/// the program's own Undo, by its key where no text has the focus, undoes the last act and not the text
/// typed by half beside it; a field's own text taken in one window takes no other one's.
#[test]
fn undo_and_another_field_take_nothing() {
    let (mut bench, cutter) = opened(true);
    types(&mut bench, At::Own, "Cut");
    tree(&mut bench, At::Middle).focus_on(None);
    presses(&mut bench, At::Middle, Chord::new(Mods::PRIMARY, Key::Z));
    assert_eq!(cutter.ran(), [format!("{UNDO} |")]);
    assert_eq!(shows(&mut bench, At::Own), "Cut");
    bench.run(SEE, json!({}));
    assert_eq!(cutter.ran(), [format!("{SEE} |")], "still half typed");

    let (mut bench, cutter) = opened(false);
    types(&mut bench, At::Section, "Cut");
    types(&mut bench, At::Own, "12");
    presses(&mut bench, At::Own, Chord::new(Mods::PRIMARY, Key::Enter));
    assert_eq!(cutter.ran(), ["name 12"]);
    assert_eq!(shows(&mut bench, At::Section), "Cut");
}

/// a number that cannot be read keeps its word after the command of the menu, which ran.
#[test]
fn a_word_of_a_number_stands_after_the_command() {
    for at in [At::Section, At::Middle] {
        let (mut bench, cutter) = opened(at == At::Middle);
        cutter.state().counts = true;
        let file = File::new("unread number", &three_pages());
        let zoom = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window);
            view.map(|view| view.percent())
        };
        let id = if at == At::Middle {
            bench.settle();
            SEE
        } else {
            bench.open(file.path());
            ifpdf_view_commands::ZOOM_IN.as_str()
        };
        types(&mut bench, at, "abc");
        let before = zoom(&bench);
        bench.menu(None, Invocation::bare(id));
        if at == At::Middle {
            assert_eq!(cutter.ran(), [format!("{SEE} |")]);
        } else {
            assert_ne!(zoom(&bench), before, "it ran");
        }
        let word = bench.message().map(|error| error.code);
        assert_eq!(word, Some("number.whole"), "{at:?}");
        assert_eq!(shows(&mut bench, at), "0", "{at:?}: the value it has");
    }
}




#[test]
fn a_line_typed_by_half_in_an_own_window() {
    let begun = |text: &str| {
        let (mut bench, cutter) = opened(false);
        cutter.state().counts = true;
        let file = File::new("own window", &three_pages());
        bench.open(file.path());
        types(&mut bench, At::Own, text);
        cutter.ran();
        let typed = field(&mut bench, At::Own).widget;
        cutter.state().more = true;
        (bench, cutter, typed, file)
    };
    let more = |bench: &mut Bench| {
        let own = bench.panel_window(SIDE).expect("open");
        !own.find(MORE, &json!({})).is_empty()
    };

    let (mut bench, cutter, typed, _file) = begun("27");
    bench.settle();
    assert!(!more(&mut bench), "it waits");
    assert_eq!(field(&mut bench, At::Own).widget, typed);
    assert_eq!(tree(&mut bench, At::Own).focused_widget(), Some(typed));
    assert_eq!(shows(&mut bench, At::Own), "27");
    assert_eq!(cutter.ran(), Vec::<String>::new());
    presses(&mut bench, At::Own, Chord::new(Mods::NONE, Key::Tab));
    assert_eq!(cutter.ran(), ["name 27"]);
    assert!(more(&mut bench), "left");

    for (text, ran, word) in [
        ("27", vec!["name 27".to_string()], None),
        ("abc", Vec::new(), Some("number.whole")),
    ] {
        let (mut bench, cutter, typed, _file) = begun(text);
        bench.run(ifpdf_view_commands::PAGE_NEXT.as_str(), json!({}));
        assert!(more(&mut bench), "{text}: of the other page");
        assert_ne!(field(&mut bench, At::Own).widget, typed, "{text}");
        assert_eq!(cutter.ran(), ran, "{text}");
        assert_eq!(bench.message().map(|error| error.code), word, "{text}");
    }
}



#[test]
fn a_button_that_goes_in_an_own_window() {
    for own_press in [true, false] {
        let (mut bench, cutter) = opened(false);
        cutter.state().passes = true;
        bench.settle();
        let found = |bench: &mut Bench, id: &str| {
            let own = bench.panel_window(SIDE).expect("open");
            own.find(id, &json!({})).first().map(|found| found.widget)
        };
        let pass = found(&mut bench, PASS).expect("the button");
        tree(&mut bench, At::Own).focus_on(Some(pass));
        if own_press {
            presses(&mut bench, At::Own, Chord::new(Mods::NONE, Key::Enter));
        } else {
            bench.run(PASS, json!({}));
        }
        assert_eq!(cutter.ran(), [PASS]);
        assert_eq!(found(&mut bench, PASS), None);
        let see = found(&mut bench, SEE).filter(|_| own_press);
        assert_eq!(tree(&mut bench, At::Own).focused_widget(), see);
    }
}
