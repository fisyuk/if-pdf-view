//! The checks of a canvas at the toolkit's harness, whose pictures the processor draws.
//! Its part is registered, as a program's own is.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use ifpdf_ui::look::color::FOCUS;
use ifpdf_ui::look::size::LINE;
use ifpdf_view_commands::{
    Attendant, Attending, CanvasAt, CanvasParts, Content, Mods, OwnPart, PanelView, Registrar,
    Session, Texts, Turn, ViewExtension, WINDOW_DRAWER, WindowId as SessionId, WindowRequest,
};
use ifpdf_view_extension as wire;
use ifpdf_view_extension::canvas::{
    self as form, Act, Answer, Canvas, Hover, Layer, Line, Named, PageAt, Paint, Part, Path,
    Picture, Place, Press, State, Step, Thing, Waker,
};
use masonry::accesskit::{Action, ActionRequest, NodeId, Role, TreeId};
use masonry::core::keyboard::{Code, Key, Modifiers, NamedKey};
use masonry::core::{
    KeyboardEvent, NewWidget, PointerButton, PointerButtonEvent, PointerEvent, PointerState,
    PointerUpdate, TextEvent, Widget, WidgetId,
};
use masonry::kurbo::{Affine, BezPath, ParamCurveArclen, Point, Rect, Vec2};
use masonry::layout::AsUnit;
use masonry::widgets::{Button, Flex, SizedBox};
use masonry_testing::{PRIMARY_MOUSE, TestHarness, TestHarnessParams};
use serde_json::json;

mod mouse;
mod page;
mod panes;

use super::layer::cut;
use super::{CanvasView, Counted, Pressing, counted, modifiers, tend};
use crate::menu::Platform;
use crate::testing::{Bench, bench_at, default_property_set, nodes_of, reader};
use crate::widgets::scroll::Scroll;

const PLAIN: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
const RED: [u8; 4] = [255, 0, 0, 255];
const PRIMARY: Mods = Mods {
    primary: true,
    ..Mods::NONE
};

/// What a part does with an act.
type Does = Box<dyn FnMut(&mut Canvas, &Act) -> Answer + Send>;

/// What a part shows, what it does and what it was told.
struct Told {
    canvas: Canvas,
    does: Does,
    told: Vec<Act>,
    /// The names of the acts, and `Show` and `Gone` among them, but for the size.
    order: Vec<String>,
    wake: Option<Waker>,
    /// The page as the part last had it.
    page: Option<PageAt>,
    /// A point of the canvas, and with the next act its point of the page and that one's here.
    asks: Option<[f64; 2]>,
    answered: Option<([f64; 2], [f64; 2])>,
}

/// The state a test shares with its part, as a program does.
#[derive(Clone)]
struct Board(Arc<Mutex<Told>>);

impl Board {
    fn new(canvas: Canvas) -> Board {
        let does = |_: &mut Canvas, act: &Act| match act {
            Act::Woke => Answer::shown(),
            _ => Answer::passed(),
        };
        Board(Arc::new(Mutex::new(Told {
            canvas,
            does: Box::new(does),
            told: Vec::new(),
            order: Vec::new(),
            wake: None,
            page: None,
            asks: None,
            answered: None,
        })))
    }

    /// A red square one drags; let go, it opens the panel's own window.
    fn square() -> Board {
        let square = form::Rect {
            rect: [20.0, 20.0, 60.0, 60.0],
            fill: Some(Paint::Data(RED)),
            ..form::Rect::default()
        };
        let board = Board::of(vec![square.into()], PLAIN);
        board.told().does = Box::new(|canvas, act| {
            let at = &mut canvas.layers[0].at;
            match act {
                Act::Step(press) => {
                    (at[4], at[5]) = (press.at[0] - press.from[0], press.at[1] - press.from[1]);
                    Answer::shown()
                }
                Act::Cancel(_) => {
                    *at = PLAIN;
                    Answer::shown()
                }
                Act::End(_) => Answer {
                    run: Some(wire::Invocation::new(OPEN, json!({ "on": true }))),
                    ..Answer::shown()
                },
                Act::Woke => Answer::shown(),
                _ => Answer::passed(),
            }
        });
        board
    }

    /// One layer of `things`, moved by `at`.
    fn of(things: Vec<Thing>, at: [f64; 6]) -> Board {
        Board::new(Canvas {
            mark: 7,
            layers: vec![Layer {
                id: 1,
                at,
                things: things.into(),
                ..Layer::default()
            }],
            ..Canvas::default()
        })
    }

    fn told(&self) -> MutexGuard<'_, Told> {
        self.0.lock().expect("whole")
    }

    /// What the part was told since the last look, but for its size.
    fn take(&self) -> Vec<Act> {
        let told = std::mem::take(&mut self.told().told);
        (told.into_iter())
            .filter(|act| !matches!(act, Act::Sized))
            .collect()
    }

    /// The names of what came to the part since the last look, in their order.
    fn order(&self) -> Vec<String> {
        std::mem::take(&mut self.told().order)
    }

    /// Changed and called three times from a thread of the program.
    fn call(&self, edit: impl FnOnce(&mut Canvas)) {
        let wake = {
            let mut told = self.told();
            edit(&mut told.canvas);
            told.wake.clone().expect("it was shown")
        };
        let other = std::thread::spawn(move || (0..3).for_each(|_| wake.wake()));
        other.join().expect("it called");
    }

    /// Changed from outside, as a program's command changes it.
    fn change<W: Widget>(
        &self,
        harness: &mut TestHarness<W>,
        canvas: WidgetId,
        edit: impl FnOnce(&mut Canvas),
    ) {
        let wake = {
            let mut told = self.told();
            edit(&mut told.canvas);
            told.wake.clone().expect("it was shown")
        };
        wake.wake();
        harness.edit_widget_with_id(canvas, |mut canvas| {
            CanvasView::woke(&mut canvas.downcast());
        });
    }
}

/// The part of a board: the state outlives it.
struct OnBoard(Board);

impl Part for OnBoard {
    fn show(&mut self, at: &Place<'_>) -> Canvas {
        let mut told = self.0.told();
        told.wake = Some(at.wake.clone());
        told.page = at.page;
        told.order.push("Show".to_string());
        told.canvas.clone()
    }

    fn event(&mut self, at: &Place<'_>, act: &Act) -> Answer {
        let mut told = self.0.told();
        told.page = at.page;
        let asked = told.asks.take().and_then(|point| at.on_page(point));
        told.answered = asked.and_then(|point| Some((point, at.from_page(point)?)));
        let Told {
            canvas,
            does,
            told,
            order,
            ..
        } = &mut *told;
        let name = format!("{act:?}");
        let name = name.split(['(', ' ']).next().unwrap_or_default();
        if !matches!(act, Act::Sized | Act::Over(_)) {
            order.push(name.to_string());
        }
        told.push(act.clone());
        does(canvas, act)
    }
}

impl Drop for OnBoard {
    fn drop(&mut self) {
        self.0.told().order.push("Gone".to_string());
    }
}

const SHELF: &str = "shop.shelf";
const OPEN: &str = "shop.open";

/// A guest whose panel is one canvas, in a drawer and in a window of its own.
#[derive(Clone, Default)]
struct Shop {
    /// The own window shows no canvas.
    bare: Arc<AtomicBool>,
    /// The own window asked for over a document window, or closed.
    asked: Arc<Mutex<Option<(u64, bool)>>>,
}

/// The attendant that opens the shop's window: no guest does.
struct Opener(Shop);

impl Attendant for Opener {
    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        let asked = self.0.asked.lock().expect("whole").take();
        if let Some((window, on)) = asked {
            let (window, panel) = (SessionId(window), SHELF);
            cx.request(WindowRequest::PanelWindow { window, panel, on });
        }
        Turn::default()
    }
}

impl wire::Guest for Shop {
    fn declare(&self) -> wire::Declaration {
        let ftl = "shop-name = The Shop\npanel-shop-shelf = Shelf\ncommand-shop-open = Shelf\n    \
                   .description = Opens the shelf.\n";
        wire::Declaration {
            about: wire::About {
                id: "shop".to_string(),
                version: "1.0".to_string(),
                author: "The Shop".to_string(),
                name: "shop-name".to_string(),
                about: "shop-name".to_string(),
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: ftl.to_string(),
            }],
            commands: vec![wire::CommandDecl {
                id: OPEN.to_string(),
                settings: json!({
                    "type": "object",
                    "properties": { "on": { "type": "boolean" } },
                }),
                output: json!({ "type": "object" }),
                ..wire::CommandDecl::default()
            }],
            panels: vec![wire::PanelDecl {
                id: SHELF.to_string(),
                place: wire::PanelPlace::Work(wire::PanelFace::default()),
                contexts: Vec::new(),
                full_mode: false,
                title: "panel-shop-shelf".to_string(),
                window: Some(wire::OwnWindow::new(OPEN)),
            }],
            ..wire::Declaration::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let canvas = wire::Content::Canvas {
            id: "sheet".to_string(),
            ratio: 0.6,
            name: wire::Text::Plain("Sheet".to_string()),
        };
        Ok(match request {
            wire::Request::Panel { .. } => wire::Response::Content(Some(canvas)),
            wire::Request::Window { .. } => {
                let title = wire::Text::Plain("Shelf".to_string());
                let shown = (!self.bare.load(Ordering::SeqCst)).then_some(canvas);
                wire::Response::Window(Box::new(wire::WindowContent::new(title).picture(shown)))
            }
            wire::Request::Run {
                window, settings, ..
            } => {
                let on = settings["on"].as_bool().expect("whether it opens");
                *self.asked.lock().expect("whole") = window.map(|window| (window, on));
                wire::Response::Output(json!({}))
            }
            _ => wire::Response::Done,
        })
    }
}

/// View with the shop, `board` the state of each place.
fn registrar(shop: Shop, board: impl Fn(CanvasAt) -> Board + Send + Sync + 'static) -> Registrar {
    let opener = Opener(shop.clone());
    let own: OwnPart = Box::new(move |registrar| {
        registrar.attendant(Box::new(opener))?;
        let make = move |at: CanvasAt| Box::new(OnBoard(board(at))) as Box<dyn Part>;
        registrar.canvas(SHELF, "sheet", Box::new(make))
    });
    let mut registrar = Registrar::new();
    registrar.add(&ViewExtension).expect("View registers");
    let guest = Arc::new(move || Box::new(shop.clone()) as Box<dyn wire::Guest>);
    (registrar.guest_module_with(guest, own)).expect("it registers");
    registrar
}

/// A program that lays an empty canvas over each page, put into `registrar`.
pub(crate) fn empty_cover(registrar: &mut Registrar) {
    page::cover(registrar, "cover", |_| Board::new(Canvas::default()));
}

/// A program over the page, put into `registrar`, and what lays its picture there once a page is, a new one
/// at each call: as large as the surface, in the page's numbers, cut in the middle.
pub(crate) fn curtain(registrar: &mut Registrar) -> impl FnMut(&mut Bench) + use<> {
    let board = Board::new(Canvas::default());
    let mut pixels = None;
    let own = board.clone();
    page::cover(registrar, "cover", move |_| own.clone());
    move |bench| {
        let canvas = crate::frame::canvases(&bench.state)
            .next()
            .expect("the canvas");
        let page = board.told().page.expect("there is a page");
        let [left, top, right, bottom] = page.seen;
        let [width, height] = [right - left, bottom - top];
        let pixels = pixels
            .get_or_insert_with(|| Arc::new([0, 120, 200, 255].repeat((width * height) as usize)));
        let image = wire::Image::new(width as u32, height as u32, pixels.clone());
        let picture = Picture::new(image.expect("an image"), page.seen);
        board.change(&mut bench.harness, canvas, |canvas| {
            canvas.layers = vec![Layer {
                over: form::Over::Page,
                at: page.by_pixels(),
                cut: Some([width / 2.0, 0.0, width, height]),
                things: [picture.into()].into(),
                ..Layer::default()
            }];
        });
    }
}

/// The canvas of `board` as its panel names it, and the table that has its part.
fn stood(board: &Board) -> (Content, CanvasParts) {
    let board = board.clone();
    let registrar = registrar(Shop::default(), move |_| board.clone());
    let mut session = Session::new(Arc::new(crate::view::tests::Stub));
    registrar
        .give_points(&mut session)
        .expect("the points hold");
    let window = session.open_window();
    let panel = registrar.find_panel(SHELF).expect("the panel");
    let content = panel.content(&PanelView::new(&session, window));
    (content, registrar.canvas_parts(Arc::new(|| {})))
}

/// The states of the places a part was made for, each once however often it was.
type Made = Arc<Mutex<Vec<(CanvasAt, Board)>>>;

/// The program's window with the shop, a red square in each place.
fn program(shop: &Shop) -> (Bench, Made) {
    let made = Made::default();
    let places = Arc::clone(&made);
    let registrar = registrar(shop.clone(), move |at| {
        let mut places = places.lock().expect("whole");
        let was = places.iter().find(|(of, _)| *of == at);
        let board = was.map_or_else(Board::square, |(_, board)| board.clone());
        places.push((at, board.clone()));
        board
    });
    let render = Arc::new(crate::view::tests::Stub);
    let bench = bench_at("ifPDF View", registrar, render, (1200, 750), 1.0, None);
    (bench, made)
}

/// The state of a place, and how often its part was made.
fn of_place(made: &Made, window: SessionId, own_window: bool) -> (Board, usize) {
    let places = made.lock().expect("whole");
    let own = |(at, _): &&(CanvasAt, Board)| (at.window, at.own_window) == (window, own_window);
    let boards: Vec<_> = places.iter().filter(own).collect();
    let (_, board) = boards.first().expect("a part was made for it");
    (board.clone(), boards.len())
}

/// Pressed on the square and dragged by 40 and 10 pixels; the button is still held.
fn begin<W: Widget>(harness: &mut TestHarness<W>, canvas: WidgetId) {
    let [from, to] = [[30.0, 30.0], [70.0, 40.0]].map(|at| in_window(harness, canvas, at));
    harness.mouse_move(from);
    harness.mouse_button_press(Some(PointerButton::Primary));
    harness.mouse_move(to);
}

/// The part was told of one press and a step. The canvas may have had the focus before.
fn assert_begun(board: &Board) {
    let told = board.order();
    let begun = told
        .iter()
        .filter(|name| *name != "Show" && *name != "Focus");
    assert_eq!(begun.collect::<Vec<_>>(), ["Down", "Step"]);
}

/// The press was taken back once, then the focus was gone. The canvas that comes in its place may
/// have it again.
fn assert_ended(board: &Board) {
    let mut told = board.order();
    told.retain(|name| name != "Show");
    assert_eq!(told[..told.len().min(2)], ["Cancel", "Focus"]);
    assert!(told[2..].iter().all(|name| name == "Focus"), "{told:?}");
}

/// What came to the part as its canvas did, but for the focus.
fn came(board: &Board) -> Vec<String> {
    let mut told = board.order();
    told.retain(|name| name != "Focus");
    told
}

/// Whether the ring is round the canvas: the color at the middle of its left edge.
fn ringed<W: Widget>(harness: &mut TestHarness<W>, canvas: WidgetId) -> bool {
    let middle = harness
        .get_widget_with_id(canvas)
        .ctx()
        .content_box()
        .center()
        .y;
    color_at(harness, canvas, [1.0, middle]) == FOCUS.to_rgba8().to_u8_array()
}

/// The color at a point of the canvas.
fn color_at<W: Widget>(harness: &mut TestHarness<W>, canvas: WidgetId, at: [f64; 2]) -> [u8; 4] {
    let at = in_window(harness, canvas, at);
    harness.render().get_pixel(at.x as u32, at.y as u32).0
}

fn harness<W: Widget>(root: NewWidget<W>, size: (u32, u32)) -> TestHarness<W> {
    assert!(
        std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
        "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
    );
    let mut params = TestHarnessParams::default();
    params.window_size = size.into();
    TestHarness::create_with(default_property_set(), root, params)
}

/// A window of `size` that is the canvas of `board`, and the canvas in it.
fn window_of(board: &Board, size: (u32, u32)) -> (TestHarness<SizedBox>, WidgetId) {
    let (content, parts) = stood(board);
    let built = crate::content::build(&Texts::new(), &content, false, &mut Vec::new());
    let canvas = built.id();
    let whole = SizedBox::new(built)
        .width(f64::from(size.0).px())
        .height(f64::from(size.1).px());
    let mut harness = harness(NewWidget::new(whole), size);
    tend(
        harness.render_root(),
        [canvas],
        &parts,
        Platform::Linux,
        &Pressing::default(),
    );
    (harness, canvas)
}

/// The point of the canvas in the window.
fn in_window<W: Widget>(harness: &TestHarness<W>, canvas: WidgetId, at: [f64; 2]) -> Point {
    let canvas = harness.get_widget_with_id(canvas);
    canvas.ctx().to_window(Point::new(at[0], at[1]))
}

/// what a part is told, and the ring of the focus that came by the keyboard. The toolkit tells no widget of a modifier at rest, nobody of a cancel,
/// and a picture takes every step of the wheel.
#[test]
fn a_part_is_told_what_is_done() {
    let board = Board::of(Vec::new(), PLAIN);
    let (content, parts) = stood(&board);
    let built = crate::content::build(&Texts::new(), &content, false, &mut Vec::new());
    let canvas = built.id();
    let next = NewWidget::new(Button::with_text("Next"));
    let button = next.id();
    let column = Flex::column()
        .with_fixed(NewWidget::new(
            SizedBox::new(built).width(200.0.px()).height(120.0.px()),
        ))
        .with_fixed(next)
        .with_fixed(NewWidget::new(SizedBox::empty().height(900.0.px())));
    let mut harness = harness(
        NewWidget::new(Scroll::new(NewWidget::new(column))),
        (240, 300),
    );
    tend(
        harness.render_root(),
        [canvas],
        &parts,
        Platform::Linux,
        &Pressing::default(),
    );
    let to = |harness: &TestHarness<_>, at| in_window(harness, canvas, at);
    let mods = |on: Mods| wire::Mods {
        primary: on.primary,
        ..wire::Mods::default()
    };
    let hover = |at, on| {
        let mut hover = Hover::new(at);
        hover.mods = mods(on);
        Act::Over(hover)
    };
    assert_eq!(
        board.take(),
        [],
        "it was asked what stands, and told nothing"
    );

    // No button held: Command down and up with the pointer at rest, then the pointer goes off.
    harness.mouse_move(to(&harness, [50.0, 40.0]));
    for on in [PRIMARY, PRIMARY, Mods::NONE] {
        modifiers(harness.render_root(), [canvas], on);
    }
    let at = [50.0, 40.0];
    let rest = [Mods::NONE, PRIMARY, Mods::NONE].map(|on| hover(at, on));
    assert_eq!(board.take(), rest);
    harness.mouse_move(to(&harness, [50.0, 250.0]));
    assert_eq!(board.take(), [Act::Leave]);
    for on in [PRIMARY, Mods::NONE] {
        modifiers(harness.render_root(), [canvas], on);
    }
    assert_eq!(board.take(), [], "the pointer is elsewhere");

    // A drag: the modifier with no move between, past the edge with the button held, its end.
    let press = |at, dragged, on| {
        let mut press = Press::new(at);
        press.from = [50.0, 40.0];
        press.dragged = dragged;
        press.mods = mods(on);
        press.seen = 7;
        press
    };
    harness.mouse_move(to(&harness, [50.0, 40.0]));
    board.take();
    harness.mouse_button_press(Some(PointerButton::Primary));
    harness.mouse_move(to(&harness, [52.0, 40.0]));
    harness.mouse_move(to(&harness, [70.0, 45.0]));
    modifiers(harness.render_root(), [canvas], PRIMARY);
    modifiers(harness.render_root(), [canvas], Mods::NONE);
    harness.mouse_move(to(&harness, [70.0, 180.0]));
    harness.mouse_button_release(Some(PointerButton::Primary));
    let drag = [
        Act::Down(press([50.0, 40.0], false, Mods::NONE)),
        Act::Focus(true),
        Act::Step(press([52.0, 40.0], false, Mods::NONE)),
        Act::Step(press([70.0, 45.0], true, Mods::NONE)),
        Act::Step(press([70.0, 45.0], true, PRIMARY)),
        Act::Step(press([70.0, 45.0], true, Mods::NONE)),
        Act::Step(press([70.0, 180.0], true, Mods::NONE)),
        Act::End(press([70.0, 180.0], true, Mods::NONE)),
        Act::Leave,
    ];
    assert_eq!(board.take(), drag);
    assert!(!ringed(&mut harness, canvas), "a press brings no ring");

    // The pointer is taken away: what the drag did goes back.
    harness.mouse_move(to(&harness, [50.0, 40.0]));
    harness.mouse_button_press(Some(PointerButton::Primary));
    harness.mouse_move(to(&harness, [90.0, 40.0]));
    board.take();
    harness.process_pointer_event(PointerEvent::Cancel(PRIMARY_MOUSE));
    let gone = press([90.0, 40.0], true, Mods::NONE);
    assert_eq!(board.take(), [Act::Cancel(gone)]);

    // A key comes to the part first; the one it has no use for is the window's.
    board.told().does = Box::new(|_, act| match act {
        Act::Key(key) if key.key == "G" => Answer::taken(),
        _ => Answer::passed(),
    });
    for (key, code, taken) in [("g", Code::KeyG, true), ("h", Code::KeyH, false)] {
        let event = TextEvent::Keyboard(KeyboardEvent {
            code,
            key: Key::Character(key.to_string()),
            ..KeyboardEvent::default()
        });
        assert_eq!(harness.process_text_event(event).is_handled(), taken);
        let told = board.take();
        let [Act::Key(told)] = &told[..] else {
            panic!("{told:?}");
        };
        assert_eq!(told.key, key.to_uppercase());
    }
    harness.press_tab_key(false);
    assert_eq!(harness.focused_widget_id(), Some(button));
    assert_eq!(board.take(), [Act::Focus(false)], "Tab is told to nobody");
    harness.press_tab_key(true);
    assert_eq!(board.take(), [Act::Focus(true)]);
    assert!(ringed(&mut harness, canvas), "it came by the keyboard");

    // The part has no use for the wheel: the section scrolls by it.
    harness.mouse_move(to(&harness, [50.0, 40.0]));
    board.take();
    harness.mouse_wheel(Vec2::new(0.0, -30.0));
    let wheel = board.take();
    assert!(
        matches!(wheel.first(), Some(Act::Wheel(wheel)) if wheel.by[1] < 0.0),
        "{wheel:?}"
    );
    assert!(harness.root_widget().inner().offset() > 0.0);
}

/// A press whose release never came ends with the first event without its button, and the second press
/// of a double click has the moves past the edge as the first does. Defect: a hover drags on with no
/// button held, and a part is told of half a double click's press.
#[test]
fn a_press_ends_without_its_release() {
    let board = Board::of(Vec::new(), PLAIN);
    let (content, parts) = stood(&board);
    let built = crate::content::build(&Texts::new(), &content, false, &mut Vec::new());
    let canvas = built.id();
    let place = SizedBox::new(built).width(200.0.px()).height(120.0.px());
    let column = Flex::column().with_fixed(NewWidget::new(place));
    let mut harness = harness(NewWidget::new(column), (240, 300));
    tend(
        harness.render_root(),
        [canvas],
        &parts,
        Platform::Linux,
        &Pressing::default(),
    );
    let state = |harness: &TestHarness<_>, at, held: &[PointerButton], count| {
        let at = in_window(harness, canvas, at);
        let mut state = PointerState {
            count,
            ..PointerState::default()
        };
        (state.position.x, state.position.y) = (at.x, at.y);
        for button in held {
            state.buttons.insert(*button);
        }
        state
    };
    let to = |harness: &mut TestHarness<_>, at, held: &[PointerButton]| {
        let current = state(harness, at, held, 0);
        harness.process_pointer_event(PointerEvent::Move(PointerUpdate {
            pointer: PRIMARY_MOUSE,
            current,
            coalesced: Vec::new(),
            predicted: Vec::new(),
        }));
    };
    let press =
        |harness: &TestHarness<_>, at, button, held: &[PointerButton], count| PointerButtonEvent {
            pointer: PRIMARY_MOUSE,
            button: Some(button),
            state: state(harness, at, held, count),
        };
    // What was told, with its place but for the focus.
    let told = || {
        let places = board.take().into_iter().filter_map(|act| match act {
            Act::Down(press) => Some(("Down", press.at)),
            Act::Step(press) => Some(("Step", press.at)),
            Act::End(press) => Some(("End", press.at)),
            Act::Double(press) => Some(("Double", press.at)),
            Act::Over(hover) => Some(("Over", hover.at)),
            Act::Leave => Some(("Leave", [0.0; 2])),
            Act::Focus(_) => None,
            other => panic!("{other:?}"),
        });
        places.collect::<Vec<_>>()
    };
    let (main, middle) = (PointerButton::Primary, PointerButton::Auxiliary);
    let (inside, step, back) = ([50.0, 40.0], [70.0, 45.0], [60.0, 50.0]);
    let (off, further) = ([50.0, 180.0], [50.0, 200.0]);

    // The release was off the window; the pointer comes back over the canvas, or beside it.
    for (next, last) in [(back, ("Over", back)), (further, ("Leave", [0.0; 2]))] {
        to(&mut harness, inside, &[]);
        let down = press(&harness, inside, main, &[main], 1);
        harness.process_pointer_event(PointerEvent::Down(down));
        to(&mut harness, step, &[main]);
        to(&mut harness, off, &[main]);
        to(&mut harness, next, &[]);
        let drag = [
            ("Over", inside),
            ("Down", inside),
            ("Step", step),
            ("Step", off),
            ("End", off),
            last,
        ];
        assert_eq!(told(), drag);
        // The capture went with it.
        to(&mut harness, further, &[]);
        let left = if next == back {
            vec![("Leave", [0.0; 2])]
        } else {
            Vec::new()
        };
        assert_eq!(told(), left);
    }

    // The middle button goes down and up in the press, and the release is off the canvas.
    to(&mut harness, inside, &[]);
    let down = press(&harness, inside, main, &[main], 1);
    harness.process_pointer_event(PointerEvent::Down(down));
    let down = press(&harness, inside, middle, &[main, middle], 1);
    harness.process_pointer_event(PointerEvent::Down(down));
    let up = press(&harness, inside, middle, &[main], 1);
    harness.process_pointer_event(PointerEvent::Up(up));
    to(&mut harness, off, &[main]);
    let up = press(&harness, off, main, &[], 1);
    harness.process_pointer_event(PointerEvent::Up(up));
    to(&mut harness, back, &[]);
    let drag = [
        ("Over", inside),
        ("Down", inside),
        ("End", inside),
        ("Over", back),
    ];
    assert_eq!(told(), drag);

    // The second press of a double click: its moves past the edge, its release there.
    let down = press(&harness, back, main, &[main], 2);
    harness.process_pointer_event(PointerEvent::Down(down));
    to(&mut harness, off, &[main]);
    to(&mut harness, further, &[main]);
    let up = press(&harness, further, main, &[], 2);
    harness.process_pointer_event(PointerEvent::Up(up));
    to(&mut harness, off, &[]);
    let double = [
        ("Double", back),
        ("Over", off),
        ("Over", further),
        ("Leave", [0.0; 2]),
    ];
    assert_eq!(told(), double);
}

/// an act brings the mark of the canvas that was on the screen as it was done. Defect: the mark of
/// the newest canvas, which no redraw has shown yet.
#[test]
fn a_press_brings_the_mark_on_the_screen() {
    let board = Board::of(Vec::new(), PLAIN);
    let (mut harness, canvas) = window_of(&board, (200, 120));
    let redraw = |harness: &mut TestHarness<_>| {
        harness.animate_ms(16);
        harness.redraw();
    };
    let seen = |harness: &mut TestHarness<_>| {
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_button_release(Some(PointerButton::Primary));
        let down = board.take().into_iter().find_map(|act| match act {
            Act::Down(press) => Some(press.seen),
            Act::Double(press) => Some(press.seen),
            _ => None,
        });
        down.expect("it was pressed")
    };
    redraw(&mut harness);
    harness.mouse_move(in_window(&harness, canvas, [50.0, 40.0]));
    board.change(&mut harness, canvas, |canvas| canvas.mark = 8);
    assert_eq!(seen(&mut harness), 7);
    redraw(&mut harness);
    assert_eq!(seen(&mut harness), 8);
}

/// An image whose pixels are counted from their places.
fn pixels(side: u32, of: impl Fn(u32, u32) -> [u8; 4]) -> Arc<wire::Image> {
    let all = (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
    let bytes: Vec<u8> = all.flat_map(|(x, y)| of(x, y)).collect();
    wire::Image::new(side, side, Arc::new(bytes)).expect("an image")
}

/// a turned image with a clear ground over another one. Every channel of every pixel lies
/// between the two colors. Defect: the alpha multiplied in after the filter, or told as multiplied
/// already, which puts a dark or a white rim round every turned layer.
#[test]
fn a_turned_image_has_no_rim() {
    let [under, upon] = [[40, 90, 200], [220, 180, 60]];
    let lower = pixels(64, |_, _| [under[0], under[1], under[2], 255]);
    // A disc of one color whose clear ground hides black on its left and white on its right.
    let upper = pixels(60, |x, y| {
        let far = (f64::from(x) - 29.5).hypot(f64::from(y) - 29.5);
        match far < 24.0 {
            true => [upon[0], upon[1], upon[2], 255],
            false if x < 30 => [0, 0, 0, 0],
            false => [255, 255, 255, 0],
        }
    });
    let things = vec![
        // It covers the canvas, whatever the turn of the layer.
        Picture::new(lower, [-400.0, -400.0, 400.0, 400.0]).into(),
        Picture::new(upper, [-90.0, -90.0, 90.0, 90.0]).into(),
    ];
    let (sin, cos) = 17.0_f64.to_radians().sin_cos();
    let board = Board::of(things, [cos, sin, -sin, cos, 120.0, 120.0]);
    let (mut harness, _) = window_of(&board, (240, 240));
    let mut seen = [0, 0];
    for pixel in harness.render().pixels() {
        let [r, g, b, a] = pixel.0;
        let pixel = [r, g, b];
        for channel in 0..3 {
            let (low, high) = (
                under[channel].min(upon[channel]).saturating_sub(2),
                under[channel].max(upon[channel]).saturating_add(2),
            );
            assert!(
                (low..=high).contains(&pixel[channel]),
                "{pixel:?} of {under:?} and {upon:?}"
            );
        }
        assert_eq!(a, 255);
        seen[0] += usize::from(pixel == under);
        seen[1] += usize::from(pixel == upon);
    }
    assert!(seen.iter().all(|count| *count > 1000), "{seen:?}");
}

/// what a screen reader has of a canvas, for no picture shows it: its name and its named parts
/// where their layer stands now, the one with the focus read while the focus is the canvas's; its
/// press, and none for one that is off.
#[test]
fn a_screen_reader_has_the_named_parts() {
    let named = |id, role, name: &str, state, focus| Named {
        id,
        layer: 1,
        // Each on a line of its own.
        rect: [
            10.0,
            30.0 * f64::from(id),
            90.0,
            30.0 * f64::from(id) + 20.0,
        ],
        role,
        name: name.to_string(),
        state,
        focus,
    };
    let board = Board::of(Vec::new(), PLAIN);
    board.told().canvas.named = Arc::new([
        named(0, form::Role::Button, "Add", State::Off, false),
        named(1, form::Role::Row, "First", State::Chosen, false),
        named(2, form::Role::Row, "Second", State::Rest, true),
        named(3, form::Role::Image, "Plan", State::Rest, false),
    ]);
    let (mut harness, canvas) = window_of(&board, (300, 200));
    board.change(&mut harness, canvas, |canvas| {
        canvas.layers[0].at = [1.0, 0.0, 0.0, 1.0, 40.0, 25.0];
    });
    harness.press_tab_key(false);
    assert_eq!(harness.focused_widget_id(), Some(canvas));
    assert_eq!(reader(&mut harness), (Role::ListItem, "Second".to_string()));
    let whole = nodes_of(&mut harness, &[Role::Canvas]);
    assert_eq!(whole.len(), 1);
    assert_eq!(whole[0].1.label(), Some("Sheet"));

    let parts = nodes_of(&mut harness, &[Role::Button, Role::ListItem, Role::Image]);
    let said = |(_, node): &(NodeId, masonry::accesskit::Node)| {
        let state = (node.is_disabled(), node.is_selected() == Some(true));
        (
            node.role(),
            node.label().unwrap_or_default().to_string(),
            state,
        )
    };
    let expected = [
        (Role::Button, "Add", (true, false)),
        (Role::ListItem, "First", (false, true)),
        (Role::ListItem, "Second", (false, false)),
        (Role::Image, "Plan", (false, false)),
    ];
    let expected = expected.map(|(role, name, state)| (role, name.to_string(), state));
    assert_eq!(parts.iter().map(said).collect::<Vec<_>>(), expected);
    board.take();
    for (nth, (id, _)) in parts.iter().enumerate() {
        let tree = harness.access_tree();
        let node = (tree.state()).node_by_tree_local_id(*id, TreeId::ROOT);
        let at = node.expect("a node").bounding_box().expect("a place");
        let top = 25.0 + 30.0 * nth as f64;
        assert_eq!([at.x0, at.y0, at.x1, at.y1], [50.0, top, 130.0, top + 20.0]);
        harness.process_access_event(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: *id,
            data: None,
        });
    }
    assert_eq!(board.take(), [1, 2, 3].map(Act::Named));
}

/// a dashed line far longer than the canvas is cut before it is dashed, and its dashes stand where
/// they would without the cut; a layer that goes on by its shift alone still has it. Defects: dashes that
/// jump at the cut, and a line that ends where the canvas ended as it was recorded.
#[test]
fn a_long_dashed_line_is_cut_in_step() {
    const SIZE: (u32, u32) = (210, 60);
    let period = 7.0 * LINE.get();
    let drawn = |from: f64, to: f64| {
        let line = Path {
            steps: Arc::new([Step::Move([from, 30.5]), Step::Line([to, 30.5])]),
            line: Some(Line {
                paint: Paint::Data([255, 255, 255, 255]),
                dashed: true,
                ..Line::default()
            }),
            ..Path::default()
        };
        let board = Board::of(vec![line.into()], PLAIN);
        let (harness, canvas) = window_of(&board, SIZE);
        (board, harness, canvas)
    };
    let (_, mut short, _) = drawn(-10.0 * period, 700.0);
    let short = short.render();
    let lit = |picture: &[u8]| picture.chunks(4).filter(|pixel| pixel[0] > 200).count();
    let on = lit(&short);
    assert!((60..180).contains(&on), "dashes and gaps between, not {on}");

    let far = -1.0e6 * period;
    let (board, mut long, canvas) = drawn(far, far + 1.0e7);
    assert!(
        long.render() == short,
        "the dashes of the long line stand elsewhere"
    );

    let (width, height) = (f64::from(SIZE.0), f64::from(SIZE.1));
    let mut path = BezPath::new();
    path.move_to((far, 30.5));
    path.line_to((far + 1.0e7, 30.5));
    let sight = Rect::new(0.0, 0.0, width, height).inflate(width, height);
    let pieces = cut(&path, sight, width, period).expect("it is cut");
    let length: f64 = (pieces.iter())
        .flat_map(|(piece, _)| piece.segments())
        .map(|piece| piece.arclen(1e-3))
        .sum();
    assert!((width..7.0 * width).contains(&length), "{length}");

    // A whole number of dashes, so the picture is the same.
    let gone = -60.0 * period;
    assert!(gone.abs() >= 2.0 * width);
    board.change(&mut long, canvas, |canvas| canvas.layers[0].at[4] = gone);
    assert!(
        long.render() == short,
        "the line ended with the first canvas"
    );
}

/// a drag over a still layer. What only moves is never recorded again, and no image is handed over
/// twice; the third layer, whose content changes, shows that the counter counts.
#[test]
fn a_drag_records_what_changed() {
    let (mut bench, made) = program(&Shop::default());
    let window = bench.window;
    bench.run(OPEN, json!({ "on": true }));
    let (board, _) = of_place(&made, window, true);
    let layer = |id, things: Vec<Thing>| Layer {
        id,
        things: things.into(),
        ..Layer::default()
    };
    let text = move |at: [f64; 2]| {
        let text = form::Text {
            at: [10.0, 10.0],
            text: format!("{:.0} x {:.0}", at[0], at[1]),
            ..form::Text::default()
        };
        layer(3, vec![text.into()])
    };
    let outline = |nth: u32| {
        let [x, y] = [nth % 20, nth / 20].map(|at| 12.0 * f64::from(at));
        let to = |at: [f64; 2]| [x + at[0], y + at[1]];
        let path = Path {
            steps: Arc::new([
                Step::Move(to([2.0, 2.0])),
                Step::Line(to([10.0, 2.0])),
                Step::Curve(to([10.0, 8.0]), to([8.0, 10.0]), to([2.0, 10.0])),
                Step::Close,
            ]),
            line: Some(Line::default()),
            ..Path::default()
        };
        Thing::from(path)
    };
    let image = |of: [u8; 4], rect| Thing::from(Picture::new(pixels(8, |_, _| of), rect));
    let still = (0..400).map(outline);
    let still = still.chain([image([0, 90, 0, 255], [260.0, 10.0, 300.0, 50.0])]);
    let layers = vec![
        layer(1, still.collect()),
        layer(2, vec![image(RED, [20.0, 20.0, 60.0, 60.0])]),
        text([0.0; 2]),
    ];
    board.told().does = Box::new(move |canvas, act| {
        let Act::Step(press) = act else {
            return match act {
                Act::Woke => Answer::shown(),
                _ => Answer::passed(),
            };
        };
        let by = [press.at[0] - press.from[0], press.at[1] - press.from[1]];
        (canvas.layers[1].at[4], canvas.layers[1].at[5]) = (by[0], by[1]);
        canvas.layers[2] = text(by);
        Answer::shown()
    });
    board.call(|canvas| canvas.layers = layers);
    bench.settle();
    let canvas = |bench: &mut Bench| {
        let own = bench.panel_window(SHELF).expect("its window");
        own.picture("sheet").widget()
    };
    let id = canvas(&mut bench);
    let mut own = bench.panel_window(SHELF).expect("its window");
    let (harness, _) = own.parts();
    harness.redraw();
    let first = counted();
    assert!(first.images >= 2 && [1, 2, 3].iter().all(|id| first.recorded.contains_key(id)));
    harness.mouse_move(in_window(harness, id, [30.0, 30.0]));
    harness.mouse_button_press(Some(PointerButton::Primary));
    for step in 1..=20 {
        let at = 30.0 + 5.0 * f64::from(step);
        harness.mouse_move(in_window(harness, id, [at, at]));
        harness.redraw();
    }
    let expected = Counted {
        recorded: [(3, 20)].into(),
        images: 0,
    };
    assert_eq!(counted(), expected);
    let dragged = harness.render();
    harness.process_pointer_event(PointerEvent::Cancel(PRIMARY_MOUSE));
    for on in [false, true] {
        bench.run(OPEN, json!({ "on": on }));
    }
    let anew = canvas(&mut bench);
    assert_ne!(anew, id);
    let mut own = bench.panel_window(SHELF).expect("its window");
    assert!(
        own.parts().0.render() == dragged,
        "the drag left another picture than the state it came to"
    );
}




#[test]
fn a_canvas_in_a_drawer_keeps_its_part() {
    let (mut bench, made) = program(&Shop::default());
    let first = bench.window;
    let second = bench.new_window();
    let drawer = |bench: &mut Bench, open: bool| {
        let settings = json!({ "id": SHELF, "open": open });
        bench.run(WINDOW_DRAWER.as_str(), settings);
    };
    let sheet = |bench: &Bench| bench.picture(SHELF, "sheet").widget();
    drawer(&mut bench, true);
    let canvas = sheet(&bench);
    begin(&mut bench.harness, canvas);
    bench
        .harness
        .mouse_button_release(Some(PointerButton::Primary));
    bench.settle();
    let own = |bench: &Bench, window| bench.session().panel_window(window, SHELF);
    assert!(own(&bench, second) && !own(&bench, first));
    bench.run(OPEN, json!({ "on": false }));
    drawer(&mut bench, true);
    let (board, _) = of_place(&made, second, false);

    // The language changed, then the drawer closed, each in a drag.
    for go in [
        (|bench: &mut Bench, _: &dyn Fn(&mut Bench, bool)| {
            bench.run("app.language", json!({ "language": "ru" }));
        }) as fn(&mut Bench, &dyn Fn(&mut Bench, bool)),
        |bench, drawer| drawer(bench, false),
    ] {
        let canvas = sheet(&bench);
        board.order();
        begin(&mut bench.harness, canvas);
        bench.settle();
        assert_begun(&board);
        go(&mut bench, &drawer);
        assert_ended(&board);
        bench
            .harness
            .mouse_button_release(Some(PointerButton::Primary));
        bench.settle();
    }
    board.order();

    // Called with nobody there, then with the canvas there.
    board.call(|canvas| canvas.layers[0].at[4] = 50.0);
    bench.settle();
    assert_eq!(board.order(), [""; 0]);
    drawer(&mut bench, true);
    assert_eq!(came(&board), ["Woke", "Show"]);
    let canvas = sheet(&bench);
    assert_eq!(color_at(&mut bench.harness, canvas, [80.0, 40.0]), RED);
    board.call(|canvas| canvas.layers[0].at[4] = 100.0);
    bench.settle();
    assert_eq!(came(&board), ["Woke", "Show"]);
    assert_eq!(color_at(&mut bench.harness, canvas, [130.0, 40.0]), RED);
    assert_ne!(color_at(&mut bench.harness, canvas, [80.0, 40.0]), RED);
    assert_eq!(
        of_place(&made, second, false).1,
        1,
        "one part through it all"
    );
}




#[test]
fn a_canvas_in_an_own_window_comes_back_anew() {
    let shop = Shop::default();
    let (mut bench, made) = program(&shop);
    let window = bench.window;
    bench.run(OPEN, json!({ "on": true }));
    let drag = |bench: &mut Bench| {
        let mut own = bench.panel_window(SHELF).expect("its window");
        let canvas = own.picture("sheet").widget();
        begin(own.parts().0, canvas);
        bench.settle();
    };
    let let_go = |bench: &mut Bench| {
        let mut own = bench.panel_window(SHELF).expect("its window");
        let (harness, _) = own.parts();
        harness.mouse_button_release(Some(PointerButton::Primary));
        bench.settle();
    };
    let picture = |bench: &mut Bench| {
        let mut own = bench.panel_window(SHELF).expect("its window");
        own.parts().0.render()
    };
    let show = |bench: &mut Bench, on: bool| {
        shop.bare.store(!on, Ordering::SeqCst);
        bench.settle();
    };
    let (board, _) = of_place(&made, window, true);
    let rest = picture(&mut bench);

    {
        let mut own = bench.panel_window(SHELF).expect("its window");
        let canvas = own.picture("sheet").widget();
        let (harness, _) = own.parts();
        let at = in_window(harness, canvas, [150.0, 100.0]);
        harness.mouse_move(at);
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_button_release(Some(PointerButton::Primary));
        for (modifiers, ring) in [(Modifiers::CONTROL, false), (Modifiers::empty(), true)] {
            harness.process_text_event(TextEvent::Keyboard(KeyboardEvent {
                code: Code::Tab,
                key: Key::Named(NamedKey::Tab),
                modifiers,
                ..KeyboardEvent::default()
            }));
            assert_eq!(harness.focused_widget_id(), Some(canvas));
            assert_eq!(ringed(harness, canvas), ring, "{modifiers:?}");
        }
    }
    bench.settle();

    drag(&mut bench);
    assert!(picture(&mut bench) != rest, "the square was dragged");
    board.order();
    show(&mut bench, false);
    assert_ended(&board);
    let_go(&mut bench);
    show(&mut bench, true);
    assert_eq!(came(&board), ["Show"]);
    assert!(
        picture(&mut bench) == rest,
        "it came back as the drag had it"
    );

    show(&mut bench, false);
    board.call(|canvas| canvas.layers[0].at[4] = 50.0);
    bench.settle();
    assert_eq!(board.order(), [""; 0]);
    show(&mut bench, true);
    assert_eq!(came(&board), ["Woke", "Show"]);

    drag(&mut bench);
    board.order();
    let tab = bench.shell.session_mut().open_tab(bench.window);
    bench.shell.session_mut().turn(tab);
    bench.settle();
    assert_ended(&board);
    let_go(&mut bench);
    let (other, _) = of_place(&made, bench.window, true);
    assert_eq!(came(&other), ["Show"]);
    drag(&mut bench);
    assert_begun(&other);
    bench.run(OPEN, json!({ "on": false }));
    assert_eq!(other.order(), ["Cancel", "Focus", "Gone"]);
    assert_eq!(board.order(), ["Gone"], "nothing since the other tab came");
}

/// what the base paints by the names of the form: the ground of a row in each state, with the
/// focus and without, each role of a text, a thin line, a strong one and a dashed one.
#[test]
fn the_states_of_a_canvas() {
    let mut things: Vec<Thing> = Vec::new();
    let states = [
        (State::Rest, "Rest"),
        (State::Over, "Over"),
        (State::Pressed, "Pressed"),
        (State::Chosen, "Chosen"),
        (State::Off, "Off"),
    ];
    for (row, (state, name)) in states.into_iter().enumerate() {
        for (column, focus) in [false, true].into_iter().enumerate() {
            let [x, y] = [10.0 + 130.0 * column as f64, 10.0 + 32.0 * row as f64];
            let ground = form::Ground {
                rect: [x, y, x + 120.0, y + 24.0],
                state,
                focus,
                ..form::Ground::default()
            };
            things.push(ground.into());
            let text = form::Text {
                at: [x + 60.0, y + 12.0],
                from: form::Corner::Middle,
                text: name.to_string(),
                ..form::Text::default()
            };
            things.push(text.into());
        }
    }
    let roles = [
        (form::TextRole::Body, "Body"),
        (form::TextRole::Caption, "Caption"),
        (form::TextRole::Heading, "Heading"),
        (form::TextRole::Title, "Title"),
    ];
    for (row, (role, name)) in roles.into_iter().enumerate() {
        let text = form::Text {
            at: [280.0, 12.0 + 28.0 * row as f64],
            text: name.to_string(),
            role,
            ..form::Text::default()
        };
        things.push(text.into());
    }
    let lines = [
        (form::SizeName::Hair, false),
        (form::SizeName::Strong, false),
        (form::SizeName::Hair, true),
    ];
    for (row, (wide, dashed)) in lines.into_iter().enumerate() {
        let y = 130.5 + 14.0 * row as f64;
        let line = Path {
            steps: Arc::new([Step::Move([280.0, y]), Step::Line([360.0, y])]),
            line: Some(Line {
                wide,
                dashed,
                ..Line::default()
            }),
            ..Path::default()
        };
        things.push(line.into());
    }
    let (mut harness, _) = window_of(&Board::of(things, PLAIN), (380, 180));
    harness.check_render_snapshot(env!("CARGO_MANIFEST_DIR"), "canvas_states", false);
}
