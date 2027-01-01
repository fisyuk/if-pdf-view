//! who has the mouse over a page with a canvas on it, in the real
//! frame.

use ifpdf_view_commands::{
    Error, Extension, HAND, Icon, KeyEvent, Language, PointerEvent as Event, Reply, TOOL_PICK, Tag,
    Text, Tool, ToolContext, ToolSpec, ToolView,
};
use ifpdf_view_drawing::{EngineRender, Render};
use ifpdf_view_extension::canvas::Area;
use masonry::core::keyboard::KeyState;
use masonry::core::{CursorIcon, PointerScrollEvent, ScrollDelta};
use masonry::dpi::PhysicalPosition;
use serde_json::Value;

use super::page::{Ran, cover};
use super::*;
use crate::testing::{key, pump, rect};
use crate::view::tests::{File, Stub, three_pages};

/// `test.hears`: a tool that keeps the names of what it is told, and shows the boxes the test gives it.
#[derive(Clone, Default)]
struct Hears(Arc<Mutex<Vec<String>>>, Arc<Mutex<Option<Arc<[Tag]>>>>);

impl Hears {
    fn hear(&self, name: String) -> Reply {
        self.0.lock().expect("the list").push(name);
        Reply::Ignored
    }
}

impl Tool for Hears {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            id: "test.hears",
            chord: None,
            icon: Icon("M5 5H19V19H5Z"),
            toolbar: None,
            shape: ifpdf_view_commands::PointerShape::default(),
        }
    }

    fn pointer(&mut self, _: &mut ToolContext<'_>, event: &Event) -> Reply {
        self.hear(first_word(&event.kind))
    }

    fn key(&mut self, _: &mut ToolContext<'_>, _: &KeyEvent) -> Reply {
        self.hear("Key".to_string())
    }

    fn tags(&self, _: &ToolView<'_>) -> Option<Arc<[Tag]>> {
        self.1.lock().expect("the boxes").clone()
    }
}

struct Hearing(Hears);

impl Extension for Hearing {
    fn name(&self) -> &'static str {
        "hearing"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        let tool = self.0.clone();
        r.tool(Box::new(move || Box::new(tool.clone())))?;
        r.texts(Language::ENGLISH, "tool-test-hears = Hears\n")
    }
}

/// The name of a variant.
fn first_word(of: &impl std::fmt::Debug) -> String {
    let name = format!("{of:?}");
    name.split(['(', ' '])
        .next()
        .unwrap_or_default()
        .to_string()
}

pub(super) const MAIN: PointerButton = PointerButton::Primary;
pub(super) const MIDDLE: PointerButton = PointerButton::Auxiliary;

/// The board of each place.
pub(super) type Boards = Box<dyn Fn(CanvasAt) -> Board + Send + Sync>;

/// A window with a page, a canvas over it and the tool that hears in the hand; the mouse keeps its
/// place and its buttons.
pub(super) struct Rig {
    pub(super) bench: Bench,
    hears: Hears,
    pub(super) ran: Ran,
    at: Point,
    held: Vec<PointerButton>,
}

impl Rig {
    fn new(
        name: &str,
        render: Arc<dyn Render>,
        pdf: &[u8],
        boards: &[(&'static str, Board)],
    ) -> Rig {
        let mut covers = Vec::new();
        for (id, board) in boards {
            let board = board.clone();
            covers.push((*id, Box::new(move |_| board.clone()) as Boards));
        }
        let rig = Rig::of(name, render, &File::new(name, pdf), covers);
        for (_, board) in boards {
            board.take();
        }
        rig
    }

    /// With the program of each name over the page, its board by the place.
    pub(super) fn of(
        name: &str,
        render: Arc<dyn Render>,
        file: &File,
        covers: Vec<(&'static str, Boards)>,
    ) -> Rig {
        let hears = Hears::default();
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        (registrar.add(&Hearing(hears.clone()))).expect("the tool registers");
        let mut ran = Ran::default();
        for (id, board) in covers {
            ran = cover(&mut registrar, id, board);
        }
        let mut bench = bench_at(name, registrar, render, (1200, 750), 1.0, None);
        bench.open(file.path());
        bench.run(TOOL_PICK.as_str(), json!({ "id": "test.hears" }));
        let mut rig = Rig {
            bench,
            hears,
            ran,
            at: Point::ZERO,
            held: Vec::new(),
        };
        pump(&mut rig.bench);
        rig.heard();
        rig
    }

    /// The canvas over the page of the pane `at`, the one `over` the lowest.
    pub(super) fn canvas(&self, pane: usize, over: usize) -> WidgetId {
        let surface = self.bench.state.bodies()[pane].surface;
        let surface = self.bench.harness.get_widget_with_id(surface);
        let surface = surface.downcast::<crate::surface::Surface>();
        let mut canvases = surface.expect("the surface").inner().canvases();
        canvases.nth(over).expect("a canvas")
    }

    /// A point of the page's surface in the window.
    fn place(&self, at: [f64; 2]) -> Point {
        in_window(&self.bench.harness, self.canvas(0, 0), at)
    }

    fn state(&self, count: u8) -> PointerState {
        let mut state = PointerState {
            count,
            ..PointerState::default()
        };
        (state.position.x, state.position.y) = (self.at.x, self.at.y);
        for button in &self.held {
            state.buttons.insert(*button);
        }
        state
    }

    fn event(&mut self, event: PointerEvent) {
        self.bench.harness.process_pointer_event(event);
        pump(&mut self.bench);
    }

    /// The pointer moved to a point of the window.
    pub(super) fn to(&mut self, at: Point) {
        self.at = at;
        let current = self.state(0);
        self.event(PointerEvent::Move(PointerUpdate {
            pointer: PRIMARY_MOUSE,
            current,
            coalesced: Vec::new(),
            predicted: Vec::new(),
        }));
    }

    /// The same, to a point of the surface.
    fn over(&mut self, at: [f64; 2]) {
        self.to(self.place(at));
    }

    pub(super) fn down(&mut self, button: PointerButton, count: u8) {
        self.held.push(button);
        let event = PointerButtonEvent {
            pointer: PRIMARY_MOUSE,
            button: Some(button),
            state: self.state(count),
        };
        self.event(PointerEvent::Down(event));
    }

    pub(super) fn up(&mut self, button: PointerButton) {
        self.held.retain(|held| *held != button);
        let event = PointerButtonEvent {
            pointer: PRIMARY_MOUSE,
            button: Some(button),
            state: self.state(1),
        };
        self.event(PointerEvent::Up(event));
    }

    fn click(&mut self, button: PointerButton, at: [f64; 2]) {
        self.over(at);
        self.down(button, 1);
        self.up(button);
    }

    fn wheel(&mut self, y: f64) {
        let event = PointerScrollEvent {
            pointer: PRIMARY_MOUSE,
            delta: ScrollDelta::PixelDelta(PhysicalPosition { x: 0.0, y }),
            state: self.state(0),
        };
        self.event(PointerEvent::Scroll(event));
    }

    /// What the tool was told since the last look.
    fn heard(&self) -> Vec<String> {
        std::mem::take(&mut self.hears.0.lock().expect("the list"))
    }

    /// Whether the pointer's look is a canvas's, as the application asks.
    fn looks(&self) -> bool {
        let canvases = crate::frame::canvases(&self.bench.state);
        super::super::pointed(&self.bench.harness, canvases).is_some()
    }

    fn origin(&self) -> [f64; 2] {
        let view = self.bench.shell.session().view(self.bench.window);
        view.expect("a view").origin()
    }

    pub(super) fn run(&mut self, id: &str, settings: Value) {
        self.bench.run(id, settings);
        pump(&mut self.bench);
    }

    /// What ran by the name `id` since the last look.
    fn runs(&mut self, id: &str) -> Vec<Value> {
        let ran = self.bench.ran().into_iter().filter(|run| run.id == id);
        ran.map(|run| run.settings).collect()
    }

    /// The canvas of `board` shows `areas` from now on.
    fn areas(&mut self, board: &Board, over: usize, areas: Vec<Area>) {
        let canvas = self.canvas(0, over);
        board.change(&mut self.bench.harness, canvas, |canvas| {
            canvas.areas = areas.into()
        });
        pump(&mut self.bench);
        board.take();
    }
}

/// The names of what the part was told since the last look.
pub(super) fn told(board: &Board) -> Vec<String> {
    board.take().iter().map(first_word).collect()
}

fn area(rect: [f64; 4]) -> Area {
    Area {
        rect,
        pointer: wire::PointerShape::EdgeUpright,
    }
}

/// An area 60 pixels wide, a point in it, and one beside it.
const AREA: [f64; 4] = [300.0, 60.0, 360.0, 420.0];
pub(super) const IN: [f64; 2] = [330.0, 200.0];
const BESIDE: [f64; 2] = [420.0, 200.0];

/// A canvas with that area, whose let go press runs its command; what the test changed it shows.
pub(super) fn bordered() -> Board {
    let board = Board::new(Canvas {
        areas: [area(AREA)].into(),
        ..Canvas::default()
    });
    board.told().does = Box::new(|_, act| match act {
        Act::End(_) => Answer {
            run: Some(wire::Invocation::new("cover.run", json!({}))),
            ..Answer::passed()
        },
        Act::Woke => Answer::shown(),
        _ => Answer::passed(),
    });
    board
}

pub(super) const NOTHING: [&str; 0] = [];



#[test]
fn an_area_has_the_mouse_and_the_page_the_rest() {
    let (low, high) = (bordered(), bordered());
    let boards = [("cover", low.clone()), ("upper", high.clone())];
    let mut rig = Rig::new(
        "canvas-whose-mouse",
        Arc::new(Stub),
        &three_pages(),
        &boards,
    );
    let other = [500.0, 60.0, 560.0, 420.0];
    rig.areas(&high, 1, vec![area(other)]);
    rig.run("view.zoom.set", json!({ "scale": 4.0 }));
    rig.to(Point::new(600.0, 2.0));
    told(&low);
    told(&high);
    rig.heard();

    // A move reaches the page under an area too; from the page onto it and off the window there is
    // one `Leave`, the last.
    rig.over(BESIDE);
    assert_eq!((told(&low), rig.looks()), (Vec::new(), false));
    rig.over(IN);
    assert_eq!((told(&low), rig.looks()), (vec!["Over".to_string()], true));
    assert_eq!(rig.bench.harness.cursor_icon(), CursorIcon::ColResize);
    rig.event(PointerEvent::Leave(PRIMARY_MOUSE));
    assert_eq!(told(&low), ["Leave"]);
    assert_eq!(rig.heard(), ["Move", "Move", "Leave"]);

    // A press: in the area the part's, beside it and by another button the page's.
    rig.click(MAIN, IN);
    assert_eq!(told(&low), ["Over", "Down", "End"]);
    assert_eq!(rig.heard(), ["Move"]);
    // The mouse is the page's while it has the press.
    rig.click(PointerButton::Secondary, IN);
    assert_eq!(told(&low), ["Over", "Leave"]);
    rig.click(MAIN, BESIDE);
    assert_eq!(told(&low), NOTHING);
    let heard = rig.heard();
    assert!(
        heard.ends_with(&["Down", "Up"].map(String::from)),
        "{heard:?}"
    );
    // One that began on the page is the page's over the area too.
    rig.down(MAIN, 1);
    rig.over(IN);
    rig.up(MAIN);
    assert_eq!(told(&low), NOTHING);
    let heard = rig.heard();
    assert_eq!(heard, ["Down", "Move", "Up"]);

    // Two canvases, each its own area, the lower one's under the upper canvas.
    assert_eq!(told(&high), NOTHING);
    rig.click(MAIN, [530.0, 200.0]);
    assert_eq!(
        (told(&low), told(&high)),
        (
            Vec::new(),
            ["Over", "Down", "End"].map(String::from).to_vec()
        )
    );

    // Space lends the Hand over an area too.
    rig.over(IN);
    told(&low);
    rig.heard();
    let space = |rig: &mut Rig, state| {
        let event = KeyboardEvent {
            state,
            code: Code::Space,
            key: Key::Character(" ".into()),
            ..KeyboardEvent::default()
        };
        rig.bench
            .harness
            .process_text_event(TextEvent::Keyboard(event));
        pump(&mut rig.bench);
    };
    space(&mut rig, KeyState::Down);
    assert!(!rig.looks());
    let from = rig.origin();
    rig.down(MAIN, 1);
    rig.over([IN[0] - 40.0, IN[1] - 30.0]);
    rig.up(MAIN);
    let to = rig.origin();
    assert_eq!(
        [from[0] - to[0], from[1] - to[1]].map(f64::round),
        [40.0, 30.0]
    );
    space(&mut rig, KeyState::Up);
    assert!(!told(&low).iter().any(|act| act == "Down" || act == "Step"));
    rig.over(IN);
    assert!(rig.looks());

    // And the Hand in the hand does not.
    rig.run(TOOL_PICK.as_str(), json!({ "id": HAND }));
    told(&low);
    rig.click(MAIN, IN);
    assert_eq!(told(&low), ["Over", "Down", "End"]);
}

/// a press that began in an area is the canvas's until its release, wherever it goes and
/// whatever else is pressed meanwhile, and it has one end.
#[test]
fn a_press_in_an_area_has_one_end() {
    let board = bordered();
    let boards = [("cover", board.clone())];
    let mut rig = Rig::new("canvas-press", Arc::new(Stub), &three_pages(), &boards);
    rig.run("view.zoom.set", json!({ "scale": 4.0 }));
    let begin = |rig: &mut Rig| {
        rig.over(IN);
        told(&board);
        rig.heard();
        rig.ran.lock().expect("whole").clear();
        rig.down(MAIN, 1);
    };
    let runs = |rig: &Rig| rig.ran.lock().expect("whole").len();

    // Twenty steps, some past the window.
    begin(&mut rig);
    let from = rig.place(IN);
    for step in 0..20 {
        rig.to(from + Vec2::new(-60.0 * f64::from(step), 3.0));
    }
    assert!(rig.at.x < 0.0, "past the window");
    assert!(rig.looks());
    rig.over(IN);
    rig.up(MAIN);
    let mut whole = vec!["Step"; 23];
    (whole[0], whole[22]) = ("Down", "End");
    assert_eq!(told(&board), whole);
    assert_eq!(rig.heard(), NOTHING);
    assert_eq!(runs(&rig), 1);

    // The middle button goes down and up, and the steps after it are beside the area.
    begin(&mut rig);
    rig.down(MIDDLE, 1);
    rig.up(MIDDLE);
    rig.over(BESIDE);
    rig.over([450.0, 200.0]);
    rig.up(MAIN);
    assert_eq!(told(&board), ["Down", "Step", "Step", "End", "Leave"]);
    assert_eq!((rig.heard(), runs(&rig)), (Vec::new(), 1));

    // The same with the release off the surface: the first move back ends it.
    begin(&mut rig);
    rig.down(MIDDLE, 1);
    rig.up(MIDDLE);
    rig.to(Point::new(600.0, 2.0));
    rig.up(MAIN);
    assert_eq!(
        (told(&board), rig.heard()),
        (vec!["Down".to_string()], Vec::new())
    );
    rig.over(IN);
    assert_eq!(told(&board), ["End", "Over"]);
    assert_eq!((rig.heard(), runs(&rig)), (vec!["Move".to_string()], 1));

    // Let go and taken again at once: the second press of a double click goes along.
    begin(&mut rig);
    rig.up(MAIN);
    rig.down(MAIN, 2);
    for step in 1..=5 {
        rig.over([IN[0] + f64::from(step), IN[1]]);
    }
    rig.up(MAIN);
    let whole = [
        "Down", "End", "Down", "Step", "Step", "Step", "Step", "Step", "End",
    ];
    assert_eq!(told(&board), whole);
    assert_eq!(rig.heard(), NOTHING);

    // The wheel is the page's, which goes on under the press.
    begin(&mut rig);
    rig.wheel(-40.0);
    assert_eq!(rig.heard(), ["Wheel"]);
    rig.run("view.pan", json!({ "dx": 0.0, "dy": -40.0 }));
    assert_eq!(told(&board), ["Down", "Placed"]);
    rig.up(MAIN);
    assert_eq!(told(&board), ["End"]);

    // Escape takes it back, and what comes until the release is nobody's.
    begin(&mut rig);
    key(&mut rig.bench, Code::Escape, &Key::Named(NamedKey::Escape));
    pump(&mut rig.bench);
    assert_eq!(told(&board), ["Down", "Cancel"]);
    rig.over([340.0, 200.0]);
    rig.over(BESIDE);
    rig.over(IN);
    rig.up(MAIN);
    assert_eq!((told(&board), rig.heard()), (Vec::new(), Vec::new()));
    assert_eq!(runs(&rig), 0);
    rig.click(MAIN, IN);
    assert_eq!(told(&board), ["Over", "Down", "End"]);

    // Over the mark of a thing that leaves its box no place: the short pop-up goes with the press, which
    // the surface does not hear of, and is back after it.
    rig.run("view.zoom.set", json!({ "scale": 16.0 }));
    let view = rig.bench.shell.session().view(rig.bench.window);
    let view = view.expect("a view");
    let [right, bottom] = [view.area().width - 30.0, view.area().height - 30.0];
    let corners = [[30.0, 30.0], [30.0, bottom], [right, bottom], [right, 30.0]].map(|at| {
        let shown = view.page_point(at).expect("on the page");
        let at = view.from_shown(shown).expect("in user space");
        [at.x, at.y]
    });
    let thing = Tag {
        corners,
        page: view.page(),
        rows: Content::List(vec![Content::Label(Text::Plain("A thing".to_string()))]),
        color: [0, 0, 220],
        wrong: false,
        first: false,
        series: true,
    };
    *rig.hears.1.lock().expect("the boxes") = Some(Arc::from([thing]));
    let mark = [right, 30.0];
    rig.areas(
        &board,
        0,
        vec![area([right - 20.0, 10.0, right + 20.0, 50.0])],
    );
    let popped = |rig: &Rig| {
        let surface = rig.bench.harness.get_widget(crate::view::SURFACE);
        surface.inner().hovered().is_some()
    };
    rig.over([right - 1.0, 30.0]);
    rig.over(mark);
    assert!(popped(&rig), "on the mark");
    rig.down(MAIN, 1);
    assert!(!popped(&rig), "pressed");
    rig.over([right - 150.0, 90.0]);
    assert!(!popped(&rig), "dragged");
    rig.over(mark);
    rig.up(MAIN);
    rig.over([right - 1.0, 30.0]);
    assert!(popped(&rig), "let go");
}

/// what one takes hold of wins over an area, with its own shape of the pointer, and what
/// was begun goes on over it; the inside of a band yields.
#[test]
fn what_one_takes_hold_of_wins_over_an_area() {
    let board = bordered();
    let boards = [("cover", board.clone())];
    let name = "canvas-and-the-tools";
    let mut rig = Rig::new(name, Arc::new(Stub), &three_pages(), &boards);
    // The pointer's shape at a point with no area there, then with one; whether the area has it.
    let yields = |rig: &mut Rig, at: [f64; 2]| {
        rig.areas(&board, 0, Vec::new());
        rig.over(at);
        let own = rig.bench.harness.cursor_icon();
        rig.areas(&board, 0, vec![area(AREA)]);
        let looks = rig.looks();
        let icon = rig.bench.harness.cursor_icon();
        assert_eq!(
            icon == CursorIcon::ColResize && icon != own,
            looks,
            "{icon:?}"
        );
        assert!(looks || icon == own, "{icon:?}, not {own:?}");
        rig.bench.ran();
        rig.down(MAIN, 1);
        rig.over([at[0] + 5.0, at[1] + 20.0]);
        rig.up(MAIN);
        let told = told(&board);
        assert_eq!(told.iter().any(|act| act == "Down"), looks, "{told:?}");
        looks
    };

    // The ruler: its line ends in the area, and the end is taken there again.
    rig.run(TOOL_PICK.as_str(), json!({ "id": "view.tape" }));
    rig.click(MAIN, BESIDE);
    told(&board);
    rig.bench.ran();
    rig.click(MAIN, IN);
    assert_eq!(told(&board), NOTHING);
    assert_eq!(rig.runs("tape.set").len(), 1, "the line ends there");
    assert!(!yields(&mut rig, IN));
    assert_eq!(rig.runs("tape.set").len(), 1, "the end went along");
    // On the line, away from its ends, and with nothing begun.
    assert!(yields(&mut rig, [350.0, 120.0]));
    assert_eq!(rig.runs("tape.set"), Vec::<Value>::new());

    // The gauge: its band from 100 to 300 across the page.
    rig.run(TOOL_PICK.as_str(), json!({ "id": "view.gauge" }));
    for at in [[250.0, 100.0], [250.0, 300.0]] {
        rig.click(MAIN, at);
    }
    assert_eq!(rig.runs("gauge.set").len(), 1);
    assert!(yields(&mut rig, IN), "inside the band");
    assert_eq!(rig.runs("gauge.set"), Vec::<Value>::new());
    assert!(!yields(&mut rig, [330.0, 300.0]), "the band's line");
    assert_eq!(rig.runs("gauge.set").len(), 1);

    // A sign at the page.
    let board = bordered();
    let boards = [("cover", board.clone())];
    let pdf = ifpdf_view_document::testing::repairs_pdf();
    let mut rig = Rig::new("canvas-and-a-sign", Arc::new(EngineRender), &pdf, &boards);
    rig.run("view.zoom.set", json!({ "scale": 4.0 }));
    rig.areas(&board, 0, vec![area([0.0, 0.0, 2000.0, 2000.0])]);
    let sign = {
        let surface = rig.bench.harness.get_widget(crate::view::SURFACE);
        let children = surface.children();
        let sign = children
            .iter()
            .find(|child| child.short_type_name() == "PageSign");
        sign.expect("a sign").id()
    };
    let at = rect(&rig.bench, sign).center();
    rig.to(at);
    assert!(!rig.looks());
    assert_eq!(rig.bench.harness.cursor_icon(), CursorIcon::Default);
    told(&board);
    rig.down(MAIN, 1);
    rig.up(MAIN);
    // What the sign runs may move the page.
    let told = told(&board);
    assert!(told.iter().all(|act| act == "Placed"), "{told:?}");
    rig.to(at + Vec2::new(0.0, 60.0));
    assert!(rig.looks());
}
