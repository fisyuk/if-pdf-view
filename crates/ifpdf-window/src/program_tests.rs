//! a window made of parts, Acme's garden in it. What it shows
//! is of commands the program has, and the middle, the list and the section each act once.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ifpdf_view_commands::{
    Button, CanvasAt, Chord, Key, MenuId, Mods, RECENT_CLEAR, Session, WINDOW_TOOLBAR,
};
use ifpdf_view_drawing::EngineRender;
use ifpdf_view_extension as wire;
use ifpdf_view_extension::canvas::{
    Act, Answer, Canvas, ColorName, Layer, Paint, Part, Place, Rect, Thing,
};
use masonry::core::WindowEvent;
use masonry::dpi::PhysicalSize;
use masonry::kurbo::{Point, Vec2};
use masonry::widgets::Flex;
use serde_json::{Value, json};

use super::{Program, Window};
use crate::content::Bound;
use crate::frame;
use crate::keys::Edit;
use crate::menu::{self, Item, Platform, System, SystemItem};
use crate::panel_root::ROOT;
use crate::shell::ToolbarEntry;
use crate::testing::{Bench, act_on, chord_strokes, data, down_at, held_to, labels, rect, up_at};
use crate::widgets::scroll::Scroll;
use crate::{
    AbsentRow, Attendant, Attending, Availability, Error, Extension, Gray, Identity, Invocation,
    Job, JobId, JobOf, JobResult, JobWhen, News, Registrar, ToolbarList, Turn, Unavailable,
};

const PLOT: &str = "garden.plot";
const BEDS: &str = "garden.beds";
const PLANT: &str = "garden.plant";
const BED: &str = "bed";
/// Adds a plant; in the menu Tools.
const ADD: &str = "garden.add";
/// Takes a number of plants.
const COUNT: &str = "garden.count";
/// Chooses a bed.
const PICK: &str = "garden.pick";
/// Pulls out the row it is pressed on.
const PULL: &str = "garden.pull";
/// Where a plant was dragged to.
const PUT: &str = "garden.put";
/// Starts a job.
const WATER: &str = "garden.water";
/// Sows the files brought.
const SOW: &str = "garden.sow";
const UNDO: &str = "garden.undo";
const REDO: &str = "garden.redo";
/// The panel of the status line, and its button's command.
const TIGHT: &str = "garden.tight";
const NEXT: &str = "garden.next";
const TEXTS: &str = "garden-name = Garden\npanel-garden-plot = Plot\npanel-garden-beds = Beds\n\
    panel-garden-plant = Plant\ncommand-garden-add = Add a Plant\n\
    command-garden-count = Number of Plants\ncommand-garden-pick = Choose a Bed\n\
    command-garden-pull = Pull Out\ncommand-garden-put = Move the Plant\n\
    command-garden-water = Water\ncommand-garden-sow = Sow\n\
    command-garden-undo = Undo\ncommand-garden-redo = Redo\n\
    panel-garden-tight = Tight\ncommand-garden-next = Next Tight Place\n";

/// What the garden grows, and what it heard.
struct State {
    count: u64,
    bed: usize,
    weeds: Vec<u64>,
    put: [f64; 2],
    water: Option<&'static str>,
    asked: bool,
    sizes: Vec<[f64; 2]>,
    /// What was held at the last press on the canvas.
    held: wire::Mods,
    opened: Vec<bool>,
    /// The places too tight, as the status line says; none: it shows a graph there.
    tight: Option<u64>,
    /// The files to sow.
    sown: Vec<PathBuf>,
    /// What stands gray beside its Redo, and how many times that has changed.
    gray: (Vec<&'static str>, u64),
}

impl Default for State {
    fn default() -> State {
        State {
            count: 3,
            bed: 0,
            weeds: vec![1, 2, 3],
            put: [0.0; 2],
            water: None,
            asked: false,
            sizes: Vec::new(),
            held: wire::Mods::default(),
            opened: Vec::new(),
            tight: Some(5),
            sown: Vec::new(),
            gray: Default::default(),
        }
    }
}

impl State {
    /// What all three places and the line at the bottom say of it.
    fn says(&self) -> String {
        let water = self.water.unwrap_or("dry");
        format!("{} plants, {water}, at {:?}", self.count, self.put)
    }
}

#[derive(Clone, Default)]
struct Garden(Arc<Mutex<State>>);

impl Garden {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().expect("whole")
    }
}

fn plain(text: impl Into<String>) -> wire::Text {
    wire::Text::Plain(text.into())
}

fn runs(id: &str, settings: Value) -> wire::Invocation {
    wire::Invocation::new(id, settings)
}

fn row(text: String, selected: bool, run: wire::Invocation) -> wire::Content {
    wire::Content::Row {
        items: vec![wire::Content::Label(plain(text))],
        selected,
        dimmed: false,
        tooltip: None,
        run: Some(run),
        context: None,
        tree: None,
        hover: None,
    }
}

impl wire::Guest for Garden {
    fn declare(&self) -> wire::Declaration {
        let face = wire::PanelFace::default;
        let panels = [
            (BEDS, wire::PanelPlace::Source(face())),
            (PLOT, wire::PanelPlace::Work(face())),
            (PLANT, wire::PanelPlace::Detail(face())),
            (TIGHT, wire::PanelPlace::Work(face())),
        ];
        let any = json!({ "type": "object" });
        let number = json!({ "type": "integer" });
        let point = json!({ "type": "array", "items": { "type": "number" } });
        let takes = |id: &str| match id {
            COUNT => json!({ "count": { "type": "string" } }),
            PICK => json!({ "bed": number }),
            PULL => json!({ "weed": number }),
            PUT => json!({ "at": point }),
            SOW => json!({ "path": { "type": "array", "items": { "type": "string" } } }),
            _ => json!({}),
        };
        let ids = [ADD, COUNT, PICK, PULL, PUT, WATER, SOW, UNDO, REDO, NEXT];
        let commands = ids.map(|id| wire::CommandDecl {
            id: id.to_string(),
            settings: json!({ "type": "object", "properties": takes(id) }),
            output: any.clone(),
            menu: match id {
                ADD => Some(wire::MenuPlace::mine(wire::Menu::Tools)),
                WATER => Some(wire::MenuPlace::mine(wire::Menu::Edit)),
                _ => None,
            },
            chord: (id == ADD).then(|| wire::Chord {
                mods: wire::Mods {
                    primary: true,
                    ..wire::Mods::default()
                },
                key: "J".to_string(),
            }),
            ..wire::CommandDecl::default()
        });
        wire::Declaration {
            about: wire::About {
                id: "garden".to_string(),
                name: "garden-name".to_string(),
                ..wire::About::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: TEXTS.to_string(),
            }],
            commands: commands.into(),
            panels: panels.map(|(id, at)| wire::PanelDecl::new(id, at)).into(),
            ..wire::Declaration::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let mut state = self.state();
        let says = wire::Content::Label(plain(state.says()));
        Ok(match request {
            wire::Request::Panel { panel, .. } if panel == BEDS => {
                let beds = (0..3).map(|bed| {
                    let run = runs(PICK, json!({ "bed": bed }));
                    row(format!("Bed {bed}"), bed == state.bed, run)
                });
                wire::Response::Content(Some(wire::Content::List(beds.chain([says]).collect())))
            }
            wire::Request::Panel { panel, .. } if panel == TIGHT => {
                let button = |tight| wire::Content::Button {
                    label: plain(format!("Tight places: {tight}")),
                    run: runs(NEXT, json!({})),
                    enabled: true,
                    tip: None,
                };
                let graph = || {
                    let axes = [plain("x"), plain("y")];
                    wire::Content::Graph(wire::Graph::new(plain("Graph"), axes, 1.0))
                };
                wire::Response::Content(Some(state.tight.map_or_else(graph, button)))
            }
            wire::Request::Panel { .. } => wire::Response::Content(Some(says)),
            wire::Request::Window { .. } => {
                let button = wire::Content::Button {
                    label: plain("Add"),
                    run: runs(ADD, json!({})),
                    enabled: true,
                    tip: None,
                };
                let count = wire::Content::Count {
                    label: plain("Plants"),
                    value: state.count.to_string(),
                    unit: plain(""),
                    run: runs(COUNT, json!({})),
                    key: "count".to_string(),
                };
                let weeds = (state.weeds.iter()).map(|weed| {
                    row(
                        format!("Weed {weed}"),
                        false,
                        runs(PULL, json!({ "weed": weed })),
                    )
                });
                let beside = [count].into_iter().chain(weeds).collect();
                let canvas = wire::Content::Canvas {
                    id: BED.to_string(),
                    ratio: 1.0,
                    name: plain("Bed"),
                };
                let content = wire::WindowContent {
                    picture: Some(canvas),
                    above: Some(button),
                    beside: Some(wire::Content::List(beside)),
                    status: Some(plain(state.says())),
                    ..wire::WindowContent::new(plain(format!("Bed {}", state.bed)))
                };
                wire::Response::Window(Box::new(content))
            }
            wire::Request::Run {
                command, settings, ..
            } => {
                let number = |key: &str| settings[key].as_u64();
                match command.as_str() {
                    ADD => state.count += 1,
                    COUNT => {
                        let typed = settings["count"]
                            .as_str()
                            .and_then(|text| text.parse().ok());
                        state.count = typed.expect("a number");
                    }
                    PICK => state.bed = number("bed").expect("a bed") as usize,
                    PULL => state.weeds.retain(|weed| Some(*weed) != number("weed")),
                    PUT => {
                        let at = |axis: usize| settings["at"][axis].as_f64().expect("a place");
                        state.put = [at(0), at(1)];
                    }
                    UNDO => state.count -= 1,
                    NEXT => state.tight = state.tight.map(|tight| tight - 1),
                    SOW => {
                        let paths = settings["path"].as_array().expect("an array");
                        let path = |path: &Value| path.as_str().expect("a path").into();
                        state.sown = paths.iter().map(path).collect();
                    }
                    REDO => {}
                    _ => state.asked = true,
                }
                wire::Response::Output(json!({}))
            }
            _ => wire::Response::Done,
        })
    }
}

impl Attendant for Garden {
    fn news(&mut self, _: &mut Attending<'_>, news: News) {
        if let News::PanelWindow { on, .. } = news {
            self.state().opened.push(on);
        }
    }

    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        let windows = cx.session().windows().to_vec();
        if std::mem::take(&mut self.state().asked) {
            let job = Job::new(|_| {
                std::thread::sleep(Duration::from_millis(50));
                Ok(Box::new(()))
            });
            cx.start("water", JobOf::Window(windows[0]), JobWhen::Beside, job);
            self.state().water = Some("watering");
        }
        let sown = std::mem::take(&mut self.state().sown);
        for path in sown {
            cx.file_opened(path);
        }
        Turn {
            changed: true,
            ..Turn::default()
        }
    }

    fn ended(&mut self, _: &mut Attending<'_>, _: JobId, _: JobResult) {
        self.state().water = Some("wet");
    }
}

/// The bed: a square one drags.
struct Bed {
    garden: Garden,
    by: Option<[f64; 2]>,
}

impl Part for Bed {
    fn show(&mut self, place: &Place<'_>) -> Canvas {
        let size = [place.size[0], place.size[1]];
        let mut state = self.garden.state();
        if state.sizes.last() != Some(&size) {
            state.sizes.push(size);
        }
        let [x, y] = self.by.unwrap_or(state.put);
        let plant = Rect {
            rect: [0.0, 0.0, size[0], size[1]],
            fill: Some(Paint::Look(ColorName::Chosen)),
            ..Rect::default()
        };
        Canvas {
            layers: vec![Layer {
                id: 0,
                at: [1.0, 0.0, 0.0, 1.0, x, y],
                things: Arc::new([Thing::from(plant)]),
                ..Layer::default()
            }],
            ..Canvas::default()
        }
    }

    fn event(&mut self, _: &Place<'_>, act: &Act) -> Answer {
        match act {
            Act::Down(press) | Act::Step(press) => {
                self.garden.state().held = press.mods;
                self.by = Some([0, 1].map(|axis| press.at[axis] - press.from[axis]));
                Answer::shown()
            }
            Act::End(_) => Answer {
                run: (self.by.take()).map(|at| runs(PUT, json!({ "at": at }))),
                ..Answer::shown()
            },
            Act::Key(_) => Answer::passed(),
            _ => Answer::shown(),
        }
    }
}

/// Nothing is brought again, for nothing was taken back.
impl Availability for Garden {
    fn unavailable(&self, _: &str) -> Option<Unavailable> {
        None
    }

    fn absent(&self) -> Vec<AbsentRow> {
        Vec::new()
    }

    fn gray(&self) -> Vec<Gray> {
        vec![Gray {
            extension: "garden",
            ids: Some([&[REDO][..], &self.state().gray.0].concat()),
            why: None,
        }]
    }

    fn revision(&self) -> u64 {
        self.state().gray.1
    }
}

impl Extension for Garden {
    fn name(&self) -> &'static str {
        "acme-garden"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        r.availability(Arc::new(self.clone()))?;
        let (guest, attendant, garden) = (self.clone(), self.clone(), self.clone());
        let own = move |r: &mut Registrar| {
            r.attendant(Box::new(attendant))?;
            let part = move |_: CanvasAt| {
                let garden = garden.clone();
                Box::new(Bed { garden, by: None }) as Box<dyn Part>
            };
            r.canvas(PLOT, BED, Box::new(part))
        };
        r.guest_module_with(Arc::new(move || Box::new(guest.clone())), Box::new(own))
    }
}

fn program(garden: &Garden) -> Result<Program, Error> {
    let window = Window::of(PLOT).files(SOW, &["pdf"]).undo(UNDO, REDO);
    of_window(garden, window.state(TIGHT))
}

fn of_window(garden: &Garden, window: Window) -> Result<Program, Error> {
    let identity = Identity::new("acme-garden", "Acme Garden", "1.0.0");
    (Program::new(identity).extension(garden.clone())?).window(window)
}

fn opened(size: (u32, u32)) -> (Bench, Garden) {
    let garden = Garden::default();
    let program = program(&garden).expect("it starts");
    let mut bench = Bench::new(program, size, 1.0);
    bench.settle();
    bench.ran();
    (bench, garden)
}

fn run(id: &str, settings: Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

/// A program has one window.
#[test]
fn a_second_window_is_refused() {
    let first = program(&Garden::default()).expect("it starts");
    let second = first.window(Window::of(PLOT)).err().expect("refused");
    assert_eq!(second.code, "point.taken");
}

/// what the menus of all three systems and the widgets of the window run is registered; the fields
/// of the units and of the zoom and every "?" are not there, nor the row that hides a toolbar without a
/// button. A command the program puts into the Edit menu stands in it on each. A toolbar's list that names
/// the units does not bring them without their command.
#[test]
fn what_the_window_shows_the_program_has() {
    fn of_items(items: &[Item], out: &mut Vec<String>) {
        for item in items {
            match item {
                Item::Run { run, .. } if Edit::of(run).is_none() => out.push(run.id.clone()),
                Item::Submenu { items, .. } => of_items(items, out),
                _ => {}
            }
        }
    }
    let (bench, _) = opened((1100, 700));
    let mut ids = Vec::new();
    for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
        for menu in menu::model(&bench.shell, bench.window, platform) {
            let before = ids.len();
            of_items(&menu.items, &mut ids);
            if menu.id == MenuId::Edit {
                assert!(ids[before..].iter().any(|id| id == WATER), "{platform:?}");
            }
        }
    }
    assert!(ids.iter().any(|id| id == ADD), "{ids:?}");
    assert!(!ids.iter().any(|id| id == WINDOW_TOOLBAR.as_str()));
    let of_menus = ids.len();
    for (_, widget, bound) in &bench.state.bound {
        // The strip that tells of a document's file is made with the window and never shown.
        let widget = bench.harness.get_widget_with_id(*widget);
        if widget.ctx().is_stashed() {
            continue;
        }
        match bound {
            Bound::Run(run) | Bound::Split(run) | Bound::Field { run, .. } => {
                ids.push(run.id.clone());
            }
            Bound::Twice { run, twice } => ids.extend([run.id.clone(), twice.id.clone()]),
            Bound::Row { run, context, .. } => {
                ids.extend(run.iter().chain(context).map(|run| run.id.clone()));
            }
            _ => {}
        }
    }
    assert!(ids.len() > of_menus + 3, "{ids:?}");
    for id in &ids {
        assert!(bench.session().registered(id), "{id} is not registered");
    }
    let shown = data(&bench);
    let field = |entry: &ToolbarEntry| matches!(entry, ToolbarEntry::Units(_) | ToolbarEntry::Zoom);
    assert!(!shown.toolbar.iter().any(|(_, entry)| field(entry)));
    assert_eq!(shown.help, None);

    let list = ToolbarList {
        right: vec![ToolbarList::UNITS.into()],
        ..ToolbarList::default()
    };
    let named = program(&Garden::default()).expect("it starts");
    let bench = Bench::new(named.toolbar(list), (1100, 700), 1.0);
    let shown = data(&bench);
    assert!(!shown.toolbar.iter().any(|(_, entry)| field(entry)));
}

/// in the middle a button over the canvas, a typed number and the first press of a double click on a
/// row beside it, and an arrow in the list act once each; the number half typed is taken before a
/// command's keys run it and as the window closes.
#[test]
fn each_part_of_the_window_acts_once() {
    let (mut bench, garden) = opened((1100, 700));
    assert_eq!(garden.state().opened, [true]);
    assert_eq!(data(&bench).title, "Acme Garden");
    let (none, count) = (json!({}), |text: &str| run(COUNT, json!({ "count": text })));

    let add = bench.find(ADD, &none)[0];
    bench.click(add);
    assert_eq!(bench.ran(), [run(ADD, json!({}))]);
    assert_eq!(garden.state().count, 4);

    let type_in = |bench: &mut Bench, text: &str| {
        let field = bench.find(COUNT, &none)[0];
        bench.double_click(field);
        bench.type_text(text);
        assert_eq!(bench.ran(), []);
    };
    type_in(&mut bench, "7");
    bench.key(Key::Enter);
    assert_eq!(bench.ran(), [count("7")]);

    type_in(&mut bench, "8");
    for event in chord_strokes(Chord::new(Mods::PRIMARY, Key::J)) {
        bench.key_event(event);
    }
    assert_eq!(bench.ran(), [count("8"), run(ADD, json!({}))]);
    assert_eq!(garden.state().count, 9);

    type_in(&mut bench, "5");
    let window = bench.window;
    assert!(frame::take_closing(
        &mut bench.harness,
        &bench.state,
        &mut bench.shell,
        window
    ));
    assert_eq!(bench.ran(), [count("5")]);
    bench.settle();
    bench.ran();

    // The next row stands under the pointer at the second press.
    let weed = bench.find(PULL, &json!({ "weed": 1 }))[0];
    bench.double_click(weed);
    assert_eq!(bench.ran(), [run(PULL, json!({ "weed": 1 }))]);
    assert_eq!(garden.state().weeds, [2, 3]);

    // Keys with the focus in no list are nobody's: there is no page for them to move.
    bench.key(Key::Down);
    bench.key(Key::Space);
    assert_eq!(bench.ran(), []);
    let second = run(PICK, json!({ "bed": 1 }));
    let row = |bench: &Bench, run: &Invocation| {
        let of = |bound: &Bound| matches!(bound, Bound::Row { run: Some(of), .. } if of == run);
        let mut bound = bench.state.bound.iter();
        bound.find(|(_, _, bound)| of(bound)).expect("a row").1
    };
    let first = row(&bench, &run(PICK, json!({ "bed": 0 })));
    let root = bench.harness.render_root();
    assert!(root.focus_on(Some(first)));
    bench.key(Key::Down);
    assert_eq!(
        bench.harness.focused_widget_id(),
        Some(row(&bench, &second))
    );
    bench.key(Key::Enter);
    assert_eq!(bench.ran(), [second]);
    assert_eq!(garden.state().opened, [true], "once");
}

/// What the list, the section and the line at the bottom say, each by its label.
fn says(bench: &mut Bench, garden: &Garden) -> usize {
    let says = garden.state().says();
    assert_eq!(data_of(bench), says, "the status line");
    labels(&mut bench.harness)
        .iter()
        .filter(|label| **label == says)
        .count()
}

fn data_of(bench: &mut Bench) -> String {
    let (window, state) = (bench.window, &mut bench.state);
    let shown = frame::to_show(
        &mut bench.harness,
        &mut bench.shell,
        window,
        state,
        Platform::Linux,
    );
    shown.0.status
}

/// the end of a job is seen in the list, the section and the status line with no event in between.
#[test]
fn a_jobs_end_changes_every_part() {
    let (mut bench, garden) = opened((1100, 700));
    bench.run(WATER, json!({}));
    bench.settle();
    let until = Instant::now() + Duration::from_secs(5);
    while garden.state().water != Some("wet") {
        assert!(Instant::now() < until, "the job does not end");
        std::thread::sleep(Duration::from_millis(5));
        bench.settle();
    }
    assert!(says(&mut bench, &garden) >= 2);
}

/// the canvas hears its size again after the window's; over ten steps of a drag on it no widget of
/// the window acts, its end acts once, and then every part shows what its command did.
#[test]
fn a_drag_on_the_canvas_acts_at_its_end() {
    let (mut bench, garden) = opened((1100, 700));
    let before = *garden.state().sizes.last().expect("it was shown");
    let larger = WindowEvent::Resize(PhysicalSize::new(1300, 800));
    bench.harness.process_window_event(larger);
    bench.settle();
    let after = *garden.state().sizes.last().expect("it was shown");
    assert!(
        after[0] > before[0] && after[1] > before[1],
        "{before:?}, {after:?}"
    );
    bench.ran();

    let bed = bench.picture(PLOT, BED);
    let [x, y] = bench.place(bed);
    let at = Point::new(x, y);
    bench.harness.mouse_move(at);
    down_at(&mut bench.harness, at, Button::Primary, false, 1);
    for step in 1..=10 {
        let to = at + Vec2::new(f64::from(step), 2.0 * f64::from(step));
        held_to(&mut bench.harness, to, Button::Primary, false);
        let acted = bench.harness.pop_action_erased();
        assert!(acted.is_none(), "step {step}: {acted:?}");
    }
    let end = at + Vec2::new(10.0, 20.0);
    up_at(&mut bench.harness, end, Button::Primary, false, 1);
    let acted = bench.harness.pop_action_erased().expect("its end acts");
    assert!(bench.harness.pop_action_erased().is_none(), "once");
    act_on(&mut bench, acted);
    bench.settle();
    assert_eq!(bench.ran(), [run(PUT, json!({ "at": [10.0, 20.0] }))]);
    assert!(says(&mut bench, &garden) >= 2);
}

/// The column beside the canvas: in the least window it leaves the whole middle to the canvas, in a wide
/// one both stand, and the pointer is over the column up to its own edges.
#[test]
fn a_narrow_middle_is_the_canvas_alone() {
    let least = crate::app::LEAST;
    for (size, narrow) in [
        ((least.width as u32, least.height as u32), true),
        ((1200, 700), false),
    ] {
        let (mut bench, _) = opened(size);
        let whole = rect(&bench, bench.harness.get_widget(ROOT).id());
        let (column, stashed) = {
            let parts = bench.harness.get_widget(ROOT).children();
            let column = (parts.iter()).find(|part| part.downcast::<Scroll<Flex>>().is_some());
            let column = column.expect("the column");
            (column.id(), column.ctx().is_stashed())
        };
        let canvas = rect(&bench, bench.picture(PLOT, BED).widget());
        assert_eq!(stashed, narrow, "{size:?}");
        if narrow {
            assert_eq!((canvas.x0, canvas.x1), (whole.x0, whole.x1));
            continue;
        }
        let place = rect(&bench, column);
        assert_eq!((canvas.x1, place.x1), (place.x0, whole.x1));
        let y = place.center().y;
        for (x, over) in [
            (place.x0 - 2.0, None),
            (place.x0 + 2.0, Some(column)),
            (place.x1 - 2.0, Some(column)),
        ] {
            bench.harness.mouse_move(Point::new(x, y));
            assert_eq!(bench.state.pointer().over(), over, "at {x}");
        }
    }
}

/// What the bench holds beside a press reaches the canvas, and beside a key makes a chord.
#[test]
fn the_bench_holds_the_keys_it_is_told() {
    let (mut bench, garden) = opened((1100, 700));
    let bed = bench.picture(PLOT, BED);
    for (mods, [primary, shift, alt]) in [
        (Mods::NONE, [false; 3]),
        (Mods::PRIMARY, [true, false, false]),
        (Mods::ALT.with(Mods::SHIFT), [false, true, true]),
    ] {
        bench.click_by(bed, Button::Primary, mods);
        let held = garden.state().held;
        assert_eq!([held.primary, held.shift, held.alt], [primary, shift, alt]);
    }
    bench.ran();
    bench.key_by(Key::J, Mods::PRIMARY);
    assert_eq!(bench.ran(), [run(ADD, json!({}))]);
}

/// of two PDFs, one named in capitals, and a text file dropped together the PDFs go to one run of the
/// program's command, the text file's name to the status line; with no command for files all three do.
#[test]
fn files_come_to_one_run() {
    let names = ["b.pdf", "notes.txt", "A.PDF"];
    let folder = std::env::temp_dir();
    let files = names.map(|name| folder.join(name));
    let (mut bench, _) = opened((1100, 700));
    bench.drop_files(&files);
    let path = |file: &std::path::PathBuf| file.to_str().expect("Unicode").to_string();
    let paths = json!({ "path": [path(&files[0]), path(&files[2])] });
    assert_eq!(bench.ran(), [run(SOW, paths)]);
    let told = data_of(&mut bench);
    assert!(
        told.contains("notes.txt") && !told.contains("pdf"),
        "{told}"
    );

    let program = of_window(&Garden::default(), Window::of(PLOT)).expect("it starts");
    let mut bench = Bench::new(program, (1100, 700), 1.0);
    bench.settle();
    bench.ran();
    bench.drop_files(&files);
    assert_eq!(bench.ran(), []);
    let told = data_of(&mut bench);
    assert!(told.contains(&names.join(", ")), "{told}");
}

/// The lines of File › Open Recent, a separator as none; none with no such submenu.
fn recent(bench: &Bench) -> Option<Vec<Option<(String, Invocation)>>> {
    let menus = menu::model(&bench.shell, bench.window, Platform::Linux);
    let file = menus.into_iter().find(|menu| menu.id == MenuId::File)?;
    let items = file.items.into_iter().find_map(|item| match item {
        Item::Submenu { title, items } if title == "Open Recent" => Some(items),
        _ => None,
    })?;
    let line = |item| match item {
        Item::Run {
            title,
            run,
            enabled: true,
            ..
        } => Some((title, run)),
        Item::Separator => None,
        other => panic!("another line: {other:?}"),
    };
    Some(items.into_iter().map(line).collect())
}

/// the files a program tells are in its File › Open Recent, the newest
/// first; a row gives the program's command its one file as a drop does, and Clear Menu empties the list.
#[test]
fn recent_files_of_a_program() {
    let files = ["basil.pdf", "mint.pdf"].map(|name| std::env::temp_dir().join(name));
    let [basil, mint] = [0, 1].map(|at: usize| {
        let path = files[at].to_str().expect("Unicode");
        let name = files[at].file_name().expect("a name").to_string_lossy();
        Some((name.to_string(), run(SOW, json!({ "path": [path] }))))
    });
    let clear = Some((
        "Clear Menu".to_string(),
        run(RECENT_CLEAR.as_str(), json!({})),
    ));
    let (mut bench, _) = opened((1100, 700));
    assert_eq!(recent(&bench), None);
    bench.drop_files(&files);
    bench.ran();
    let listed = [mint.clone(), basil.clone(), None, clear.clone()];
    assert_eq!(recent(&bench), Some(listed.to_vec()));

    let window = bench.window;
    let mut choose = |line: &Option<(String, Invocation)>| {
        let (_, run) = line.clone().expect("a line");
        bench.shell.menu(window, run.clone());
        bench.settle();
        assert_eq!(bench.ran(), [run]);
        recent(&bench)
    };
    let moved = [basil.clone(), mint, None, clear.clone()];
    assert_eq!(choose(&basil), Some(moved.to_vec()));
    assert_eq!(choose(&clear), None);
}

/// The Edit menu's two first items, as `platform` has them, each with its command's title.
fn undoes(bench: &Bench, platform: Platform) -> Vec<(String, Option<Chord>, bool)> {
    let edit = (menu::model(&bench.shell, bench.window, platform).into_iter())
        .find(|menu| menu.id == MenuId::Edit);
    let item = |item: Item| match item {
        Item::Run {
            title,
            run,
            chord,
            enabled,
            ..
        } if matches!(Edit::of(&run), Some(Edit::Undo | Edit::Redo)) => {
            Some((title, chord, enabled))
        }
        Item::System(System {
            item: SystemItem::Undo | SystemItem::Redo,
            title,
        }) => Some((title, None, true)),
        _ => None,
    };
    let items = edit.into_iter().flat_map(|menu| menu.items);
    items.filter_map(item).collect()
}

/// the keys of Undo take back a digit half typed and run nothing; with the focus on the canvas they
/// run the program's command once. Each system's menu has one Undo and one Redo, gray as its command is.
#[test]
fn undo_is_of_the_text_first() {
    let (mut bench, garden) = opened((1100, 700));
    let undo = Chord::new(Mods::PRIMARY, Key::Z);
    let press = |bench: &mut Bench| {
        for event in chord_strokes(undo) {
            bench.key_event(event);
        }
    };
    let field = bench.find(COUNT, &json!({}))[0];
    bench.double_click(field);
    bench.type_text("78");
    press(&mut bench);
    assert_eq!(bench.ran(), []);
    bench.key(Key::Enter);
    assert_eq!(bench.ran(), [run(COUNT, json!({ "count": "7" }))]);

    bench.click(bench.picture(PLOT, BED));
    bench.ran();
    let before = garden.state().count;
    press(&mut bench);
    assert_eq!(bench.ran(), [run(UNDO, json!({}))]);
    assert_eq!(garden.state().count, before - 1);

    let redo = Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::Z);
    let (plain, other) = (Window::of(PLOT), Garden::default());
    let program = of_window(&other, plain).expect("it starts");
    let without = Bench::new(program, (1100, 700), 1.0);
    for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
        let own = [("Undo", undo, true), ("Redo", redo, false)];
        let mac = platform == Platform::MacOs;
        let own =
            own.map(|(title, chord, on)| (title.to_string(), (!mac).then_some(chord), mac || on));
        assert_eq!(undoes(&bench, platform), own, "{platform:?}");
        let none = undoes(&without, platform).is_empty();
        assert_eq!(none, !mac, "{platform:?}");
    }

    // Add has keys and a place in a menu of its own.
    let second = of_window(&other, Window::of(PLOT).undo(ADD, REDO)).expect("the two are named");
    let registrar = crate::App::from(second).registrar;
    let mut session = Session::new(Arc::new(EngineRender));
    let error = registrar.give_points(&mut session).expect_err("refused");
    assert_eq!(error.code, "extension.failed");
}

/// a press on the button in the status line runs its command once, and again after its words have
/// changed under the pointer; a graph there stops the extension and says why.
#[test]
fn the_status_line_has_a_button() {
    let (mut bench, garden) = opened((1100, 700));
    for tight in [5, 4] {
        assert_eq!(garden.state().tight, Some(tight));
        let button = bench.find(NEXT, &json!({}))[0];
        bench.click(button);
        assert_eq!(bench.ran(), [run(NEXT, json!({}))]);
    }
    garden.state().tight = None;
    bench.run(ADD, json!({}));
    bench.settle();
    assert!(bench.session().extension_stopped("garden"));
    let why = bench.session().window_content(bench.window, PLOT).beside;
    let why = format!("{why:?}");
    assert!(why.contains(TIGHT), "{why}");
}

/// the button in the status line is off while its command is gray.
#[test]
fn a_gray_command_dims_the_button_in_the_status_line() {
    let (mut bench, garden) = opened((1100, 700));
    for (gray, off) in [(vec![NEXT], true), (Vec::new(), false)] {
        let times = garden.state().gray.1 + 1;
        garden.state().gray = (gray, times);
        bench.settle();
        let button = bench.find(NEXT, &json!({}))[0].widget();
        let button = bench.harness.get_widget_with_id(button);
        assert_eq!(button.ctx().is_disabled(), off);
    }
}
