//! The test bench of the window, by public items alone, as a
//! program's tests of its module use it.

use std::collections::BTreeSet;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ifpdf_view::testing::{Bench, Found};
use ifpdf_view::{App, Identity};
use ifpdf_view_commands::jobs::{Job, JobResult, Wake};
use ifpdf_view_commands::{
    AppWindow, Attendant, Attending, Button, Error, Extension, FilesOutside, GuestMaker,
    Invocation, JobId, JobOf, JobWhen, Key, Language, Mods, News, PictureAct, PictureDo, Registrar,
    Turn, WindowRequest,
};
use ifpdf_view_document::testing::{info_pdf, inks_pdf, pages_pdf};
use ifpdf_view_extension as wire;
use ifpdf_view_help::Added;
use serde_json::{Value, json};

const PANEL: &str = "works.board";

const ENGLISH: &str = "works-name = Boards
works-about = Cuts boards
panel-works-board = Board
works-first = First board
works-long = Length
works-mm = mm
works-cut = Cut
error-works-none = No board
";

const RUSSIAN: &str = "works-name = Доски
works-about = Режет доски
panel-works-board = Доска
works-first = Первая доска
works-long = Длина
works-mm = мм
works-cut = Отрезать
error-works-none = Нет доски
";

/// The files `works.load` was given, by name.
type Given = Arc<Mutex<Vec<String>>>;

/// The module's guest: a section with a row, a number field and, last, a button; a format whose
/// file goes to its command.
struct Boards {
    given: Given,
    long: f64,
}

fn run(id: &str, settings: Value) -> wire::Invocation {
    wire::Invocation {
        id: id.to_string(),
        settings,
    }
}

impl wire::Guest for Boards {
    fn declare(&self) -> wire::Declaration {
        let table = |language: &str, ftl: &str| wire::TextTable {
            language: language.to_string(),
            ftl: ftl.to_string(),
        };
        let command = |id: &str| wire::CommandDecl {
            id: id.to_string(),
            settings: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "board": { "type": "integer" },
                    "long": { "type": "number" },
                },
            }),
            output: json!({ "type": "object" }),
            ..Default::default()
        };
        wire::Declaration {
            about: wire::About {
                id: "works.boards".to_string(),
                version: "1.0".to_string(),
                author: "The Works".to_string(),
                name: "works-name".to_string(),
                about: "works-about".to_string(),
            },
            texts: vec![table("en", ENGLISH), table("ru", RUSSIAN)],
            commands: ["load", "pick", "size", "cut", "refuse"]
                .map(|name| command(&format!("works.{name}")))
                .into(),
            panels: vec![wire::PanelDecl {
                id: PANEL.to_string(),
                place: wire::PanelPlace::Side,
                contexts: Vec::new(),
                full_mode: false,
                title: "panel-works-board".to_string(),
                window: None,
            }],
            formats: vec![wire::FormatDecl {
                id: "works.plan".to_string(),
                name: "Plan".to_string(),
                extensions: vec!["plan".to_string()],
                starts: Vec::new(),
                gives: wire::Gives::Command {
                    id: "works.load".to_string(),
                    several: false,
                },
                turns: false,
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        use wire::{Content, Request, Response, Text};
        let text = |key: &str| Text::Key(key.to_string());
        match request {
            Request::Run {
                command, settings, ..
            } => {
                match command.as_str() {
                    "works.refuse" => return Err(wire::Failure::new("works.none")),
                    "works.size" => self.long = settings["long"].as_f64().expect("a number"),
                    "works.load" => {
                        let path = PathBuf::from(settings["path"].as_str().expect("a path"));
                        let name = path.file_name().expect("a name").to_string_lossy();
                        self.given.lock().unwrap().push(name.into_owned());
                    }
                    _ => {}
                }
                Ok(Response::Output(json!({})))
            }
            Request::Panel { .. } => Ok(Response::Content(Some(Content::List(vec![
                Content::Row {
                    items: vec![Content::Label(text("works-first"))],
                    selected: false,
                    dimmed: false,
                    tooltip: None,
                    run: Some(run("works.pick", json!({ "board": 1 }))),
                    context: None,
                    tree: None,
                    hover: None,
                },
                Content::Amount {
                    label: text("works-long"),
                    value: self.long,
                    decimals: 0,
                    unit: text("works-mm"),
                    tip: None,
                    run: run("works.size", json!({ "board": 1 })),
                    key: "long".to_string(),
                    enabled: true,
                    length: None,
                    range: None,
                    check: None,
                },
                Content::Button {
                    label: text("works-cut"),
                    run: run("works.cut", json!({ "board": 1 })),
                    enabled: true,
                    tip: None,
                },
            ])))),
            _ => Ok(Response::Done),
        }
    }
}

struct Module(Given);

impl Extension for Module {
    fn name(&self) -> &'static str {
        "works"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        let given = Arc::clone(&self.0);
        let make: GuestMaker = Arc::new(move || {
            Box::new(Boards {
                given: Arc::clone(&given),
                long: 40.0,
            })
        });
        r.guest_module(make)
    }
}

/// A folder of the test's, deleted at its end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("ifpdf-view-tests-bench-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).expect("a scratch folder");
        for name in ["a.pdf", "c.pdf"] {
            std::fs::write(folder.join(name), info_pdf()).expect("the PDF is written");
        }
        std::fs::write(folder.join("b.plan"), b"a plan").expect("the plan is written");
        Folder(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The program's window at scale 2, 640 wide and `high`, its side panel with the module's section
/// alone.
fn bench(given: &Given, high: u32) -> Bench {
    let app = App::new(Identity::new("works-view", "Works", "1.0"));
    let app = app.extension(Module(Arc::clone(given)));
    let mut bench = Bench::new(app.expect("the module registers"), (640, high), 2.0);
    alone(&mut bench, PANEL);
    bench
}

/// The side panel with the section of `panel` alone.
fn alone(bench: &mut Bench, panel: &str) {
    let window = bench.window();
    let sections = &bench
        .session()
        .arrangement(window)
        .expect("one")
        .layout
        .sections;
    let others: Vec<String> = (sections.iter().map(|section| section.id.clone()))
        .filter(|id| id != panel)
        .collect();
    for id in others {
        bench.run("window.section", json!({ "id": id, "open": false }));
    }
    bench.ran();
}

fn only(bench: &Bench, id: &str) -> Found {
    let found = bench.find(id, &json!({ "board": 1 }));
    assert_eq!(found.len(), 1, "{id}");
    found[0]
}

/// The panic's message.
fn refused(run: impl FnOnce()) -> String {
    let panic = catch_unwind(AssertUnwindSafe(run)).expect_err("a panic");
    *panic.downcast::<String>().expect("its message")
}


#[test]
fn a_module_in_the_window() {
    const PAGE: &[u8] = b"# Boards\n\nHow boards are cut.\n";
    let help = |by| Added {
        by,
        pages: &[("en/boards.md", PAGE), ("ru/boards.md", PAGE)],
        entries: &[],
        contents: &[(None, "boards\n")],
        diagrams: &[],
    };
    let app = App::new(Identity::new("works-view", "Works", "1.0"));
    let app = app.help(help("works.boards")).expect("the first is taken");
    let error = app.help(help("works.other")).err().expect("the same page");
    let told = ["name", "first", "second"].map(|arg| error.get(arg));
    assert_eq!(error.code, "point.taken");
    assert_eq!(
        told,
        ["boards", "works.boards", "works.other"].map(Some),
        "both are named"
    );

    let folder = Folder::new("acts");
    let [pdf, plan, second] = ["a.pdf", "b.plan", "d.plan"].map(|name| folder.0.join(name));
    std::fs::copy(&plan, &second).expect("the second plan is written");
    let given = Given::default();
    let mut bench = bench(&given, 400);
    let shown = |bench: &Bench| {
        let view = bench.session().view(bench.window()).expect("a view");
        view.document_name().map(str::to_string)
    };
    bench.drop_files(&[plan, second, pdf]);
    assert_eq!(shown(&bench).as_deref(), Some("a.pdf"));
    assert_eq!(*given.lock().unwrap(), ["b.plan"], "for the first alone");
    bench.open(&folder.0.join("c.pdf"));
    assert_eq!(shown(&bench).as_deref(), Some("c.pdf"));

    let [row, field, button] =
        ["pick", "size", "cut"].map(|it| only(&bench, &format!("works.{it}")));
    assert!(row != field && field != button);
    assert_eq!(bench.find("works.cut", &json!({ "board": 2 })), []);
    bench.ran();
    bench.click(button);
    let ran = bench.ran();
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0].id, "works.cut");
    assert_eq!(bench.ran(), []);
    bench.click(only(&bench, "works.pick"));
    assert_eq!(bench.ran()[0].id, "works.pick");

    bench.click(only(&bench, "works.size"));
    bench.type_text("75");
    bench.key(Key::Enter);
    let ran = bench.ran();
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0].id, "works.size");
    assert_eq!(ran[0].settings["board"], 1);
    assert_eq!(ran[0].settings["long"].as_f64(), Some(75.0));

    assert_eq!(bench.message(), None);
    bench.run("works.refuse", json!({}));
    assert_eq!(bench.message().map(|error| error.code), Some("works.none"));

    bench.run("view.zoom.set", json!({ "percent": 800 }));
    let place = |bench: &Bench| {
        let view = bench.session().view(bench.window()).expect("a view");
        view.origin()
    };
    let before = place(&bench);
    bench.wheel(bench.document(), [0.0, -40.0]);
    let after = place(&bench);
    assert_eq!(after[0], before[0]);
    assert!(
        after[1] < before[1],
        "the page goes up: {before:?}, {after:?}"
    );
}

/// A bench has the settings and the recent files of nobody, though its program's id be that of an
/// installed View: what one keeps, the next with that id does not find.
#[test]
fn a_bench_keeps_to_itself() {
    let folder = Folder::new("kept");
    let bench = || Bench::new(App::new(Identity::view()), (640, 400), 1.0);
    let mut first = bench();
    first.run("app.language", json!({ "language": "ru" }));
    first.open(&folder.0.join("a.pdf"));
    assert_eq!(first.session().language(), Language::RUSSIAN);
    assert_eq!(first.session().recent().files().len(), 1);
    let second = bench();
    assert_eq!(second.session().language(), Language::ENGLISH);
    assert!(second.session().recent().is_empty());
}


#[test]
fn pictures_in_the_callers_folder() {
    let given = Given::default();
    // Too low for the section: neither its last button nor its picture.
    let mut low = bench(&given, 200);
    let button = only(&low, "works.cut");
    let said = refused(|| low.click(button));
    assert!(said.contains("works.cut"), "{said}");
    let folder = Folder::new("pictures");
    let at = folder.0.to_str().expect("a Unicode path");
    let said = refused(|| low.compare_section(PANEL, at, "low"));
    assert!(said.contains("not wholly in sight"), "{said}");

    // Blessing writes what is missing and fails nothing: there is nothing to see then.
    if std::env::var_os("MASONRY_TEST_BLESS").is_some_and(|value| !value.is_empty()) {
        return;
    }
    let mut bench = bench(&given, 400);
    let file = |name: &str| Path::new(at).join("screenshots").join(name);
    let accept = |name: &str| {
        let new = file(&format!("{name}.new.png"));
        std::fs::rename(new, file(&format!("{name}.png"))).expect("the new picture");
    };
    refused(|| bench.compare(at, "window"));
    accept("window");
    bench.compare(at, "window");

    let mut section = |act: &mut dyn FnMut(&mut Bench)| {
        act(&mut bench);
        catch_unwind(AssertUnwindSafe(|| {
            bench.compare_section(PANEL, at, "section");
        }))
        .is_ok()
    };
    assert!(!section(&mut |_| {}), "none is stored");
    accept("section");
    assert!(section(&mut |_| {}), "the stored one");
    let long = |long: f64| {
        move |bench: &mut Bench| bench.run("works.size", json!({ "board": 1, "long": long }))
    };
    assert!(!section(&mut long(75.0)), "another number");
    assert!(section(&mut long(40.0)), "the number is back");
    assert!(!file("section.new.png").exists(), "nothing is left");
    let speak = |language: &'static str| {
        move |bench: &mut Bench| bench.run("app.language", json!({ "language": language }))
    };
    assert!(!section(&mut speak("ru")), "another language");
    assert!(section(&mut speak("en")), "the language is back");
}

const SHEET: &str = "sketch.sheet";
const CANVAS: &str = "canvas";
const OTHER: &str = "other";

/// What a test and the module with the pictures share.
#[derive(Default)]
struct Sketch {
    image: Option<Arc<wire::Image>>,
    /// Each step of a drag brings another image.
    lively: bool,
    /// Its own window asked for by `sketch.window`, or closed.
    asked: Option<bool>,
    /// Each act: its picture, whether in the own window, and what was done.
    acts: Vec<(String, bool, PictureDo)>,
    /// The image of each act but a size, beside them.
    seen: Vec<Option<Arc<wire::Image>>>,
    /// What it was told.
    news: Vec<News>,
    /// The parts the own window has, and its status line.
    parts: Vec<&'static str>,
    status: String,
    /// The own window's picture is another one; the next step of a drag brings it.
    other: bool,
    swaps: bool,
    /// The sheet is a drawer, not a section of the side panel; set before the window is made.
    drawer: bool,
    /// The board the column's rows have chosen, and what each board is long.
    chosen: usize,
    long: [String; 2],
}

type Shared = Arc<Mutex<Sketch>>;

/// An image of one pixel, unlike every other: two are equal when they are one.
fn dot() -> Option<Arc<wire::Image>> {
    wire::Image::new(1, 1, Arc::new([0x40, 0x80, 0xc0, 0xff]))
}

/// The module's guest: a picture over a number field in its section, and a window of its own with
/// a button across the top, the picture, and in the column a field and, where asked, a second picture.
struct Sheet(Shared);

impl wire::Guest for Sheet {
    fn declare(&self) -> wire::Declaration {
        let command = |id: &str| wire::CommandDecl {
            id: id.to_string(),
            settings: json!({
                "type": "object",
                "properties": {
                    "board": { "type": "integer" },
                    "long": {},
                    "on": { "type": "boolean" },
                },
            }),
            output: json!({ "type": "object" }),
            ..Default::default()
        };
        wire::Declaration {
            about: wire::About {
                id: "sketch".to_string(),
                version: "1.0".to_string(),
                name: "sketch-name".to_string(),
                about: "sketch-name".to_string(),
                ..Default::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "sketch-name = Sketches\npanel-sketch-sheet = Sheet\n\
                      command-sketch-window = Sheet in Its Own Window\n"
                    .to_string(),
            }],
            commands: ["draw", "size", "window", "choose", "cut"]
                .map(|name| command(&format!("sketch.{name}")))
                .into(),
            panels: vec![wire::PanelDecl {
                id: SHEET.to_string(),
                place: match self.0.lock().unwrap().drawer {
                    true => wire::PanelPlace::Drawer(wire::Icon("M4 4H20V20H4Z".to_string())),
                    false => wire::PanelPlace::Side,
                },
                contexts: Vec::new(),
                full_mode: false,
                title: "panel-sketch-sheet".to_string(),
                window: Some(wire::OwnWindow {
                    command: "sketch.window".to_string(),
                }),
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        use wire::{Content, Request, Response, Text};
        let text = |plain: &str| Text::Plain(plain.to_string());
        let mut sketch = self.0.lock().unwrap();
        let picture = |id: &str, image: &Option<Arc<wire::Image>>| Content::Picture {
            id: id.to_string(),
            image: image.clone(),
            ratio: 0.5,
            name: text(id),
        };
        let size = || run("sketch.size", json!({ "board": 1 }));
        match request {
            Request::Run {
                command, settings, ..
            } => {
                match command.as_str() {
                    "sketch.draw" => sketch.image = dot(),
                    "sketch.window" => sketch.asked = settings["on"].as_bool(),
                    "sketch.choose" => {
                        let board = settings["board"].as_u64().expect("a board");
                        sketch.chosen = board as usize - 1;
                    }
                    "sketch.cut" => {
                        let long = settings["long"].as_str().expect("a length");
                        let chosen = sketch.chosen;
                        sketch.long[chosen] = long.to_string();
                    }
                    _ => {}
                }
                Ok(Response::Output(json!({})))
            }
            Request::Panel { .. } => Ok(Response::Content(Some(Content::List(vec![
                picture(CANVAS, &sketch.image),
                Content::Amount {
                    label: text("Length"),
                    value: 40.0,
                    decimals: 0,
                    unit: text("mm"),
                    tip: None,
                    run: size(),
                    key: "long".to_string(),
                    enabled: true,
                    length: None,
                    range: None,
                    check: None,
                },
            ])))),
            Request::Window { .. } => {
                let has = |part: &str| sketch.parts.contains(&part);
                let above = Content::Button {
                    label: text("Draw"),
                    run: run("sketch.draw", json!({ "board": 1 })),
                    enabled: true,
                    tip: None,
                };
                let mut beside = vec![Content::Count {
                    label: text("Boards"),
                    value: "40".to_string(),
                    unit: text("pcs"),
                    run: size(),
                    key: "long".to_string(),
                }];
                beside.extend(has("second").then(|| picture("second", &None)));
                if has("boards") {
                    beside.push(Content::Count {
                        label: text("Length"),
                        value: sketch.long[sketch.chosen].clone(),
                        unit: text("mm"),
                        run: run("sketch.cut", json!({})),
                        key: "long".to_string(),
                    });
                    beside.extend((1..).zip(&sketch.long).map(|(board, long)| Content::Row {
                        items: vec![Content::Label(text(&format!("Board {board}, {long} mm")))],
                        selected: board == sketch.chosen + 1,
                        dimmed: false,
                        tooltip: None,
                        run: Some(run("sketch.choose", json!({ "board": board }))),
                        context: None,
                        tree: None,
                        hover: None,
                    }));
                }
                let first = if sketch.other { OTHER } else { CANVAS };
                Ok(Response::Window(Box::new(wire::WindowContent {
                    title: text("Sheet"),
                    picture: has("picture").then(|| picture(first, &sketch.image)),
                    above: has("above").then_some(above),
                    beside: has("beside").then_some(Content::List(beside)),
                    status: has("status").then(|| text(&sketch.status)),
                })))
            }
            _ => Ok(Response::Done),
        }
    }
}

/// The module's attendant: it notes the acts and asks for the window.
struct Hand(Shared);

impl Attendant for Hand {
    fn news(&mut self, _: &mut Attending<'_>, news: News) {
        self.0.lock().unwrap().news.push(news);
    }

    fn picture(&mut self, _: &mut Attending<'_>, act: PictureAct<'_>) -> Option<Invocation> {
        assert_eq!(act.panel, SHEET);
        let mut sketch = self.0.lock().unwrap();
        let picture = act.picture.to_string();
        sketch.acts.push((picture, act.own_window, act.act));
        if !matches!(act.act, PictureDo::Size { .. }) {
            sketch.seen.push(act.image.cloned());
        }
        if sketch.lively && matches!(act.act, PictureDo::Drag { .. }) {
            sketch.image = dot();
        }
        if sketch.swaps && matches!(act.act, PictureDo::Drag { .. }) {
            sketch.other = true;
        }
        None
    }

    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        let asked = self.0.lock().unwrap().asked.take();
        if let (Some(on), Some(window)) = (asked, cx.session().windows().first().copied()) {
            let panel = SHEET;
            cx.request(WindowRequest::PanelWindow { window, panel, on });
        }
        Turn::default()
    }
}

struct Sketches(Shared);

impl Extension for Sketches {
    fn name(&self) -> &'static str {
        "sketches"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        let (guest, own) = (Arc::clone(&self.0), Arc::clone(&self.0));
        r.guest_module_with(
            Arc::new(move || Box::new(Sheet(Arc::clone(&guest)))),
            Box::new(move |r| r.attendant(Box::new(Hand(own)))),
        )
    }
}

/// The program's window with the sheet alone in its side panel, on a display of `scale`.
fn sketches(shared: &Shared, scale: f64) -> Bench {
    {
        let mut sketch = shared.lock().unwrap();
        sketch.image = dot();
        sketch.parts = vec!["picture", "above", "beside", "status"];
        sketch.status = "Dry".to_string();
    }
    let app = App::new(Identity::new("works-view", "Works", "1.0"));
    let app = app.extension(Sketches(Arc::clone(shared)));
    let mut bench = Bench::new(app.expect("the module registers"), (800, 500), scale);
    alone(&mut bench, SHEET);
    bench
}

/// The acts since the last question on the pictures `of` the section or the own window: each
/// picture's name and what was done.
fn done(shared: &Shared, of: bool) -> Vec<(String, PictureDo)> {
    let acts = std::mem::take(&mut shared.lock().unwrap().acts);
    let here = acts.into_iter().filter(|(_, own, _)| *own == of);
    here.map(|(picture, _, act)| (picture, act)).collect()
}

/// The images of the acts since the last question, but of the sizes.
fn seen(shared: &Shared) -> Vec<Option<Arc<wire::Image>>> {
    std::mem::take(&mut shared.lock().unwrap().seen)
}

/// The one size among `acts` of `picture`, display pixels, with the display's scale.
fn sized(acts: &[(String, PictureDo)], picture: &str) -> ([f64; 2], f64) {
    let sizes: Vec<_> = (acts.iter())
        .filter_map(|(of, act)| match act {
            PictureDo::Size { size, scale, .. } if of == picture => Some((*size, *scale)),
            _ => None,
        })
        .collect();
    let [(size, scale)] = sizes[..] else {
        panic!("one size of `{picture}`: {acts:?}");
    };
    (size.map(f64::from), scale)
}

/// the acts on a module's picture in its section, on a display of scale 2, where
/// logical and display pixels part.
#[test]
fn a_picture_in_the_window() {
    let shared = Shared::default();
    let mut bench = sketches(&shared, 2.0);
    for open in [false, true] {
        done(&shared, false);
        bench.run("window.section", json!({ "id": SHEET, "open": open }));
    }
    let ([wide, high], scale) = sized(&done(&shared, false), CANVAS);
    assert_eq!((high, scale), ((wide * 0.5).round(), 2.0), "of {wide}");
    let acts = || -> Vec<PictureDo> {
        let acts = done(&shared, false).into_iter();
        acts.inspect(|(picture, _)| assert_eq!(picture, CANVAS))
            .map(|(_, act)| act)
            .collect()
    };

    let share = [0.25, 0.5];
    let picture = bench.picture(SHEET, CANVAS).at(share);
    let at = [wide * share[0], high * share[1]];
    let click = |at, button, shift| PictureDo::Click { at, button, shift };
    bench.click(picture);
    bench.click_by(picture, Button::Middle, Mods::NONE);
    bench.click_by(picture, Button::Primary, Mods::SHIFT);
    let clicks = [
        click(at, Button::Primary, false),
        click(at, Button::Middle, false),
        click(at, Button::Primary, true),
    ];
    assert_eq!(acts(), clicks);
    bench.double_click(picture);
    let double = PictureDo::Double { at };
    assert_eq!(acts(), [click(at, Button::Primary, false), double]);
    for by in [40.0, -8.0] {
        bench.wheel(picture, [0.0, by]);
        assert_eq!(acts(), [PictureDo::Wheel { by, at: share }]);
    }
    bench.pinch(picture, 0.125);
    let by = 0.125;
    assert_eq!(acts(), [PictureDo::Pinch { by, at: share }]);

    // A press let go 3 logical pixels off is a click, there; 4 off, a drag from the place pressed.
    let drag = |step, from, button, shift| PictureDo::Drag {
        step,
        from,
        button,
        shift,
    };
    bench.drag_by(picture, &[[3.0, 0.0]], Button::Primary, Mods::NONE);
    let there = [at[0] + 3.0 * scale, at[1]];
    assert_eq!(acts(), [click(there, Button::Primary, false)]);
    bench.drag_by(picture, &[[0.0, 4.0]], Button::Primary, Mods::NONE);
    let one = drag([0.0, 4.0], Some(at), Button::Primary, false);
    assert_eq!(acts(), [one]);

    // Another image at each step: the later steps still come, the first alone with the place
    // pressed, and each image goes to the card once.
    let steps = [[4.0, 0.0], [2.0, 1.0], [-3.0, 5.0]];
    shared.lock().unwrap().lively = true;
    let images = bench.images(picture);
    let pressed = shared.lock().unwrap().image.clone();
    assert!(pressed.is_some());
    seen(&shared);
    bench.drag_by(picture, &steps, Button::Middle, Mods::SHIFT);
    let from = [Some(at), None, None];
    let drags = [0, 1, 2].map(|n| drag(steps[n], from[n], Button::Middle, true));
    assert_eq!(acts(), drags);
    assert_eq!(seen(&shared), steps.map(|_| pressed.clone()));
    assert_eq!(bench.images(picture), images + steps.len());
    // The next press, begun elsewhere, has its own place.
    shared.lock().unwrap().lively = false;
    let share = [0.75, 0.25];
    let elsewhere = bench.picture(SHEET, CANVAS).at(share);
    bench.drag_by(elsewhere, &[[-5.0, 0.0]], Button::Primary, Mods::NONE);
    let from = Some([wide * share[0], high * share[1]]);
    let next = drag([-5.0, 0.0], from, Button::Primary, false);
    assert_eq!(acts(), [next]);
    bench.settle();
    bench.run("sketch.size", json!({ "board": 1 }));
    assert_eq!(bench.images(picture), images + steps.len(), "the same one");

    // With no press, which would end the edit: a number half typed outlives another image.
    bench.click(only(&bench, "sketch.size"));
    bench.type_text("7");
    bench.run("sketch.draw", json!({}));
    assert_eq!(bench.images(picture), images + steps.len() + 1);
    bench.ran();
    bench.type_text("5");
    bench.key(Key::Enter);
    let ran = bench.ran();
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0].settings["long"].as_f64(), Some(75.0));

    // The size once more at a wider panel, not at anything before.
    assert_eq!(acts(), []);
    let wider = json!({ "place": "side", "width": wide / scale + 80.0 });
    bench.run("window.width", wider);
    let ([now, high], _) = sized(&done(&shared, false), CANVAS);
    assert!(now > wide, "{now} of {wide}");
    assert_eq!(high, (now * 0.5).round());

    // An image of other sides than the place's fills it: its corners stand in the place's.
    let corners = [[201, 3, 77], [5, 190, 60], [9, 40, 210], [230, 180, 7]];
    let pixels: Vec<u8> = (corners.iter())
        .flat_map(|[r, g, b]| [*r, *g, *b, 0xff])
        .collect();
    shared.lock().unwrap().image = wire::Image::new(2, 2, Arc::new(pixels));
    bench.settle();
    let folder = Folder::new("stretched");
    let at = folder.0.to_str().expect("a Unicode path");
    // Blessing would write another file; there is nothing to see then.
    if std::env::var_os("MASONRY_TEST_BLESS").is_some_and(|value| !value.is_empty()) {
        return;
    }
    refused(|| bench.compare_section(SHEET, at, "stretched"));
    let picture = folder.0.join("screenshots/stretched.new.png");
    let (across, pixels) = pixels_of(&picture);
    let place = |color: [u8; 3], last: bool| {
        let mut places = (0..pixels.len()).filter(|at| pixels[*at] == color);
        let place = if last {
            places.next_back()
        } else {
            places.next()
        };
        let place = place.unwrap_or_else(|| panic!("no pixel of {color:?}"));
        [place % across, place / across]
    };
    let (first, last) = (place(corners[0], false), place(corners[3], true));
    let sides = [last[0] - first[0] + 1, last[1] - first[1] + 1];
    assert_eq!(sides.map(|side| side as f64), [now, high]);
}

/// another picture comes while a button is held: the click has the image that was
/// shown as the button went down, none where none was, and a wheel after it the one shown then.
#[test]
fn a_click_has_the_image_of_its_press() {
    let shared = Shared::default();
    let mut bench = sketches(&shared, 1.0);
    let picture = bench.picture(SHEET, CANVAS);
    for shown in [dot(), None] {
        shared.lock().unwrap().image.clone_from(&shown);
        bench.settle();
        done(&shared, false);
        seen(&shared);
        bench.hold(picture, Button::Primary, Mods::NONE);
        bench.run("sketch.draw", json!({}));
        let next = shared.lock().unwrap().image.clone();
        assert!(next.is_some() && next != shown);
        bench.let_go(picture, Button::Primary, Mods::NONE);
        bench.wheel(picture, [0.0, 8.0]);
        let acts = done(&shared, false);
        assert!(
            matches!(
                acts[..],
                [(_, PictureDo::Click { .. }), (_, PictureDo::Wheel { .. })]
            ),
            "{acts:?}"
        );
        assert_eq!(seen(&shared), [shown, next]);
    }
}

/// The pixels of an RGB file, and how many stand in a row.
fn pixels_of(file: &Path) -> (usize, Vec<[u8; 3]>) {
    let bytes = std::fs::read(file).expect("the picture");
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut data = vec![0; reader.output_buffer_size().expect("its size")];
    let info = reader.next_frame(&mut data).expect("its pixels");
    assert_eq!(info.color_type, png::ColorType::Rgb);
    (info.width as usize, data.as_chunks::<3>().0.to_vec())
}

/// a panel's own window, each of its parts there and left out.
#[test]
fn a_panels_own_window() {
    let shared = Shared::default();
    let mut bench = sketches(&shared, 1.0);
    assert!(bench.panel_window(SHEET).is_none());
    let open = |bench: &mut Bench| {
        let button = bench.find("sketch.window", &json!({ "on": true }));
        assert_eq!(button.len(), 1, "the section's button");
        done(&shared, true);
        bench.click(button[0]);
        assert!(bench.session().panel_window(bench.window(), SHEET));
        done(&shared, true)
    };
    let ([wide, high], _) = sized(&open(&mut bench), CANVAS);

    // What is half typed in the column outlives another image and another status line.
    let mut own = bench.panel_window(SHEET).expect("it is open");
    let field = own.find("sketch.size", &json!({ "board": 1 }));
    assert_eq!(field.len(), 1);
    own.click(field[0]);
    own.type_text("7");
    shared.lock().unwrap().status = "Wet".to_string();
    bench.run("sketch.draw", json!({}));
    bench.ran();
    let mut own = bench.panel_window(SHEET).expect("it is open");
    own.type_text("5");
    own.key(Key::Enter);
    let ran = bench.ran();
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0].id, "sketch.size");
    assert_eq!(ran[0].settings, json!({ "board": 1, "long": "75" }));

    // Its picture, in the caller's folder. Blessing would write it at once.
    let folder = Folder::new("own");
    let at = folder.0.to_str().expect("a Unicode path");
    if std::env::var_os("MASONRY_TEST_BLESS").is_none_or(|value| value.is_empty()) {
        let mut own = bench.panel_window(SHEET).expect("it is open");
        refused(|| own.compare(at, "own"));
        let file = |name: &str| folder.0.join("screenshots").join(name);
        std::fs::rename(file("own.new.png"), file("own.png")).expect("the new picture");
        own.compare(at, "own");
    }

    let with = |bench: &mut Bench, parts: &[&'static str]| {
        done(&shared, true);
        shared.lock().unwrap().parts = parts.to_vec();
        bench.settle();
        done(&shared, true)
    };
    // The acts of both its pictures say they are of the window.
    let every = ["picture", "above", "beside", "status", "second"];
    let ([column, _], _) = sized(&with(&mut bench, &every), "second");
    let first = shared.lock().unwrap().image.clone();
    assert!(first.is_some());
    seen(&shared);
    let mut own = bench.panel_window(SHEET).expect("it is open");
    own.click(own.picture(CANVAS));
    own.click(own.picture("second"));
    let clicked: Vec<_> = (done(&shared, true).into_iter())
        .map(|(picture, act)| (picture, matches!(act, PictureDo::Click { .. })))
        .collect();
    assert_eq!(clicked, [CANVAS, "second"].map(|id| (id.to_string(), true)));
    // Each with the image it shows: the second has none.
    assert_eq!(seen(&shared), [first, None]);

    // A part left out leaves its place to the others.
    let ([whole, still], _) = sized(&with(&mut bench, &["picture", "above", "status"]), CANVAS);
    assert!(whole > wide, "{whole} of {wide}");
    assert_eq!(still, high);
    let (all, _) = sized(&with(&mut bench, &["picture"]), CANVAS);
    // the window's first size.
    assert_eq!(all, [1000.0, 700.0]);
    assert_eq!(whole, all[0]);
    let ([alone, _], _) = sized(&with(&mut bench, &["beside", "second"]), "second");
    assert_eq!(alone - column, wide, "the column has the picture's width");
    with(&mut bench, &every);

    // Closed by the person, the panel shows in its place; opened again, the window is made anew.
    bench.panel_window(SHEET).expect("it is open").close();
    assert!(bench.panel_window(SHEET).is_none());
    assert!(!bench.session().panel_window(bench.window(), SHEET));
    let size = bench.session().picture_size(bench.window(), SHEET, CANVAS);
    assert!(size.is_some_and(|size| !size.own_window), "the section's");
    assert_eq!(sized(&open(&mut bench), CANVAS).0, [wide, high]);
}

/// the own window has one place for its picture. One the panel gives only once the window
/// is open is told its size, and so is another one there, of the same place; the press in the one
/// before is over with it.
#[test]
fn another_picture_in_a_panels_own_window() {
    let shared = Shared::default();
    let mut bench = sketches(&shared, 1.0);
    shared.lock().unwrap().parts = vec!["above", "beside", "status"];
    bench.run("sketch.window", json!({ "on": true }));
    assert!(bench.session().panel_window(bench.window(), SHEET));
    assert_eq!(done(&shared, true), []);
    let place = |bench: &Bench, picture: &str| {
        let size = bench.session().picture_size(bench.window(), SHEET, picture);
        size.map(|size| (size.own_window, size.size.map(f64::from)))
    };
    shared.lock().unwrap().parts.push("picture");
    bench.settle();
    let (size, _) = sized(&done(&shared, true), CANVAS);
    assert_eq!(place(&bench, CANVAS), Some((true, size)));

    shared.lock().unwrap().swaps = true;
    let mut own = bench.panel_window(SHEET).expect("it is open");
    let picture = own.picture(CANVAS);
    own.drag_by(picture, &[[4.0, 0.0]; 3], Button::Primary, Mods::NONE);
    let acts = done(&shared, true);
    let drags = (acts.iter()).filter(|(_, act)| matches!(act, PictureDo::Drag { .. }));
    let drags: Vec<_> = drags.map(|(picture, _)| picture.as_str()).collect();
    assert_eq!(drags, [CANVAS]);
    assert_eq!(sized(&acts, OTHER).0, size);
    assert_eq!(place(&bench, OTHER), Some((true, size)));

    // Gone for a while, then the first one again.
    shared.lock().unwrap().parts.pop();
    bench.settle();
    shared.lock().unwrap().other = false;
    shared.lock().unwrap().parts.push("picture");
    bench.settle();
    assert_eq!(sized(&done(&shared, true), CANVAS).0, size);
}

/// The size the session has of the sheet's picture in the tab shown, and whether it is the own
/// window's.
fn told_size(bench: &Bench) -> Option<(bool, [f64; 2])> {
    let size = bench.session().picture_size(bench.window(), SHEET, CANVAS);
    size.map(|size| (size.own_window, size.size.map(f64::from)))
}

/// The pictures that told a size since the last question, each with whether in the own window: the
/// section's and the own window's alike.
fn told(shared: &Shared) -> Vec<(String, bool)> {
    let acts = std::mem::take(&mut shared.lock().unwrap().acts);
    let sizes = acts.into_iter();
    let sizes = sizes.filter(|(_, _, act)| matches!(act, PictureDo::Size { .. }));
    sizes.map(|(picture, own, _)| (picture, own)).collect()
}

/// A folder with two files that can be linked, each to be opened as a tab.
fn two_files(name: &str) -> (Folder, [PathBuf; 2]) {
    let folder = Folder::new(name);
    let files = ["a.pdf", "b.pdf"].map(|file| folder.0.join(file));
    for file in &files {
        std::fs::write(file, inks_pdf()).expect("the PDF is written");
    }
    (folder, files)
}

/// the pictures of a panel's own window, the column's too, are told their sizes after a
/// turn to another tab that lacks them or has older ones: a new tab, one left before the window was
/// made larger, by X; a turn that changes no size tells none; the own window closed, each tab has
/// the section's size again.
#[test]
fn a_turn_tells_the_picture_of_an_own_window_its_size() {
    let (_folder, [a, b]) = two_files("turn-own");
    let shared = Shared::default();
    let mut bench = sketches(&shared, 1.0);
    shared.lock().unwrap().parts = vec!["picture", "beside", "second"];
    bench.open(&a);
    let one = bench.window();
    done(&shared, false);
    let (_, section) = told_size(&bench).expect("the section's");
    bench.run("sketch.window", json!({ "on": true }));
    let acts = done(&shared, true);
    let (own, column) = (sized(&acts, CANVAS).0, sized(&acts, "second").0);
    let second = |bench: &Bench| {
        let size = (bench.session()).picture_size(bench.window(), SHEET, "second");
        size.map(|size| (size.own_window, size.size.map(f64::from)))
    };

    // A new file, opened as a tab.
    bench.open_tab(&b);
    let two = bench.window();
    assert_ne!(two, one);
    let acts = done(&shared, true);
    assert_eq!(sized(&acts, CANVAS).0, own);
    assert_eq!(sized(&acts, "second").0, column);
    assert_eq!(told_size(&bench), Some((true, own)));
    assert_eq!(second(&bench), Some((true, column)));

    // Back and forth, both tabs have the sizes of the places.
    for tab in [one, two] {
        bench.run("window.tab.previous", json!({}));
        assert_eq!(bench.window(), tab);
        assert_eq!(told(&shared), []);
    }

    // The window made larger meanwhile, here by its column taken away.
    shared.lock().unwrap().parts = vec!["picture"];
    bench.settle();
    let (larger, _) = sized(&done(&shared, true), CANVAS);
    assert!(larger[0] > own[0], "{larger:?} of {own:?}");
    bench.run("window.tab.previous", json!({}));
    assert_eq!(bench.window(), one);
    assert_eq!(sized(&done(&shared, true), CANVAS).0, larger);
    assert_eq!(told_size(&bench), Some((true, larger)));

    // X, which takes two linked files: the other has the older size until it is turned to.
    bench.run("view.link", json!({ "window": two.0 }));
    done(&shared, true);
    bench.run("window.tab.swap", json!({}));
    assert_eq!(bench.window(), two);
    assert_eq!(told(&shared), []);
    bench.run("window.tab.swap", json!({}));
    assert_eq!(told(&shared), []);

    bench.panel_window(SHEET).expect("it is open").close();
    for tab in [one, two] {
        assert_eq!(bench.window(), tab);
        assert_eq!(told_size(&bench), Some((false, section)));
        bench.run("window.tab.next", json!({}));
    }
}

/// the picture of a drawer is told its size after a turn to another tab, once.
#[test]
fn a_turn_tells_the_picture_of_a_drawer_its_size() {
    let (_folder, [a, b]) = two_files("turn-drawer");
    let shared = Shared::default();
    shared.lock().unwrap().drawer = true;
    let mut bench = sketches(&shared, 1.0);
    bench.run("window.drawer", json!({ "id": SHEET, "open": true }));
    bench.open(&a);
    let one = bench.window();
    done(&shared, false);
    let (_, narrow) = told_size(&bench).expect("the drawer's");

    bench.open_tab(&b);
    assert_ne!(bench.window(), one);
    assert_eq!(sized(&done(&shared, false), CANVAS).0, narrow);
    assert_eq!(told_size(&bench), Some((false, narrow)));

    let wider = json!({ "place": "drawer", "width": narrow[0] + 100.0 });
    bench.run("window.width", wider);
    let (wide, _) = sized(&done(&shared, false), CANVAS);
    assert!(wide[0] > narrow[0], "{wide:?} of {narrow:?}");
    let two = bench.window();
    bench.run("window.tab.previous", json!({}));
    assert_eq!(bench.window(), one);
    assert_eq!(sized(&done(&shared, false), CANVAS).0, wide);
    assert_eq!(told_size(&bench), Some((false, wide)));
    bench.run("window.tab.previous", json!({}));
    assert_eq!(bench.window(), two);
    assert_eq!(told(&shared), []);
}

/// two document windows. One file open in both is two documents, each with a zoom and
/// an ink's color of its own; the module's attendant is told of both and of the front that changes.
/// The window behind goes on: a panel's own window opened there is told its picture's place at once,
/// and is there when the calls come back.
#[test]
fn two_windows() {
    let folder = Folder::new("two");
    let file = folder.0.join("inks.pdf");
    std::fs::write(&file, inks_pdf()).expect("the PDF is written");
    let shared = Shared::default();
    let mut bench = sketches(&shared, 1.0);
    let told = || std::mem::take(&mut shared.lock().unwrap().news);
    let opened = |news: &[News]| {
        let documents = news.iter().filter_map(|news| match news {
            News::Opened {
                window, document, ..
            } => Some((*window, *document)),
            _ => None,
        });
        documents.collect::<Vec<_>>()
    };
    let state = |bench: &Bench, window| {
        let view = bench.session().view(window).expect("a view");
        (view.percent(), view.shown_inks())
    };

    let first = bench.window();
    bench.open(&file);
    let one = opened(&told());
    let second = bench.new_window();
    assert_eq!(bench.window(), second);
    assert!(told().contains(&News::Focused { window: second }));
    bench.open(&file);
    let two = opened(&told());
    let ([(in_first, one)], [(in_second, two)]) = (&one[..], &two[..]) else {
        panic!("one document each: {one:?}, {two:?}");
    };
    assert_eq!([*in_first, *in_second], [first, second]);
    assert_ne!(one, two);

    let before = state(&bench, first);
    bench.run("view.zoom.set", json!({ "percent": 300 }));
    let color = json!({ "ink": "PANTONE 485 C", "r": 0, "g": 200, "b": 0 });
    bench.run("ink.color.rgb", color);
    assert_eq!(bench.message(), None);
    assert_eq!(state(&bench, first), before);
    let here = state(&bench, second);
    assert_eq!(here.0, 300.0);
    assert_ne!(here.1, before.1);

    // The module opens its panel's window in the first document window, which is behind.
    done(&shared, true);
    bench.run("sketch.window", json!({ "on": true }));
    assert!(bench.panel_window(SHEET).is_none(), "the second has none");
    sized(&done(&shared, true), CANVAS);
    told();
    bench.go_to(first);
    assert_eq!(told(), [News::Focused { window: first }]);
    assert_eq!(bench.window(), first);
    assert!(bench.panel_window(SHEET).is_some());
    bench.run("view.zoom.set", json!({ "percent": 50 }));
    assert_eq!(state(&bench, first).0, 50.0);
    assert_eq!(state(&bench, second), here);
}

const TAB: &str = "stock.tab";
const STOCK: &str = "stock.panel";

/// The steps of the stepped size: by Up, and by Up with Shift.
const STEP: [f64; 2] = [2.0, 15.0];

/// What a test and the module with the lists share.
#[derive(Default)]
struct Stock {
    grade: usize,
    table: usize,
    loaded: Option<String>,
    /// Asked for by a command, and done by the attendant's next turn.
    asks: bool,
    window: Option<bool>,
    /// The news of its tab.
    tab: Vec<bool>,
    /// Its panel and its panel's window hold [`lit`]'s row alone.
    lit: bool,
    /// Its panel, the panel's window and its tab each hold a field of this size, stepped by [`STEP`],
    /// the first two nothing else.
    stepped: Option<f64>,
    /// The range of the field, then one of degrees.
    range: Option<[f64; 2]>,
}

type Stocked = Arc<Mutex<Stock>>;

/// The module's guest: a tool with a table of widths, a panel with a choice and a window of its own,
/// and a tab of the settings window.
struct Rolls(Stocked);

fn plain(text: &str) -> wire::Text {
    wire::Text::Plain(text.to_string())
}

/// The field of the width: a list of `count` widths, or over a line of two places the width 5000 and
/// under it as many widths of the chosen place.
fn width(count: usize, table: Option<usize>) -> wire::Content {
    let rows = |from: usize, rows: usize| -> Vec<wire::EntryRow> {
        let row = |width: usize| wire::EntryRow {
            label: plain(&format!("{width} mm")),
            note: None,
            chosen: false,
            run: run("stock.width", json!({ "width": width })),
        };
        (from..from + rows).map(row).collect()
    };
    let place = |at: usize| wire::EntryTab {
        label: plain(["Narrow", "Wide"][at]),
        run: run("stock.table", json!({ "table": at })),
        rows: rows(1000 * at, count),
    };
    wire::Content::Entry {
        label: plain("Width"),
        list: plain("Widths"),
        value: plain("10"),
        takes: wire::Takes::Words,
        rows: vec![match table {
            Some(_) => rows(5000, 1),
            None => rows(0, count),
        }],
        tabs: table.map(|chosen| wire::EntryTabs {
            tabs: vec![place(0), place(1)],
            chosen,
        }),
        run: run("stock.typed", json!({})),
        key: "width".to_string(),
        wide: false,
        entered: None,
        focus: false,
    }
}

/// A row that runs one command under the pointer, another off it and a third by a right click;
/// none by a click.
fn lit() -> wire::Content {
    wire::Content::Row {
        items: vec![wire::Content::Label(plain("Core"))],
        selected: false,
        dimmed: false,
        tooltip: None,
        run: None,
        context: Some(run("stock.table", json!({ "table": 1 }))),
        tree: None,
        hover: Some(wire::Hover {
            enter: run("stock.light", json!({ "sheet": 2 })),
            leave: run("stock.light", json!({})),
        }),
    }
}

impl wire::Guest for Rolls {
    fn declare(&self) -> wire::Declaration {
        let keys = ["grade", "on", "path", "sheet", "size", "table", "width"];
        let properties: serde_json::Map<_, _> = keys
            .map(|key| (key.to_string(), json!({})))
            .into_iter()
            .collect();
        let command = |id: &str| wire::CommandDecl {
            id: id.to_string(),
            settings: json!({ "type": "object", "properties": properties }),
            output: json!({ "type": "object" }),
            chord: (id == "stock.turn").then(|| wire::Chord {
                mods: wire::Mods {
                    shift: true,
                    ..Default::default()
                },
                key: "F7".to_string(),
            }),
            ..Default::default()
        };
        wire::Declaration {
            about: wire::About {
                id: "stock.rolls".to_string(),
                version: "1.0".to_string(),
                name: "stock-name".to_string(),
                about: "stock-name".to_string(),
                ..Default::default()
            },
            texts: vec![
                wire::TextTable {
                    language: "en".to_string(),
                    ftl: "stock-name = Rolls\npanel-stock-panel = Rolls\ntool-stock-tool = Rolls\n\
                          command-stock-window = Rolls in Their Own Window\n"
                        .to_string(),
                },
                wire::TextTable {
                    language: "ru".to_string(),
                    ftl: "panel-stock-panel = Рулоны\n".to_string(),
                },
            ],
            commands: [
                "ask", "grade", "light", "load", "save", "size", "table", "turn", "typed", "width",
                "window",
            ]
            .map(|name| command(&format!("stock.{name}")))
            .into(),
            tools: vec![wire::ToolDecl {
                id: "stock.tool".to_string(),
                ..Default::default()
            }],
            panels: vec![wire::PanelDecl {
                id: STOCK.to_string(),
                place: wire::PanelPlace::Side,
                contexts: Vec::new(),
                full_mode: false,
                title: "panel-stock-panel".to_string(),
                window: Some(wire::OwnWindow {
                    command: "stock.window".to_string(),
                }),
            }],
            settings_tabs: vec![wire::SettingsTabDecl {
                id: TAB.to_string(),
                title: "stock-name".to_string(),
                place: wire::SettingsPlace::Page,
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        use wire::{Content, Request, Response};
        let mut stock = self.0.lock().unwrap();
        let grade = |chosen| Content::Pick {
            label: plain("Grade"),
            options: ["A", "B", "C"]
                .iter()
                .enumerate()
                .map(|(at, name)| wire::PickOption {
                    name: plain(name),
                    note: plain(""),
                    enabled: true,
                    run: run("stock.grade", json!({ "grade": at })),
                })
                .collect(),
            chosen,
        };
        let (of, unit) = match stock.range {
            Some(_) => ("Turn", "°"),
            None => ("Size", "mm"),
        };
        let range = stock.range;
        let size = |value| Content::Amount {
            label: plain(of),
            value,
            decimals: 0,
            unit: plain(unit),
            tip: None,
            run: run("stock.size", json!({})),
            key: "size".to_string(),
            enabled: true,
            length: None,
            range,
            check: None,
        };
        let stepped = stock.stepped.map(|value| Content::Stepped {
            amount: Box::new(size(value)),
            step: STEP,
        });
        let row = |label: &str, control| Content::Setting {
            label: plain(label),
            control: Box::new(control),
            note: None,
        };
        let content = match request {
            Request::Run {
                command, settings, ..
            } => {
                let number = |key: &str| settings[key].as_u64().expect("a number") as usize;
                match command.as_str() {
                    "stock.ask" => stock.asks = true,
                    "stock.grade" => stock.grade = number("grade"),
                    "stock.table" => stock.table = number("table"),
                    "stock.size" if stock.stepped.is_some() => {
                        stock.stepped = settings["size"].as_f64();
                    }
                    "stock.load" => stock.loaded = settings["path"].as_str().map(str::to_string),
                    "stock.window" => stock.window = settings["on"].as_bool(),
                    _ => {}
                }
                return Ok(Response::Output(json!({})));
            }
            Request::Overlay { .. } => return Ok(Response::Marks(Vec::new())),
            Request::Popup { .. } => return Ok(Response::Popup(None)),
            Request::Menu { .. } => return Ok(Response::Menu(None)),
            Request::Tags { .. } => return Ok(Response::Tags(Vec::new())),
            Request::Shape { .. } => return Ok(Response::Shape(wire::PointerShape::Cross)),
            Request::Options { .. } => vec![width(60, Some(stock.table)), size(40.0)],
            Request::Panel { .. } if stock.lit => vec![lit()],
            Request::Panel { .. } => vec![stepped.unwrap_or_else(|| grade(stock.grade))],
            Request::SettingsTab { .. } => vec![
                row(
                    "Stock list",
                    Content::Button {
                        label: plain("Ask…"),
                        run: run("stock.ask", json!({})),
                        enabled: true,
                        tip: None,
                    },
                ),
                row(of, stepped.unwrap_or_else(|| size(40.0))),
                row("Grade", grade(stock.grade)),
            ],
            Request::Window { .. } => {
                return Ok(Response::Window(Box::new(wire::WindowContent {
                    title: plain("Rolls"),
                    picture: None,
                    above: None,
                    beside: Some(Content::List(vec![match stepped {
                        Some(stepped) => stepped,
                        None if stock.lit => lit(),
                        None => width(5, None),
                    }])),
                    status: None,
                })));
            }
            _ => return Ok(Response::Done),
        };
        Ok(Response::Content(Some(Content::List(content))))
    }
}

/// The module's attendant: it notes the news of its tab and asks what its commands left for it.
struct Clerk(Stocked);

impl Attendant for Clerk {
    fn news(&mut self, _: &mut Attending<'_>, news: News) {
        if let News::SettingsTab { tab, on } = news {
            assert_eq!(tab, TAB);
            self.0.lock().unwrap().tab.push(on);
        }
    }

    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        let mut stock = self.0.lock().unwrap();
        let window = cx.session().windows()[0];
        if std::mem::take(&mut stock.asks) {
            for request in asks(window) {
                cx.request(request);
            }
        }
        if let Some(on) = stock.window.take() {
            let panel = STOCK;
            cx.request(WindowRequest::PanelWindow { window, panel, on });
        }
        Turn::default()
    }
}

/// What `stock.ask` asks of the program's window.
fn asks(window: ifpdf_view_commands::WindowId) -> [WindowRequest; 3] {
    let run = |id: &str| Invocation {
        id: id.to_string(),
        settings: json!({ "sheet": 2 }),
    };
    [
        WindowRequest::Browse {
            window,
            address: "https://example.com/rolls".to_string(),
        },
        WindowRequest::OpenFile {
            window,
            invocation: run("stock.load"),
            key: "path",
            extensions: &["csv"],
            several: false,
        },
        WindowRequest::SaveFile {
            window,
            invocation: run("stock.save"),
            key: "path",
            name: "rolls.csv".to_string(),
        },
    ]
}

struct Rolled(Stocked);

impl Extension for Rolled {
    fn name(&self) -> &'static str {
        "stock"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        let (guest, own) = (Arc::clone(&self.0), Arc::clone(&self.0));
        r.guest_module_with(
            Arc::new(move || Box::new(Rolls(Arc::clone(&guest)))),
            Box::new(move |r| r.attendant(Box::new(Clerk(own)))),
        )
    }
}

/// The program's window with the module's section alone in its side panel, at scale 1.
fn stock(shared: &Stocked) -> Bench {
    let app = App::new(Identity::new("works-view", "Works", "1.0"));
    let app = app.extension(Rolled(Arc::clone(shared)));
    let mut bench = Bench::new(app.expect("the module registers"), (800, 500), 1.0);
    alone(&mut bench, STOCK);
    bench
}

/// The one of `found`.
#[track_caller]
fn one(found: &[Found]) -> Found {
    assert_eq!(found.len(), 1, "{found:?}");
    found[0]
}

/// What ran since the last question, one invocation.
#[track_caller]
fn one_ran(bench: &mut Bench) -> (String, Value) {
    let ran = bench.ran();
    let [run] = &ran[..] else {
        panic!("one: {ran:?}");
    };
    (run.id.clone(), run.settings.clone())
}

/// a module's page in the settings window, opened as a user's command does. Its
/// button's requests are read from the bench and the dialog's answer run by the test; the attendant
/// has the news of the page when a call returns.
#[test]
fn a_modules_tab_of_the_settings_window() {
    let shared = Stocked::default();
    let mut bench = stock(&shared);
    let told = || std::mem::take(&mut shared.lock().unwrap().tab);
    assert!(bench.settings().is_none());
    bench.asked();
    bench.run("app.settings", json!({ "tab": TAB }));
    assert_eq!(told(), [true]);
    let show = WindowRequest::Show(AppWindow::Settings);
    assert_eq!(bench.asked(), [show]);
    bench.ran();

    let mut settings = bench.settings().expect("it is open");
    settings.compare(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests"),
        "bench_settings_tab",
    );
    settings.click(one(&settings.find("stock.ask", &json!({}))));
    assert_eq!(one_ran(&mut bench).0, "stock.ask");
    let asked = bench.asked();
    assert_eq!(asked, asks(bench.window()));
    let WindowRequest::OpenFile {
        invocation, key, ..
    } = &asked[1]
    else {
        panic!("{asked:?}");
    };
    let mut answer = invocation.settings.clone();
    answer[*key] = json!("/rolls.csv");
    bench.run(&invocation.id, answer);
    assert_eq!(shared.lock().unwrap().loaded.as_deref(), Some("/rolls.csv"));
    bench.ran();

    let mut settings = bench.settings().expect("it is open");
    settings.click(one(&settings.find("stock.size", &json!({}))));
    settings.type_text("75");
    settings.key(Key::Enter);
    let (id, size) = one_ran(&mut bench);
    assert_eq!(id, "stock.size");
    assert_eq!(size["size"].as_f64(), Some(75.0));

    assert!(told().is_empty(), "the same tab");
    let mut settings = bench.settings().expect("it is open");
    settings.click(settings.tab("memory"));
    assert_eq!(told(), [false]);
    assert_eq!(settings.find("stock.ask", &json!({})), []);
    // The page stands behind the button of its extension's row.
    settings.click(settings.tab("extensions"));
    assert!(told().is_empty(), "the list is not the page");
    let first = json!({ "id": "view.meter", "on": false });
    let first = one(&settings.find("app.extension", &first));
    settings.wheel(first, [0.0, -10_000.0]);
    settings.click(one(&settings.find("app.settings", &json!({ "tab": TAB }))));
    assert_eq!(told(), [true]);
    settings.close();
    assert_eq!(told(), [false]);
    assert!(bench.settings().is_none());
}

/// the lists of fields: a field typed into in the options, with a table of two places, a
/// choice in a panel and in the settings window, a field typed into in a panel's own window. Each is
/// found by what its list runs, opened, and a row of it picked, one out of sight too.
#[test]
fn the_lists_of_the_fields() {
    let shared = Stocked::default();
    let mut bench = stock(&shared);
    bench.run("tool.pick", json!({ "id": "stock.tool" }));
    assert_eq!(bench.message(), None);
    bench.ran();
    let is = |width: usize| json!({ "width": width });
    let ran = |width: usize| ("stock.width".to_string(), is(width));

    assert_eq!(bench.find("stock.width", &is(55)), [], "it is closed");
    let field = one(&bench.with_list("stock.width", &is(55)));
    assert_eq!(field, one(&bench.find("stock.typed", &json!({}))));
    for width in [55, 3] {
        bench.open_list(field);
        bench.click(one(&bench.find("stock.width", &is(width))));
        assert_eq!(one_ran(&mut bench), ran(width));
        assert_eq!(
            bench.find("stock.width", &is(width)),
            [],
            "a pick closes it"
        );
    }
    // A place stays open with its own rows.
    bench.open_list(field);
    bench.click(one(&bench.find("stock.table", &json!({ "table": 1 }))));
    let table = ("stock.table".to_string(), json!({ "table": 1 }));
    assert_eq!(one_ran(&mut bench), table);
    bench.click(one(&bench.find("stock.width", &is(1042))));
    assert_eq!(one_ran(&mut bench), ran(1042));

    let plain = one(&bench.find("stock.size", &json!({})));
    let said = refused(|| bench.open_list(plain));
    assert!(
        said.contains("stock.size") && said.contains("no list"),
        "{said}"
    );

    let grade = |at: usize| json!({ "grade": at });
    let graded = |at: usize| ("stock.grade".to_string(), grade(at));
    assert_eq!(bench.find("stock.grade", &grade(2)), [], "a closed choice");
    bench.open_list(one(&bench.with_list("stock.grade", &grade(2))));
    bench.click(one(&bench.find("stock.grade", &grade(2))));
    assert_eq!(one_ran(&mut bench), graded(2));

    bench.run("app.settings", json!({ "tab": TAB }));
    bench.ran();
    let mut settings = bench.settings().expect("it is open");
    settings.open_list(one(&settings.with_list("stock.grade", &grade(1))));
    settings.click(one(&settings.find("stock.grade", &grade(1))));
    assert_eq!(one_ran(&mut bench), graded(1));
    assert_eq!(shared.lock().unwrap().grade, 1);

    bench.run("stock.window", json!({ "on": true }));
    bench.ran();
    let mut own = bench.panel_window(STOCK).expect("it is open");
    own.open_list(one(&own.with_list("stock.width", &is(4))));
    own.click(one(&own.find("stock.width", &is(4))));
    assert_eq!(one_ran(&mut bench), ran(4));
}

/// a number typed in the column of a panel's own window, then a press on a row there, which
/// acts on the press: the number runs first, on the board it was typed for, though it makes the
/// pressed row anew, then the row's command.
#[test]
fn a_number_left_by_a_row_in_a_panels_own_window() {
    let shared = Shared::default();
    let mut bench = sketches(&shared, 1.0);
    {
        let mut sketch = shared.lock().unwrap();
        sketch.parts = vec!["beside", "boards"];
        sketch.long = ["40", "50"].map(str::to_string);
    }
    bench.run("sketch.window", json!({ "on": true }));
    bench.ran();
    let mut own = bench.panel_window(SHEET).expect("it is open");
    own.click(own.find("sketch.cut", &json!({}))[0]);
    own.type_text("75");
    own.click(own.find("sketch.choose", &json!({ "board": 2 }))[0]);
    let ran: Vec<_> = (bench.ran().into_iter())
        .map(|run| (run.id, run.settings))
        .collect();
    let cut = ("sketch.cut".to_string(), json!({ "long": "75" }));
    let choose = ("sketch.choose".to_string(), json!({ "board": 2 }));
    assert_eq!(ran, [cut, choose]);
    let sketch = shared.lock().unwrap();
    assert_eq!(
        (sketch.chosen, &sketch.long),
        (1, &["75", "50"].map(str::to_string))
    );
}

/// a row with a hover and no click, in a section and in the panel's own window: found by
/// `find_hover`, not by `find`. In the section `hover` runs its command and nothing else.
#[test]
fn a_row_found_by_its_hover() {
    let shared = Stocked::default();
    shared.lock().unwrap().lit = true;
    let mut bench = stock(&shared);
    let sheet = json!({ "sheet": 2 });
    let row = one(&bench.find_hover("stock.light", &sheet));
    assert_eq!(bench.find("stock.light", &sheet), []);
    assert_eq!(bench.find_hover("stock.light", &json!({ "sheet": 3 })), []);
    let said = refused(|| bench.hover(row.at([0.5, 3.0])));
    assert!(said.contains("stock.light"), "{said}");
    bench.hover(row);
    assert_eq!(
        one_ran(&mut bench),
        ("stock.light".to_string(), sheet.clone())
    );

    bench.run("stock.window", json!({ "on": true }));
    bench.ran();
    let mut own = bench.panel_window(STOCK).expect("it is open");
    let row = one(&own.find_hover("stock.light", &sheet));
    assert_eq!(own.find("stock.light", &sheet), []);
    own.hover(row);
    // The window itself drops a row's hover (`panel_window::act`); nor does a click command run.
    assert_eq!(bench.ran(), []);
}

/// a command's chord with Shift.
#[test]
fn a_chord_with_shift() {
    let mut bench = stock(&Stocked::default());
    bench.key(Key::F7);
    assert_eq!(bench.ran(), []);
    bench.key_by(Key::F7, Mods::SHIFT);
    assert_eq!(one_ran(&mut bench).0, "stock.turn");
}

/// Up in a stepped field, and Shift+Up, as the program takes them before the field moves its
/// caret: each runs the field's command with its own step on the value in effect, nothing typed.
#[test]
fn a_stepped_field_by_its_keys() {
    let shared = Stocked::default();
    shared.lock().unwrap().stepped = Some(40.0);
    let mut bench = stock(&shared);
    bench.click(one(&bench.find("stock.size", &json!({}))));
    bench.ran();
    bench.key(Key::Up);
    let small = bench.ran();
    bench.key_by(Key::Up, Mods::SHIFT);
    let large = bench.ran();
    let sizes: [Vec<Option<f64>>; 2] = [small, large].map(|ran| {
        let sizes = ran.iter().filter(|run| run.id == "stock.size");
        sizes.map(|run| run.settings["size"].as_f64()).collect()
    });
    let [up, up_by_shift] = STEP;
    let expected = [40.0 + up, 40.0 + up + up_by_shift].map(|size| vec![Some(size)]);
    assert_eq!(sizes, expected);
}

/// Where a panel's number field stands.
#[derive(Clone, Copy, Debug)]
enum Place {
    Drawer,
    Own,
    Settings,
}

/// The sizes `stock.size` was run with since the last question.
fn sizes(bench: &mut Bench) -> Vec<f64> {
    let ran = bench.ran().into_iter();
    let ran = ran.filter(|run| run.id == "stock.size");
    ran.map(|run| run.settings["size"].as_f64().expect("a number"))
        .collect()
}

/// A press on the field of the size in `place` with the size `from` in effect, then `text` typed and
/// Enter, or the `keys`, each with Shift or not: the sizes run.
fn in_field(
    bench: &mut Bench,
    place: Place,
    from: f64,
    text: &str,
    keys: &[(Key, Mods)],
) -> Vec<f64> {
    bench.run("stock.size", json!({ "size": from }));
    bench.ran();
    macro_rules! act {
        ($window:expr) => {{
            let window = &mut $window;
            window.click(one(&window.find("stock.size", &json!({}))));
            if !text.is_empty() {
                window.type_text(text);
                window.key(Key::Enter);
            }
            for (key, mods) in keys {
                window.key_by(*key, *mods);
            }
        }};
    }
    match place {
        Place::Drawer => act!(*bench),
        Place::Own => act!(bench.panel_window(STOCK).expect("it is open")),
        Place::Settings => act!(bench.settings().expect("it is open")),
    }
    sizes(bench)
}

/// The bench of a field of degrees of `range`, in every window it stands in.
fn degrees(shared: &Stocked, range: Option<[f64; 2]>) -> Bench {
    *shared.lock().unwrap() = Stock {
        stepped: Some(10.0),
        range,
        ..Default::default()
    };
    let mut bench = stock(shared);
    bench.run("app.settings", json!({ "tab": TAB }));
    bench.run("stock.window", json!({ "on": true }));
    bench
}

/// a field whose range has a least below 0 takes a number with a sign, of the range alone; a
/// field of no range or of a least of 0 takes no sign.
#[test]
fn a_negative_number_typed() {
    let shared = Stocked::default();
    let turn = Some([-180.0, 180.0]);
    for place in [Place::Drawer, Place::Own, Place::Settings] {
        let mut bench = degrees(&shared, turn);
        for (text, runs) in [
            ("-45", vec![-45.0]),
            ("−45", vec![-45.0]),
            ("- 45", vec![-45.0]),
            ("-0", vec![0.0]),
            ("-181", vec![]),
            ("181", vec![]),
        ] {
            let ran = in_field(&mut bench, place, 10.0, text, &[]);
            assert_eq!(ran, runs, "{text:?}, {place:?}");
        }
        for range in [None, Some([0.0, 100.0])] {
            let mut bench = degrees(&shared, range);
            let ran = in_field(&mut bench, place, 10.0, "-45", &[]);
            assert!(ran.is_empty(), "{range:?}, {place:?}: {ran:?}");
        }
    }
}

/// the steps of a field with a range go across 0 and stop at its ends, where they run
/// nothing; so in every window.
#[test]
fn steps_within_a_range() {
    let shared = Stocked::default();
    let [small, large] = STEP;
    let (up, down) = ((Key::Up, Mods::NONE), (Key::Down, Mods::NONE));
    let (far_up, far_down) = ((Key::Up, Mods::SHIFT), (Key::Down, Mods::SHIFT));
    for place in [Place::Drawer, Place::Own, Place::Settings] {
        let mut bench = degrees(&shared, Some([-180.0, 180.0]));
        let ran = in_field(&mut bench, place, 1.0, "", &[down, down, up, up]);
        let under = 1.0 - small;
        assert_eq!(ran, [under, under - small, under, 1.0], "{place:?}");
        for (from, keys, end) in [
            (180.0 - large + 1.0, [far_up, up], 180.0),
            (large - 180.0 - 1.0, [far_down, down], -180.0),
        ] {
            let ran = in_field(&mut bench, place, from, "", &keys);
            assert_eq!(ran, [end], "{place:?}, from {from}");
        }
    }
}





#[test]
fn a_step_goes_from_the_number_typed() {
    let shared = Stocked::default();
    let [small, large] = STEP;
    for place in [Place::Drawer, Place::Own, Place::Settings] {
        let mut bench = degrees(&shared, Some([-180.0, 180.0]));
        macro_rules! act {
            ($window:expr, $text:expr) => {{
                let window = &mut $window;
                window.click(one(&window.find("stock.size", &json!({}))));
                window.type_text($text);
                window.key(Key::Up);
                window.key_by(Key::Up, Mods::SHIFT);
                window.key(Key::Tab);
            }};
        }
        for (text, from) in [("70", 70.0), ("abc", 70.0 + small + large)] {
            match place {
                Place::Drawer => act!(bench, text),
                Place::Own => act!(bench.panel_window(STOCK).expect("it is open"), text),
                Place::Settings => act!(bench.settings().expect("it is open"), text),
            }
            let up = from + small;
            assert_eq!(sizes(&mut bench), [up, up + large], "{text:?}, {place:?}");
            assert_eq!(bench.message(), None, "{text:?}, {place:?}");
        }
    }
}

/// a drawer's field of degrees at the end of its range and between, in both languages.
#[test]
fn pictures_of_a_negative_number() {
    let shared = Stocked::default();
    let mut bench = degrees(&shared, Some([-180.0, 180.0]));
    bench.panel_window(STOCK).expect("it is open").close();
    for language in ["en", "ru"] {
        bench.run("app.language", json!({ "language": language }));
        for size in [-180.0, -45.0] {
            bench.run("stock.size", json!({ "size": size }));
            let name = format!("bench_degrees_{}_{language}", -size);
            bench.compare_section(STOCK, concat!(env!("CARGO_MANIFEST_DIR"), "/tests"), &name);
        }
    }
}

/// Settings › View's choice of the place for a file opened from outside View.
#[test]
fn the_place_of_a_file_from_outside_is_chosen() {
    let mut bench = Bench::new(App::new(Identity::view()), (640, 400), 1.0);
    bench.run("app.settings", json!({ "tab": "view" }));
    bench.ran();
    let mut settings = bench.settings().expect("it is open");
    let same = settings.find("app.files.outside", &json!({ "in": "same" }));
    let [same] = same[..] else {
        panic!("one button: {same:?}")
    };
    settings.click(same);
    assert_eq!(one_ran(&mut bench).0, "app.files.outside");
    assert_eq!(bench.session().files_outside(), FilesOutside::Same);
}

const PLAN: &str = "plan.sheets";
const ROW: f64 = 24.0;

/// A row of the long list by what it is of, which no fold changes: a sheet, and a part of it from 1;
/// the sheet's own row is 0.
type Of = (u32, u32);

/// What a test and the module with the long list share.
struct Plan {
    sheets: u32,
    /// The parts of each sheet.
    parts: u32,
    /// Whether the sheets are open, but for those of `turned`.
    open: bool,
    turned: BTreeSet<u32>,
    picked: Option<Of>,
    /// The list's own name.
    list: &'static str,
    show: Option<wire::ShowRow>,
    /// The lines of text above the list; 0: the list is the drawer's whole content.
    lines: usize,
    /// The rows have no `tree`, nor what draws it.
    flat: bool,
    /// The parts say which row their sheet is; one of the second sheet names a row under itself.
    parents: bool,
    /// The sheets run nothing and have no right click.
    mute: bool,
    /// `plan.fold` changes nothing.
    stuck: bool,
    /// The rows from this index on are not at hand; none: all are.
    late: Option<u32>,
    /// The late rows asked and noted, for the job to bring.
    noted: BTreeSet<u32>,
    /// Lets the attendant's job begin: it brings the rows before this index.
    brings: Option<u32>,
    wake: Option<Wake>,
    /// The job has brought its rows, and no turn has said so yet.
    changed: bool,
    /// The rows asked since the panel was asked last.
    asked: Vec<Range<u32>>,
    /// The rows have lasting keys.
    keys: bool,
    /// The rows added at the top, the newest first: each a sheet [`ADDED`], its part its number.
    added: u32,
    /// The window whose list has these rows; that of any other has 40 more.
    of: Option<u64>,
    /// So many are added as the module is told of a document opened.
    opened: u32,
    /// A row over the list that runs `plan.pick` for [`BUTTON`].
    button: bool,
}

const ADDED: u32 = 5_000_000;
const BUTTON: Of = (6_000_000, 0);

type Planned = Arc<Mutex<Plan>>;

impl Plan {
    /// A tree of `sheets`, all open, with 499 parts each, whole at hand.
    fn new(sheets: u32) -> Plan {
        Plan {
            sheets,
            parts: 499,
            open: true,
            turned: BTreeSet::new(),
            picked: None,
            list: "all",
            show: None,
            lines: 1,
            flat: false,
            parents: false,
            mute: false,
            stuck: false,
            late: None,
            noted: BTreeSet::new(),
            brings: None,
            wake: None,
            changed: false,
            asked: Vec::new(),
            keys: false,
            added: 0,
            of: None,
            opened: 0,
            button: false,
        }
    }

    fn is_open(&self, sheet: u32) -> bool {
        self.open != self.turned.contains(&sheet)
    }

    /// The rows of one sheet.
    fn of_sheet(&self, open: bool) -> u32 {
        1 + if open { self.parts } else { 0 }
    }

    fn count(&self) -> u32 {
        self.index((self.sheets, 0))
    }

    /// Where a row stands among the open ones.
    fn index(&self, (sheet, part): Of) -> u32 {
        if sheet == ADDED {
            return self.added - 1 - part;
        }
        let turned = self.turned.range(..sheet).count() as u32;
        let above = turned * self.of_sheet(!self.open) + self.added;
        above + (sheet - turned) * self.of_sheet(self.open) + part
    }

    /// The row at `index`: by arithmetic between the sheets turned.
    fn at(&self, mut index: u32) -> Of {
        if index < self.added {
            return (ADDED, self.added - 1 - index);
        }
        index -= self.added;
        let (all, mut first) = (self.of_sheet(self.open), 0);
        for sheet in &self.turned {
            let before = (sheet - first) * all;
            if index < before {
                break;
            }
            index -= before;
            let own = self.of_sheet(!self.open);
            if index < own {
                return (*sheet, index);
            }
            index -= own;
            first = sheet + 1;
        }
        (first + index / all, index % all)
    }

    /// Where the row of this key stands, if it is there.
    fn found(&self, key: u64) -> Option<u32> {
        let of = ((key / 1_000) as u32, (key % 1_000) as u32);
        let there = match of {
            (ADDED, part) => part < self.added,
            (sheet, part) => part == 0 || self.is_open(sheet),
        };
        there.then(|| self.index(of))
    }

    fn row(&self, of: Of) -> wire::Content {
        let (sheet, part) = of;
        let level = if sheet == ADDED { 0 } else { part.min(1) };
        let name = match part {
            part if sheet == ADDED => format!("Added {part}"),
            0 => format!("Sheet {}", sheet + 1),
            part => format!("Part {part} of sheet {}", sheet + 1),
        };
        let folded = (part == 0 && sheet != ADDED).then(|| !self.is_open(sheet));
        let fold = wire::Content::Fold {
            depth: level,
            folded,
            run: folded.map(|_| run("plan.fold", json!({ "sheet": sheet }))),
            label: plain("Parts"),
        };
        let label = wire::Content::Label(plain(&name));
        wire::Content::Row {
            items: match self.flat {
                true => vec![label],
                false => vec![fold, label],
            },
            selected: self.picked == Some(of),
            dimmed: false,
            tooltip: None,
            run: (!self.mute || part > 0).then(|| run("plan.pick", is(of))),
            context: None,
            tree: (!self.flat).then(|| wire::TreeItem {
                level: 1 + level,
                expanded: folded.map(|folded| !folded),
                parent: (self.parents && level > 0).then(|| match of {
                    (1, 400) => self.index((1, 401)),
                    _ => self.index((sheet, 0)),
                }),
            }),
            hover: Some(wire::Hover {
                enter: run("plan.enter", is(of)),
                leave: run("plan.leave", is(of)),
            }),
        }
    }
}

/// A row as the settings of its commands say it.
fn is((sheet, part): Of) -> Value {
    json!({ "sheet": sheet, "part": part })
}

/// The module's guest: a drawer with the long list, under lines of text or alone.
struct Drafts(Planned);

impl wire::Guest for Drafts {
    fn declare(&self) -> wire::Declaration {
        let command = |id: &str| wire::CommandDecl {
            id: id.to_string(),
            settings: json!({
                "type": "object",
                "properties": { "sheet": {}, "part": {} },
            }),
            output: json!({ "type": "object" }),
            ..Default::default()
        };
        wire::Declaration {
            about: wire::About {
                id: "plan.drafts".to_string(),
                version: "1.0".to_string(),
                name: "plan-name".to_string(),
                about: "plan-name".to_string(),
                ..Default::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "plan-name = Plan\npanel-plan-sheets = Sheets\n".to_string(),
            }],
            commands: ["plan.enter", "plan.fold", "plan.leave", "plan.pick"]
                .map(command)
                .into(),
            panels: vec![wire::PanelDecl {
                id: PLAN.to_string(),
                place: wire::PanelPlace::Drawer(wire::Icon("M4 4H20V20H4Z".to_string())),
                contexts: Vec::new(),
                full_mode: false,
                title: "panel-plan-sheets".to_string(),
                window: None,
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        use wire::{Content, Request, Response};
        let mut plan = self.0.lock().unwrap();
        Ok(match request {
            Request::Run {
                command, settings, ..
            } => {
                let number = |key: &str| settings[key].as_u64().expect("a number") as u32;
                match command.as_str() {
                    "plan.fold" => {
                        let sheet = number("sheet");
                        if !plan.stuck && !plan.turned.remove(&sheet) {
                            plan.turned.insert(sheet);
                        }
                    }
                    "plan.pick" => plan.picked = Some((number("sheet"), number("part"))),
                    _ => {}
                }
                Response::Output(json!({}))
            }
            Request::Opened { .. } => {
                plan.added += plan.opened;
                Response::Done
            }
            Request::RowsAt { keys, .. } => {
                Response::RowsAt(keys.into_iter().map(|key| plan.found(key)).collect())
            }
            Request::Panel { window, .. } => {
                if plan.of.is_some_and(|of| of != window) {
                    plan.added = 40;
                }
                plan.asked.clear();
                let line = |at| Content::Label(plain(&format!("Line {}", at + 1)));
                let list = Content::Rows {
                    id: plan.list.to_string(),
                    count: plan.count(),
                    height: ROW,
                    show: plan.show,
                };
                let button = plan.button.then(|| Content::Row {
                    items: vec![Content::Label(plain("Button"))],
                    selected: false,
                    dimmed: false,
                    tooltip: None,
                    run: Some(run("plan.pick", is(BUTTON))),
                    context: None,
                    tree: None,
                    hover: None,
                });
                let lines = (0..plan.lines).map(line).chain(button);
                Response::Content(Some(match plan.lines {
                    0 => list,
                    _ => Content::List(lines.chain([list]).collect()),
                }))
            }
            Request::Rows {
                panel,
                id,
                from,
                to,
                ..
            } => {
                assert_eq!((panel.as_str(), id.as_str()), (PLAN, plan.list));
                assert!(from < to && to <= plan.count(), "{from} to {to}");
                plan.asked.push(from..to);
                let there = plan.late.unwrap_or(u32::MAX);
                let mut new = false;
                for index in from.max(there)..to {
                    new |= plan.noted.insert(index);
                }
                if let Some(wake) = plan.wake.as_ref().filter(|_| new) {
                    wake();
                }
                let row = |index| (index < there).then(|| plan.row(plan.at(index)));
                if plan.keys {
                    let keyed = |index| {
                        let (sheet, part) = plan.at(index);
                        wire::KeyedRow {
                            key: u64::from(sheet) * 1_000 + u64::from(part),
                            row: row(index),
                        }
                    };
                    return Ok(Response::KeyedRows((from..to).map(keyed).collect()));
                }
                Response::Rows((from..to).map(row).collect())
            }
            _ => Response::Done,
        })
    }
}

/// The module's attendant: brings the late rows the guest noted, in a job of its own.
struct Planner(Planned);

impl Attendant for Planner {
    fn news(&mut self, _: &mut Attending<'_>, _: News) {}

    fn ended(&mut self, _: &mut Attending<'_>, _: JobId, result: JobResult) {
        let before = result
            .expect("the rows")
            .downcast::<u32>()
            .expect("an index");
        let mut plan = self.0.lock().unwrap();
        plan.late = Some(*before);
        plan.noted.clear();
        plan.changed = true;
    }

    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        let window = cx.session().windows()[0];
        let mut plan = self.0.lock().unwrap();
        plan.wake.get_or_insert_with(|| cx.waker());
        if !plan.noted.is_empty()
            && let Some(before) = plan.brings.take()
        {
            let job = Job::new(move |_| Ok(Box::new(before)));
            cx.start("rows", JobOf::Window(window), JobWhen::Beside, job);
        }
        Turn {
            changed: std::mem::take(&mut plan.changed),
            ..Turn::default()
        }
    }
}

struct Planning(Planned);

impl Extension for Planning {
    fn name(&self) -> &'static str {
        "plan"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        let (guest, own) = (Arc::clone(&self.0), Arc::clone(&self.0));
        r.guest_module_with(
            Arc::new(move || Box::new(Drafts(Arc::clone(&guest)))),
            Box::new(move |r| r.attendant(Box::new(Planner(own)))),
        )
    }
}

fn drawer(bench: &mut Bench, open: bool) {
    bench.run("window.drawer", json!({ "id": PLAN, "open": open }));
    assert_eq!(bench.message(), None);
    bench.ran();
}

/// The program's window with the drawer of the long list open.
fn planned(plan: Plan) -> (Planned, Bench) {
    let shared = Arc::new(Mutex::new(plan));
    let app = App::new(Identity::new("works-view", "Works", "1.0"));
    let app = app.extension(Planning(Arc::clone(&shared)));
    let mut bench = Bench::new(app.expect("the module registers"), (800, 500), 1.0);
    drawer(&mut bench, true);
    (shared, bench)
}

/// Changes what the guest answers and refreshes the window, as an event with nothing to do with it.
fn change(shared: &Planned, bench: &mut Bench, change: impl FnOnce(&mut Plan)) {
    change(&mut shared.lock().unwrap());
    bench.settle();
}

/// The row that runs `plan.pick` for `of`.
#[track_caller]
fn row_of(bench: &Bench, of: Of) -> Found {
    one(&bench.find("plan.pick", &is(of)))
}

/// The rows whose middle is in view, none of them blank: the first and the last by the pointer over
/// them, each between by its own command. What the pointer ran on its way is dropped.
#[track_caller]
fn in_view(shared: &Planned, bench: &mut Bench) -> Range<u32> {
    bench.settle();
    let asked: Vec<u32> = shared
        .lock()
        .unwrap()
        .asked
        .iter()
        .cloned()
        .flatten()
        .collect();
    let row = |index: u32| is(shared.lock().unwrap().at(index));
    let mut seen = |index: &u32| {
        let row = bench.find("plan.pick", &row(*index)).first().copied();
        row.is_some_and(|row| catch_unwind(AssertUnwindSafe(|| bench.hover(row))).is_ok())
    };
    let first = asked
        .iter()
        .copied()
        .find(&mut seen)
        .expect("a row in view");
    let last = asked
        .iter()
        .rev()
        .copied()
        .find(&mut seen)
        .expect("a row in view");
    for index in first..=last {
        one(&bench.find("plan.pick", &row(index)));
    }
    bench.ran();
    first..last + 1
}

/// [`in_view`], `full` rows or one less: the view ends where the panel does.
#[track_caller]
fn whole(shared: &Planned, bench: &mut Bench, full: usize) -> Range<u32> {
    let seen = in_view(shared, bench);
    assert!(seen.len() + 1 >= full, "{seen:?}, not {full}");
    seen
}

/// The row `index` stands in the middle of `view`.
#[track_caller]
fn in_middle(index: u32, view: &Range<u32>) {
    assert!(view.contains(&index), "{index} of {view:?}");
    let (above, below) = (index - view.start, view.end - 1 - index);
    assert!(above.abs_diff(below) <= 1, "{index} of {view:?}");
}

/// The commands of the pointer's way since the last question, each with its row.
fn way(bench: &mut Bench) -> Vec<(String, Of)> {
    let of = |run: Invocation| {
        let number = |key: &str| run.settings[key].as_u64().unwrap_or_default() as u32;
        (run.id.clone(), (number("sheet"), number("part")))
    };
    bench.ran().into_iter().map(of).collect()
}

/// a tree of 500,000 rows in the window: the pointer, the wheel, the folds, another list,
/// the keys, and a row brought into view.
#[test]
fn a_long_list_by_the_bench() {
    let (shared, mut bench) = planned(Plan::new(1_000));
    let last = (999, 499);
    assert_eq!(shared.lock().unwrap().count(), 500_000);
    let full = in_view(&shared, &mut bench).len();
    assert!(full > 10, "{full}");
    assert_eq!(whole(&shared, &mut bench, full).start, 0);

    // 1. A step of the wheel over a still pointer.
    bench.hover(row_of(&bench, (0, 4)));
    bench.ran();
    bench.wheel(row_of(&bench, (0, 4)), [0.0, -5.0 * ROW]);
    let moved = [("plan.leave", (0, 4)), ("plan.enter", (0, 9))];
    let moved = moved.map(|(id, of)| (id.to_string(), of));
    let mut ran = way(&mut bench);
    ran.sort_by_key(|(id, _)| id == "plan.enter");
    assert_eq!(ran, moved);
    whole(&shared, &mut bench, full);

    // 2. To the end by the wheel, and a click on the last row.
    let row = row_of(&bench, (0, 9));
    bench.wheel(row, [0.0, -20_000_000.0]);
    assert_eq!(whole(&shared, &mut bench, full).end, 500_000);
    bench.click(row_of(&bench, last));
    assert_eq!(shared.lock().unwrap().picked, Some(last));

    // 3. A sheet folded by its triangle keeps its place, and the next one comes under it.
    let end = row_of(&bench, last);
    bench.wheel(end, [0.0, f64::from(1_000 - full as u32 / 2) * ROW]);
    let view = whole(&shared, &mut bench, full);
    let sheet = |at: u32| shared.lock().unwrap().at(at);
    let own = view.clone().find(|at| sheet(*at).1 == 0).expect("a sheet");
    let (folded, _) = sheet(own);
    let triangle =
        |bench: &Bench, sheet: u32| one(&bench.find("plan.fold", &json!({ "sheet": sheet })));
    bench.click(triangle(&bench, folded));
    let after = whole(&shared, &mut bench, full);
    assert_eq!((after.start, sheet(own)), (view.start, (folded, 0)));
    assert_eq!(sheet(own + 1), (folded + 1, 0));
    row_of(&bench, (folded + 1, 0));

    // 4. At the end all are folded: the last sheets, and no row is asked past them.
    let row = row_of(&bench, (folded, 0));
    bench.wheel(row, [0.0, -20_000_000.0]);
    let fold = |plan: &mut Plan, open: bool| {
        plan.open = open;
        plan.turned.clear();
    };
    change(&shared, &mut bench, |plan| fold(plan, false));
    assert_eq!(whole(&shared, &mut bench, full).end, 1_000);
    assert_eq!(bench.message(), None);

    // 5. Another list begins at its top.
    change(&shared, &mut bench, |plan| {
        fold(plan, true);
        plan.list = "other";
    });
    assert_eq!(whole(&shared, &mut bench, full).start, 0);

    // 6. A triangle held, its row scrolled away and back, and let go.
    change(&shared, &mut bench, |plan| {
        plan.turned.extend(0..full as u32 - 3);
    });
    let low = full as u32 - 4;
    let held = triangle(&bench, low);
    bench.hold(held, Button::Primary, Mods::NONE);
    let turned = shared.lock().unwrap().turned.clone();
    for by in [-10.0, 10.0] {
        bench.wheel(held, [0.0, by * ROW]);
    }
    bench.let_go(held, Button::Primary, Mods::NONE);
    let mut now = turned;
    now.remove(&low);
    assert_eq!(shared.lock().unwrap().turned, now, "folded once");
    assert_eq!(whole(&shared, &mut bench, full).start, 0);

    // 7. A second line above the list.
    change(&shared, &mut bench, |plan| plan.lines = 2);
    assert_eq!(whole(&shared, &mut bench, full - 1).start, 0);

    // 8. A list without `tree`: Down goes on from the row in view last, and Enter runs its command.
    let focus_next = |bench: &mut Bench| {
        change(&shared, bench, |plan| {
            fold(plan, true);
            plan.flat = true;
        });
        let view = whole(&shared, bench, full - 1);
        let [above, near, next] = {
            let plan = shared.lock().unwrap();
            [2, 1, 0].map(|up| plan.at(view.end - up))
        };
        onto(bench, above, near);
        bench.key(Key::Down);
        let view = whole(&shared, bench, full - 1);
        assert_eq!(shared.lock().unwrap().at(view.end - 1), next);
        bench.key(Key::Enter);
        assert_eq!(picks(bench), [next]);
        next
    };
    let (own, part) = focus_next(&mut bench);
    assert!(part > 0, "its sheet's own row stands above it");
    bench.run("plan.fold", json!({ "sheet": own }));
    bench.key(Key::Enter);
    assert_eq!(picks(&mut bench), [], "no other row's");

    // 9. A row brought into view, the focus where it was.
    let next = focus_next(&mut bench);
    let show = |row: u32, request: u32| {
        Some(wire::ShowRow {
            row,
            request,
            place: None,
        })
    };
    change(&shared, &mut bench, |plan| plan.show = show(250_000, 1));
    let view = whole(&shared, &mut bench, full - 1);
    in_middle(250_000, &view);
    bench.key(Key::Enter);
    assert_eq!(picks(&mut bench), [next]);
    assert_eq!(whole(&shared, &mut bench, full - 1), view);

    let row = row_of(&bench, sheet(250_000));
    bench.wheel(row, [0.0, 40.0 * ROW]);
    let view = whole(&shared, &mut bench, full - 1);
    assert!(view.end < 250_000, "{view:?}");
    change(&shared, &mut bench, |_| {});
    assert_eq!(whole(&shared, &mut bench, full - 1), view, "the same pair");
    change(&shared, &mut bench, |plan| {
        plan.show = show(view.start + 3, 2)
    });
    assert_eq!(whole(&shared, &mut bench, full - 1), view, "whole in view");
    change(&shared, &mut bench, |plan| plan.show = show(9_000_000, 3));
    assert_eq!(whole(&shared, &mut bench, full - 1).end, 500_000);

    // To the top: a row far away, one whole in view, one near the end with the pointer over
    // the drawer, and once for each request.
    let top = |row: u32, request: u32| {
        let place = Some(wire::RowPlace::Top);
        Some(wire::ShowRow {
            row,
            request,
            place,
        })
    };
    for (row, request) in [(100_000, 11), (100_003, 12)] {
        change(&shared, &mut bench, |plan| plan.show = top(row, request));
        let view = whole(&shared, &mut bench, full - 1);
        assert_eq!(view.start, row);
        // Its first pixels are in view, and the last of the row above are not.
        bench.hover(row_of(&bench, sheet(row)).at([0.5, 0.05]));
        let above = row_of(&bench, sheet(row - 1)).at([0.5, 0.95]);
        assert!(catch_unwind(AssertUnwindSafe(|| bench.hover(above))).is_err());
        bench.ran();
    }
    bench.wheel(row_of(&bench, sheet(100_005)), [0.0, -3.0 * ROW]);
    let view = whole(&shared, &mut bench, full - 1);
    assert_eq!(view.start, 100_006);
    change(&shared, &mut bench, |_| {});
    assert_eq!(whole(&shared, &mut bench, full - 1), view, "obeyed once");
    change(&shared, &mut bench, |plan| plan.show = top(499_998, 13));
    let end = whole(&shared, &mut bench, full).end;
    assert_eq!(end, 500_000, "no room under the end");

    change(&shared, &mut bench, |plan| fold(plan, false));
    change(&shared, &mut bench, |plan| {
        fold(plan, true);
        plan.show = show(300_000, 4);
    });
    in_middle(300_000, &whole(&shared, &mut bench, full - 1));

    change(&shared, &mut bench, |plan| fold(plan, false));
    drawer(&mut bench, false);
    fold(&mut shared.lock().unwrap(), true);
    drawer(&mut bench, true);
    in_middle(300_000, &whole(&shared, &mut bench, full - 1));

    change(&shared, &mut bench, |plan| {
        plan.list = "third";
        plan.show = show(200_000, 5);
    });
    in_middle(200_000, &whole(&shared, &mut bench, full - 1));
}

/// A list with keys, a tree or plain, beside the document `a.pdf` of `folder`, and how many of its rows
/// are in view.
fn keyed(folder: &Folder, plan: Plan) -> (Planned, Bench, usize) {
    let (shared, mut bench) = planned(Plan { keys: true, ..plan });
    bench.open(&folder.0.join("a.pdf"));
    let full = in_view(&shared, &mut bench).len();
    off(&mut bench);
    (shared, bench, full)
}

/// The pointer out of the drawer.
fn off(bench: &mut Bench) {
    bench.hover(bench.document());
    bench.ran();
}

fn top_of(bench: &Bench, of: Of) -> f64 {
    bench.place(row_of(bench, of))[1]
}

/// Adds 40 rows above `of`: it stands at its pixel, 40 rows further down the list, and nothing runs.
#[track_caller]
fn stands(shared: &Planned, bench: &mut Bench, of: Of) {
    let top = top_of(bench, of);
    let index = shared.lock().unwrap().index(of);
    bench.ran();
    for more in [40, 0] {
        change(shared, bench, |plan| plan.added += more);
        assert_eq!(top_of(bench, of), top, "{of:?}");
        assert_eq!(way(bench), [], "{of:?}");
    }
    assert_eq!(shared.lock().unwrap().index(of), index + 40);
}

/// rows added above a list with keys, by what the person has in hand.
#[test]
fn a_keyed_list_keeps_the_row_being_read() {
    let folder = Folder::new("keys");
    let flat = || Plan {
        flat: true,
        ..Plan::new(1_000)
    };
    let scroll = |bench: &mut Bench, from: Of, by: f64| {
        bench.wheel(row_of(bench, from), [0.0, -by]);
        off(bench);
    };

    // (a) In the middle, part of a row above the view.
    let (shared, mut bench, full) = keyed(&folder, flat());
    scroll(&mut bench, (0, 4), 250_000.0 * ROW + 7.0);
    let view = whole(&shared, &mut bench, full);
    off(&mut bench);
    let first = shared.lock().unwrap().at(view.start + 1);
    stands(&shared, &mut bench, first);

    // (b) At the very top nothing is read: the rows added come into view.
    let (shared, mut bench, _) = keyed(&folder, flat());
    let top = top_of(&bench, (0, 0));
    change(&shared, &mut bench, |plan| plan.added += 40);
    assert_eq!(top_of(&bench, (ADDED, 39)), top);
    let (shared, mut bench, _) = keyed(&folder, flat());
    scroll(&mut bench, (0, 4), 1.0);
    stands(&shared, &mut bench, (0, 1));

    // (c) There too with the pointer on a row, and once it has left.
    let (shared, mut bench, _) = keyed(&folder, flat());
    bench.hover(row_of(&bench, (0, 4)));
    stands(&shared, &mut bench, (0, 4));
    let top = top_of(&bench, (0, 4));
    bench.hover(bench.document());
    assert_eq!(way(&mut bench), [("plan.leave".to_string(), (0, 4))]);
    bench.settle();
    assert_eq!(top_of(&bench, (0, 4)), top);

    // (d) With the focus on a row in view, and on one far out of it.
    let (shared, mut bench, _) = keyed(&folder, flat());
    onto(&mut bench, (0, 2), (0, 3));
    off(&mut bench);
    stands(&shared, &mut bench, (0, 3));
    bench.key(Key::Enter);
    assert_eq!(picks(&mut bench), [(0, 3)]);
    scroll(&mut bench, (0, 3), 100.0 * ROW);
    let far = (0, 105);
    stands(&shared, &mut bench, far);
    bench.key(Key::Enter);
    assert_eq!(picks(&mut bench), [(0, 3)]);

    // (e) A button over the list, under the pointer, with a line more above it.
    let (shared, mut bench, _) = keyed(
        &folder,
        Plan {
            button: true,
            ..flat()
        },
    );
    scroll(&mut bench, (0, 4), 5.0);
    let top = top_of(&bench, BUTTON);
    bench.hover(row_of(&bench, BUTTON));
    change(&shared, &mut bench, |plan| {
        plan.lines += 1;
        plan.added += 40;
    });
    assert_eq!(top_of(&bench, BUTTON), top);

    // (f) A triangle held: all moves once it is let go.
    let (shared, mut bench, _) = keyed(&folder, Plan::new(1_000));
    let triangle = one(&bench.find("plan.fold", &json!({ "sheet": 0 })));
    let tops = |bench: &Bench| [(0, 0), (0, 5)].map(|of| top_of(bench, of));
    let before = tops(&bench);
    bench.hold(triangle, Button::Primary, Mods::NONE);
    change(&shared, &mut bench, |plan| plan.added += 40);
    assert_eq!(tops(&bench), before);
    assert_eq!(bench.find("plan.pick", &is((ADDED, 0))), []);
    bench.let_go(triangle, Button::Primary, Mods::NONE);
    assert_eq!(shared.lock().unwrap().turned, BTreeSet::from([0]));
    assert_eq!(top_of(&bench, (0, 0)), before[0]);
    row_of(&bench, (ADDED, 0));

    // (g) A row asked for in the same answer is stronger.
    let (shared, mut bench, full) = keyed(&folder, flat());
    change(&shared, &mut bench, |plan| {
        plan.added += 40;
        plan.show = Some(wire::ShowRow {
            row: 100_000,
            request: 1,
            place: Some(wire::RowPlace::Top),
        });
    });
    assert_eq!(whole(&shared, &mut bench, full).start, 100_000);

    // (h) A tree whose parts name their sheet's row.
    let (shared, mut bench, _) = keyed(
        &folder,
        Plan {
            parents: true,
            ..Plan::new(1_000)
        },
    );
    onto(&mut bench, (0, 4), (0, 5));
    bench.hover(row_of(&bench, (0, 5)));
    stands(&shared, &mut bench, (0, 5));
    bench.key(Key::Left);
    bench.key(Key::Enter);
    assert_eq!(picks(&mut bench), [(0, 0)]);

    // (i) The keys are of one document: another tab, and another file in the same one.
    for tab in [true, false] {
        let (shared, mut bench, full) = keyed(&folder, flat());
        scroll(&mut bench, (0, 4), 100.0 * ROW);
        let view = whole(&shared, &mut bench, full);
        off(&mut bench);
        let other = folder.0.join("c.pdf");
        if tab {
            let of = bench.window().0;
            shared.lock().unwrap().of = Some(of);
            bench.open_tab(&other);
        } else {
            shared.lock().unwrap().opened = 40;
            bench.open(&other);
        }
        assert_eq!(shared.lock().unwrap().added, 40, "tab: {tab}");
        for _ in 0..2 {
            // The row of tabs takes the last row's place.
            let now = whole(&shared, &mut bench, full);
            assert_eq!(now.start, view.start, "tab: {tab}");
            assert_eq!(view.end - now.end, u32::from(tab), "tab: {tab}");
            off(&mut bench);
        }
    }
}

/// The rows picked since the last question.
fn picks(bench: &mut Bench) -> Vec<Of> {
    let ran = way(bench).into_iter().filter(|(id, _)| id == "plan.pick");
    ran.map(|(_, of)| of).collect()
}

/// rows that are late come when the module's job has brought them, with no event of the
/// person; a late one takes the focus and hands it to the row that comes in its place. The list is
/// the drawer's whole content, which is not made anew when rows come.
#[test]
fn late_rows_come_by_themselves() {
    let (shared, mut bench) = planned(Plan {
        lines: 0,
        flat: true,
        late: Some(0),
        ..Plan::new(1_000)
    });
    assert_eq!(bench.find("plan.pick", &is((0, 0))), []);
    let brings = |bench: &mut Bench, before: u32| {
        shared.lock().unwrap().brings = Some(before);
        bench.settle();
    };
    brings(&mut bench, 6);
    assert_eq!(bench.find("plan.pick", &is((0, 6))), []);

    // On from the last of them to a late one, which runs nothing.
    onto(&mut bench, (0, 4), (0, 5));
    bench.key(Key::Down);
    bench.key(Key::Enter);
    assert_eq!(picks(&mut bench), []);
    let upper = row_of(&bench, (0, 5));

    // Its place out of view, the pointer over another late one, 12 rows on.
    bench.wheel(upper, [0.0, -12.0 * ROW]);
    bench.ran();
    brings(&mut bench, u32::MAX);
    let enter = "plan.enter".to_string();
    assert_eq!(way(&mut bench), [(enter, (0, 17))]);
    let view = in_view(&shared, &mut bench);
    assert!(!view.contains(&6) && view.contains(&17), "{view:?}");
    bench.key(Key::Enter);
    assert_eq!(picks(&mut bench), [(0, 6)]);
}

/// Keys that light at most the row they bring the focus to and move no row under the pointer,
/// then Enter: the row picked.
#[track_caller]
fn picked_by(bench: &mut Bench, keys: &[Key]) -> Vec<Of> {
    for key in keys {
        bench.key(*key);
    }
    let lit = way(bench);
    bench.key(Key::Enter);
    let picked = picks(bench);
    let own = |(run, of): &(String, Of)| run == "plan.enter" && picked.contains(of);
    assert!(
        lit.iter().all(own),
        "{keys:?} run {lit:?}, {picked:?} picked"
    );
    picked
}

/// The focus on the row of a part: a click selects it, so that it is the list's stop, and Tab comes to it
/// from the part above, whose right click runs nothing.
#[track_caller]
fn onto(bench: &mut Bench, above: Of, of: Of) {
    bench.click(row_of(bench, of));
    bench.click_by(row_of(bench, above), Button::Secondary, Mods::NONE);
    bench.key(Key::Tab);
    way(bench);
    assert_eq!(picked_by(bench, &[]), [of], "the stop");
}

/// the arrows in a long tree step by the rows' own places: from a row out of view to the
/// one under it, onto a late one and past it, with one stop of Tab in the list.
#[test]
fn the_keys_of_a_long_tree() {
    let (shared, mut bench) = planned(Plan::new(1_000));
    onto(&mut bench, (0, 2), (0, 3));
    let row = row_of(&bench, (0, 3));
    bench.wheel(row, [0.0, -100.0 * ROW]);
    way(&mut bench);
    assert!(!in_view(&shared, &mut bench).contains(&3));
    bench.key(Key::Down);
    way(&mut bench);
    assert_eq!(picked_by(&mut bench, &[]), [(0, 4)]);
    assert!(
        in_view(&shared, &mut bench).contains(&4),
        "it comes into view"
    );

    // Onto a late row and past it. The rows are asked again at the change.
    let (_, mut bench) = planned(Plan {
        late: Some(5),
        ..Plan::new(1_000)
    });
    onto(&mut bench, (0, 3), (0, 4));
    // The pointer on a row: were the drawer to scroll, it would come onto another.
    bench.hover(row_of(&bench, (0, 2)));
    way(&mut bench);
    assert_eq!(picked_by(&mut bench, &[Key::Down]), [], "a late row");
    assert_eq!(picked_by(&mut bench, &[Key::Left]), []);
    assert_eq!(
        picked_by(&mut bench, &[Key::Down, Key::Up, Key::Up]),
        [(0, 4)]
    );
    bench.key(Key::Down);
    bench.key(Key::Tab);
    let out = ("plan.leave".to_string(), (0, 4));
    assert_eq!(way(&mut bench), [out], "the light goes with the focus");
    assert_eq!(picked_by(&mut bench, &[]), [], "on no row");
    bench.key(Key::Up);
    // Tab went on to a control: an arrow it lets by moves no page.
    assert_eq!(way(&mut bench), [], "no row takes it, nor the page");
}



#[test]
fn the_parent_far_above_in_a_long_tree() {
    for (parents, own, to) in [
        (true, (0, 400), (0, 0)),
        (false, (0, 400), (0, 400)),
        (true, (1, 400), (1, 400)),
    ] {
        let (shared, mut bench) = planned(Plan {
            parents,
            ..Plan::new(1_000)
        });
        let index = shared.lock().unwrap().index(own);
        change(&shared, &mut bench, |plan| {
            plan.show = Some(wire::ShowRow {
                row: index,
                request: 1,
                place: None,
            });
        });
        onto(&mut bench, (own.0, own.1 - 1), own);
        bench.key(Key::Left);
        way(&mut bench);
        assert_eq!(picked_by(&mut bench, &[]), [to], "{own:?}");
        let to = shared.lock().unwrap().index(to);
        assert!(in_view(&shared, &mut bench).contains(&to), "{own:?}");
    }
}



#[test]
fn a_sheet_that_runs_nothing_keeps_the_focus_by_its_own_key() {
    let (shared, mut bench) = planned(Plan {
        mute: true,
        parts: 3,
        ..Plan::new(1_000)
    });
    onto(&mut bench, (0, 3), (1, 1));
    bench.key(Key::Left);
    let folds = |bench: &mut Bench| {
        let folds = way(bench).into_iter().filter(|(id, _)| id == "plan.fold");
        folds.map(|(_, (sheet, _))| sheet).collect::<Vec<_>>()
    };
    assert_eq!(folds(&mut bench), Vec::<u32>::new());
    bench.key(Key::Left);
    assert_eq!(folds(&mut bench), [1]);
    assert!(!shared.lock().unwrap().is_open(1));
    bench.key(Key::Right);
    assert_eq!(folds(&mut bench), [1], "still on it");
    bench.run("plan.fold", json!({ "sheet": 0 }));
    folds(&mut bench);
    bench.key(Key::Enter);
    assert_eq!(way(&mut bench), [], "no row has the focus");

    // Its own key changes nothing; then another hand closes the one above.
    let (shared, mut bench) = planned(Plan {
        mute: true,
        parts: 3,
        stuck: true,
        ..Plan::new(1_000)
    });
    onto(&mut bench, (0, 3), (1, 1));
    for _ in 0..2 {
        bench.key(Key::Left);
    }
    assert_eq!(folds(&mut bench), [1]);
    change(&shared, &mut bench, |plan| plan.stuck = false);
    bench.run("plan.fold", json!({ "sheet": 0 }));
    folds(&mut bench);
    bench.key(Key::Enter);
    assert_eq!(way(&mut bench), [], "nor a neighbor");
}

/// The document's area as pixels, with the place of the page on them: a rectangle of the page stands
/// where the page's corner and the ppi put it, the page whole in the window and larger than it.
#[test]
fn the_area_tells_where_the_page_stands() {
    let folder = Folder::new("area");
    let file = folder.0.join("red.pdf");
    // 60 points from the left of the page and 50 from its top, 30 wide and 20 high.
    let page = ("<< >>".to_string(), b"0 1 1 0 k 60 130 30 20 re f".to_vec());
    std::fs::write(&file, pages_pdf(300.0, 200.0, &[page])).expect("the PDF is written");
    let app = App::new(Identity::new("area-view", "Area", "1.0"));
    let mut bench = Bench::new(app, (900, 700), 2.0);
    bench.open(&file);
    let mut ppis = Vec::new();
    for zoom in ["opened", "near"] {
        if zoom == "near" {
            let view = bench.session().view(bench.window()).expect("a view");
            let on = |at| view.area_point(at).expect("a page");
            let ([left, top], [right, bottom]) = (on([50.0, 40.0]), on([110.0, 80.0]));
            let sides = json!({ "left": left, "top": top, "right": right, "bottom": bottom });
            bench.run("view.zoom.rect", sides);
        }
        let area = bench.surface();
        let [wide, high] = area.size.map(|side| side as usize);
        assert_eq!(area.rgb.len(), 3 * wide * high);
        let red = |at: &usize| {
            let pixel = &area.rgb[3 * at..][..3];
            pixel[0] > 150 && pixel[1] < 100 && pixel[2] < 100
        };
        let (mut x, mut y) = ([usize::MAX, 0], [usize::MAX, 0]);
        for at in (0..wide * high).filter(red) {
            let (column, row) = (at % wide, at / wide);
            x = [x[0].min(column), x[1].max(column + 1)];
            y = [y[0].min(row), y[1].max(row + 1)];
        }
        let points = |axis: usize, at: f64| area.corner[axis] + at * area.ppi / 72.0;
        let want = [
            points(0, 60.0),
            points(0, 90.0),
            points(1, 50.0),
            points(1, 70.0),
        ];
        for (found, want) in [x[0], x[1], y[0], y[1]].into_iter().zip(want) {
            let off = (found as f64 - want).abs();
            assert!(off <= 1.0, "{zoom}: a side at {found}, not {want}");
        }
        ppis.push(area.ppi);
    }
    assert!(ppis[1] > 2.0 * ppis[0], "two zooms: {ppis:?}");
}
