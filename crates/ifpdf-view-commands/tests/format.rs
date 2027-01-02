


use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_view_commands::jobs::{Job, Jobs};
use ifpdf_view_commands::timing::{Atlas, Event, Parts};
use ifpdf_view_commands::{
    Around, Attendant, Attending, Content, DrawState, Error, FrameState, GuestMaker, Language,
    Live, News, Opening, Origin, Overlay, PagePoint, PanelView, PictureOf, Pressure, Registrar,
    RunContext, Session, Sign, Text, TextKey, ToolView, Turn, ViewExtension, ViewKind, WindowId,
    Zoom, visible_sections,
};
use ifpdf_view_document::testing::{layers_pdf, marked_sheet_pdf, pages_pdf, separation};
use ifpdf_view_drawing::{
    Drawn, EngineRender, LayerChoice, LineWeight, Painted, PlatesRequest, ROUGH_K, Region, Render,
    Strokes, TILE_SIDE, Tile,
};
use ifpdf_view_extension as wire;
use ifpdf_view_extension::Draft;
use serde_json::json;

mod counting;
use counting::Trial;

mod sheet;
mod wrapped;
#[path = "../src/problem/zip_tests.rs"]
mod zip_tests;

/// A guest that reads one format by `read`, what it answers a request about it.
struct Reads {
    format: wire::FormatDecl,
    read: Read,
}

type Read = Box<
    dyn FnMut(&mut dyn wire::Reach, &wire::Request) -> Result<wire::Response, wire::Failure> + Send,
>;

impl wire::Guest for Reads {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            about: wire::About {
                id: "sample".to_string(),
                version: "1.0.0".to_string(),
                ..Default::default()
            },
            formats: vec![self.format.clone()],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        match &request {
            wire::Request::Describe { .. } | wire::Request::Draw { .. } => {
                (self.read)(reach, &request)
            }
            _ => Ok(wire::Response::Done),
        }
    }
}

/// View with a reader made by `make`, in a session of one window of 800 × 600 at 72 ppi a point,
/// and a folder of its own.
struct Bench {
    /// What its attendant heard of documents opened and closed.
    news: Arc<Mutex<Vec<News>>>,
    registrar: Registrar,
    session: Session,
    jobs: Jobs,
    window: WindowId,
    folder: std::path::PathBuf,
}

struct Hears(Arc<Mutex<Vec<News>>>);

impl Attendant for Hears {
    fn news(&mut self, _: &mut Attending<'_>, news: News) {
        if matches!(news, News::Opened { .. } | News::Closed { .. }) {
            self.0.lock().unwrap().push(news);
        }
    }

    fn turn(&mut self, _: &mut Attending<'_>) -> Turn {
        Turn::default()
    }
}

impl Bench {
    fn new(name: &str, make: GuestMaker) -> Bench {
        Bench::of(name, Origin::BuiltIn, make)
    }

    /// With a module's extension, whose texts are its own: the toy that gives PDFs; and an attendant.
    fn wrapped(name: &str, switches: &Arc<wrapped::Switches>) -> Bench {
        Bench::of(name, Origin::Module, wrapped::maker(switches))
    }

    fn of(name: &str, origin: Origin, make: GuestMaker) -> Bench {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        registrar
            .guest_made(origin, make)
            .expect("the reader registers");
        let news: Arc<Mutex<Vec<News>>> = Arc::default();
        if origin == Origin::Module {
            (registrar.program_attendant("hears", Box::new(Hears(Arc::clone(&news)))))
                .expect("the attendant registers");
        }
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        registrar
            .give_points(&mut session)
            .expect("the points hold");
        // The tests run side by side, and each removes its folder: two of one name are two folders.
        static BENCHES: AtomicUsize = AtomicUsize::new(0);
        let (process, count) = (std::process::id(), BENCHES.fetch_add(1, Ordering::Relaxed));
        let folder =
            std::env::temp_dir().join(format!("ifpdf-view-format-{process}-{count}-{name}"));
        std::fs::create_dir_all(&folder).expect("a scratch folder");
        let mut bench = Bench {
            news,
            registrar,
            session,
            jobs: Jobs::new(2, None),
            window: WindowId(0),
            folder,
        };
        bench.window = bench.window();
        bench
    }

    fn window(&mut self) -> WindowId {
        let window = self.session.open_window();
        self.session.set_area(window, 800.0, 600.0, 1.0);
        window
    }

    fn run(&mut self, window: WindowId, id: &str, settings: serde_json::Value) {
        let mut cx = RunContext::new(&mut self.session, Some(window), &self.jobs);
        (self.registrar.registry().run_json(&mut cx, id, settings))
            .unwrap_or_else(|error| panic!("{id}: {error}"));
    }

    /// The document `window` shows.
    fn shown(&self, window: WindowId) -> Option<&ifpdf_view_document::Document> {
        let id = self.session.view(window)?.document()?;
        self.session.document(id)
    }

    /// What the section `id` says in `window`.
    fn section(&self, window: WindowId, id: &str) -> Content {
        let panel = self.registrar.find_panel(id).expect("the section");
        panel.content(&PanelView::new(&self.session, window))
    }

    /// Switches the extension under test.
    fn switch(&mut self, on: bool) {
        let settings = json!({ "id": "sample", "on": on });
        self.run(self.window, "app.extension", settings);
    }

    /// Writes `bytes` as the file `name` and opens it in `window`.
    fn open(&mut self, window: WindowId, name: &str, bytes: &[u8]) {
        let path = self.folder.join(name);
        std::fs::write(&path, bytes).expect("the file is written");
        let path = path.to_str().expect("a path").to_string();
        self.run(window, "file.open", json!({ "path": path }));
    }

    /// Polls until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&Session) -> bool) {
        let start = Instant::now();
        while !done(&self.session) {
            self.session.poll(&self.jobs);
            assert!(start.elapsed() < Duration::from_secs(60), "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Polls until nothing runs.
    fn settle(&mut self) {
        self.session.poll(&self.jobs);
        self.until("nothing runs", |session| !session.busy());
    }

    fn message(&self) -> Option<Error> {
        self.session.view(self.window)?.message().cloned()
    }

    /// The tiles the window holds of its page at the view's ppi, in the order of the grid.
    fn tiles(&self, window: WindowId) -> Vec<Arc<Tile>> {
        let view = self.session.view(window).expect("the window");
        assert_eq!(view.message(), None);
        let mut tiles: Vec<_> = (view.held_tiles().iter())
            .filter(|tile| tile.key.ppi == view.ppi() && tile.key.page == view.page())
            .cloned()
            .collect();
        tiles.sort_by_key(|tile| (tile.key.row, tile.key.column));
        assert!(!tiles.is_empty(), "the page is drawn");
        tiles
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// The rectangles of a page: the place of the ink in the file (0 Magenta, 1 Varnish), its tint, and
/// the left, top, right and bottom in points.
type Rects = &'static [(usize, u8, [u32; 4])];
const SIZE: [u32; 2] = [300, 280];
/// Two pages, the second of the spot ink alone. The first page's height is over a tile's.
const PAGES: [Rects; 2] = [
    &[
        (0, 102, [20, 30, 120, 90]),
        (0, 255, [200, 200, 290, 270]),
        (1, 153, [130, 40, 280, 180]),
    ],
    &[(1, 51, [10, 20, 100, 260])],
];

/// The sheet file of [`PAGES`], a sample a point.
fn sheet_file() -> Vec<u8> {
    let ink = |name: &str, cmyk| wire::SheetInk {
        name: name.to_string(),
        cmyk,
    };
    let page = |name: &str, inks: &[u32]| wire::Sheet {
        name: Some(name.to_string()),
        size: SIZE.map(f64::from),
        bleed: None,
        trim: None,
        inks: inks.to_vec(),
        anchor: [0.0; 2],
    };
    let sheets = wire::Sheets {
        pages: vec![page("Front", &[0, 1]), page("Back", &[1])],
        inks: vec![
            ink("Magenta", None),
            ink("Varnish", Some([0, 500, 1000, 0])),
        ],
        about: None,
    };
    let mut plates = Vec::new();
    for (page, rects) in sheets.pages.iter().zip(PAGES) {
        for ink in &page.inks {
            let mut plate = vec![0u8; (SIZE[0] * SIZE[1]) as usize];
            for (_, tint, [left, top, right, bottom]) in
                rects.iter().filter(|(of, ..)| *of == *ink as usize)
            {
                for y in *top..*bottom {
                    let row = (y * SIZE[0]) as usize;
                    plate[row + *left as usize..row + *right as usize].fill(*tint);
                }
            }
            plates.push(plate);
        }
    }
    sheet::write(&sheets, &[SIZE; 2], &plates)
}

/// The PDF of [`PAGES`].
fn pdf_file() -> Vec<u8> {
    let spot = separation("Varnish", [0.0, 0.5, 1.0, 0.0]);
    let resources = format!("<< /ColorSpace << /CS0 {spot} >> >>");
    let pages: Vec<(String, Vec<u8>)> = (PAGES.iter())
        .map(|rects| {
            let mut content = String::new();
            for (ink, tint, [left, top, right, bottom]) in *rects {
                let tint = f64::from(*tint) / 255.0;
                let paint = match ink {
                    0 => format!("0 {tint} 0 0 k"),
                    _ => format!("/CS0 cs {tint} scn"),
                };
                let (width, height) = (right - left, bottom - top);
                let y = SIZE[1] - bottom;
                content += &format!("{paint} {left} {y} {width} {height} re f\n");
            }
            (resources.clone(), content.into_bytes())
        })
        .collect();
    pages_pdf(SIZE[0] as f32, SIZE[1] as f32, &pages)
}

/// a sheet file and a PDF of the same rectangles show the same: the page's size, the ink list,
/// the tiles at 72 and 144 ppi but for a pixel at the rectangles' edges, the Inkspector's readings.
/// The sheet opened again takes its tiles from the cache: its reader draws nothing.
#[test]
fn a_sheet_and_a_pdf_of_the_same_page_show_the_same() {
    static DRAWS: AtomicUsize = AtomicUsize::new(0);
    let make: GuestMaker = Arc::new(|| {
        let mut reader = sheet::Reader::default();
        Box::new(Reads {
            format: sheet::declaration(),
            read: Box::new(move |reach, request| {
                if matches!(request, wire::Request::Draw { .. }) {
                    DRAWS.fetch_add(1, Ordering::SeqCst);
                }
                reader.answer(reach, request).expect("about a format")
            }),
        })
    });
    let mut bench = Bench::new("same", make);
    let (of_sheet, of_pdf) = (bench.window, bench.window());
    bench.open(of_sheet, "same.sheet", &sheet_file());
    bench.open(of_pdf, "same.pdf", &pdf_file());
    bench.settle();
    for page in [1usize, 2] {
        for ppi in [72u32, 144] {
            for window in [of_sheet, of_pdf] {
                bench.session.go_to_page(window, |_, _| page);
                bench
                    .session
                    .set_zoom(window, Zoom::Pixels(f64::from(ppi)), None);
            }
            bench.settle();
            let what = format!("page {page} at {ppi} ppi");
            let view = |window| bench.session.view(window).expect("the window");
            let (a, b) = (view(of_sheet), view(of_pdf));
            assert_eq!((a.page(), a.ppi(), a.pages()), (page, ppi, 2), "{what}");
            assert_eq!(a.page_size(), b.page_size(), "{what}");
            assert_eq!(a.page_boxes(), b.page_boxes(), "{what}");
            // the engine stands a page on the bottom row of its sheet, a format's file
            // on the top one.
            let sheet = |window| bench.session.sheet(window).expect("a page's sheet");
            assert_eq!(sheet(of_sheet).sides, sheet(of_pdf).sides, "{what}");
            assert_eq!(
                [of_sheet, of_pdf].map(|window| sheet(window).bottom),
                [false, true]
            );
            // The PDF's DeviceCMYK declares all four process inks, the sheet file Magenta alone.
            let ours = |name: &str| ["Magenta", "Varnish"].contains(&name);
            let inks = |view: &ifpdf_view_commands::View| {
                let list = view.inks().list().iter();
                format!(
                    "{:?}",
                    list.filter(|ink| ours(&ink.name)).collect::<Vec<_>>()
                )
            };
            assert_eq!(
                [a, b].map(|view| view.inks().list().len()),
                [2, 5],
                "{what}"
            );
            assert_eq!(inks(a), inks(b), "{what}");
            same_tiles(&bench.tiles(of_sheet), &bench.tiles(of_pdf), page, &what);
            for [x, y] in [
                [70.0, 60.0],
                [250.5, 230.5],
                [200.0, 100.0],
                [50.0, 30.0],
                [5.0, 5.0],
            ] {
                let at = PagePoint {
                    page,
                    x,
                    y: f64::from(SIZE[1]) - y,
                };
                let read = |window| bench.session.meter_at(window, at);
                assert!(matches!(read(of_pdf), Live::Ready(_)), "{what}");
                let read = |window| format!("{:?}", read(window));
                assert_eq!(read(of_sheet), read(of_pdf), "{what}, at {x}, {y}");
            }
        }
    }
    let drawn = DRAWS.load(Ordering::SeqCst);
    assert!(drawn > 0);
    bench.open(of_sheet, "again.sheet", &sheet_file());
    bench.settle();
    bench.session.go_to_page(of_sheet, |_, _| 2);
    bench.session.set_zoom(of_sheet, Zoom::Pixels(144.0), None);
    bench.settle();
    bench.tiles(of_sheet);
    assert_eq!(
        DRAWS.load(Ordering::SeqCst),
        drawn,
        "opened again, drawn again"
    );
}

/// a reader that says `turns` is told the angle, and by the formulas
/// of `Request::Draw` its page lies where the PDF of the same rectangles does. With one that does not
/// the command is not available and its page stays upright.
#[test]
fn a_reader_turns_its_page() {
    /// The page of `rects` by the crate's words alone: each pixel's middle, taken back to the page.
    fn drawn(rects: Rects, ink: u32, ppi: u32, region: [u32; 4], turn: f64) -> Vec<u8> {
        let (s, c) = turn.to_radians().sin_cos();
        let [w, h] = SIZE.map(f64::from);
        let (left, top) = ((h * s).max(0.0), (-w * s).max(0.0));
        let [x0, y0, x1, y1] = region;
        let sample = |x: u32, y: u32| {
            let [x, y] = [x, y].map(|v| (f64::from(v) + 0.5) * 72.0 / f64::from(ppi));
            let (x, y) = (x - left, y - top);
            let (x, y) = (x * c + y * s, y * c - x * s);
            let over = rects.iter().rev().find(|(of, _, [l, t, r, b])| {
                let [l, t, r, b] = [l, t, r, b].map(|v| f64::from(*v));
                *of == ink as usize && (l..r).contains(&x) && (t..b).contains(&y)
            });
            over.map_or(0, |(_, tint, _)| *tint)
        };
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .map(|(x, y)| sample(x, y))
            .collect()
    }

    let asked: Arc<Mutex<Vec<f64>>> = Arc::default();
    for (turns, degrees) in [(true, 10.0), (true, -30.0), (false, 10.0)] {
        let asked = Arc::clone(&asked);
        asked.lock().unwrap().clear();
        let make: GuestMaker = {
            let asked = Arc::clone(&asked);
            Arc::new(move || {
                let (mut reader, asked) = (sheet::Reader::default(), Arc::clone(&asked));
                Box::new(Reads {
                    format: wire::FormatDecl {
                        turns,
                        ..sheet::declaration()
                    },
                    read: Box::new(move |reach, request| {
                        let wire::Request::Draw {
                            page,
                            ppi,
                            region,
                            turn,
                            ..
                        } = request
                        else {
                            return reader.answer(reach, request).expect("about a format");
                        };
                        asked.lock().unwrap().push(*turn);
                        let inks: &[u32] = if *page == 1 { &[0, 1] } else { &[1] };
                        for ink in inks {
                            let plate = drawn(PAGES[page - 1], *ink, *ppi, *region, *turn);
                            reach.plate(*ink, plate)?;
                        }
                        Ok(wire::Response::Done)
                    }),
                })
            })
        };
        let mut bench = Bench::new("turned", make);
        let (of_sheet, of_pdf) = (bench.window, bench.window());
        bench.open(of_sheet, "turned.sheet", &sheet_file());
        bench.open(of_pdf, "turned.pdf", &pdf_file());
        bench.settle();
        let can = |bench: &Bench, window| bench.session.command_available(window, "view.turn.to");
        assert_eq!(
            [of_sheet, of_pdf].map(|window| can(&bench, window)),
            [turns, true]
        );
        for window in [of_sheet, of_pdf] {
            bench.session.set_zoom(window, Zoom::Pixels(72.0), None);
            bench.run(window, "view.turn.to", json!({ "degrees": degrees }));
        }
        bench.settle();
        let view = |window| bench.session.view(window).expect("the window");
        let asked = asked.lock().unwrap();
        if !turns {
            assert!(asked.iter().all(|turn| *turn == 0.0), "{asked:?}");
            assert_eq!(view(of_sheet).page_size(), Some(SIZE.map(f64::from)));
            continue;
        }
        assert!(asked.contains(&degrees), "{asked:?}");
        assert_eq!(view(of_sheet).page_size(), view(of_pdf).page_size());
        let (s, c) = degrees.to_radians().sin_cos();
        let [w, h] = SIZE.map(f64::from);
        let (a, b) = (bench.tiles(of_sheet), bench.tiles(of_pdf));
        assert_eq!(a.len(), b.len());
        let mut inked = 0;
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(a.region, b.region);
            for (one, other) in a.plates.iter().zip(&b.plates) {
                assert_eq!(one.name, other.name);
                for (at, (one_v, other_v)) in one.samples.iter().zip(&other.samples).enumerate() {
                    let at = at as u32;
                    let x = f64::from(a.region.x + at % a.region.width) + 0.5;
                    let y = f64::from(a.region.y + at / a.region.width) + 0.5;
                    inked += usize::from(*one_v > 0);
                    if one_v == other_v {
                        continue;
                    }
                    // The PDF's page stands up to a pixel lower, and its edges are smooth.
                    let (x, y) = (x - (h * s).max(0.0), y - (-w * s).max(0.0));
                    let at = [x * c + y * s, y * c - x * s];
                    let near = PAGES[0].iter().any(|(_, _, [l, t, r, b])| {
                        let off = |v: f64, edge: &u32| (v - f64::from(*edge)).abs() <= 2.0;
                        off(at[0], l) || off(at[0], r) || off(at[1], t) || off(at[1], b)
                    });
                    assert!(near, "{}: {one_v} and {other_v} at {at:?}", one.name);
                }
            }
        }
        assert!(inked > 10_000, "the rectangles are drawn: {inked}");
    }
}

/// The tiles' plates are the same, name, equivalent and samples, but within a pixel of an edge of
/// the page's rectangles.
fn same_tiles(a: &[Arc<Tile>], b: &[Arc<Tile>], page: usize, what: &str) {
    assert_eq!(a.len(), b.len(), "{what}");
    for (a, b) in a.iter().zip(b) {
        assert_eq!(a.region, b.region, "{what}");
        let names = |tile: &Tile| -> Vec<_> {
            (tile.plates.iter())
                .map(|plate| (plate.name.clone(), plate.equivalent))
                .collect()
        };
        assert_eq!(names(a), names(b), "{what}");
        let scale = a.key.ppi / 72;
        let at_edge = |x: u32, y: u32| {
            PAGES[page - 1]
                .iter()
                .any(|(_, _, [left, top, right, bottom])| {
                    let near = |v: u32, edge: &u32| v.abs_diff(edge * scale) <= 1;
                    near(x, left) || near(x, right) || near(y, top) || near(y, bottom)
                })
        };
        for (one, other) in a.plates.iter().zip(&b.plates) {
            assert_eq!(one.samples.len(), other.samples.len(), "{what}");
            for (at, (one_v, other_v)) in one.samples.iter().zip(&other.samples).enumerate() {
                let at = at as u32;
                let x = a.region.x + at % a.region.width;
                let y = a.region.y + at / a.region.width;
                assert!(
                    one_v == other_v || at_edge(x, y),
                    "{what}: {} at {x}, {y}: {one_v} and {other_v}",
                    one.name
                );
            }
        }
    }
}

/// What a hostile reader answers a `Describe` and a `Draw`, told the samples of a plate (none for a
/// `Describe`).
#[derive(Clone)]
struct Hostile {
    describe: Answer,
    draw: Answer,
}

type Answer =
    Arc<dyn Fn(&mut dyn wire::Reach, usize) -> Result<wire::Response, wire::Failure> + Send + Sync>;

fn answer(
    answer: impl Fn(&mut dyn wire::Reach, usize) -> Result<wire::Response, wire::Failure>
    + Send
    + Sync
    + 'static,
) -> Answer {
    Arc::new(answer)
}

/// Two inks, a page of 10 × 10 points of both.
fn small() -> wire::Sheets {
    let ink = |name: &str| wire::SheetInk {
        name: name.to_string(),
        cmyk: None,
    };
    wire::Sheets {
        pages: vec![wire::Sheet {
            name: None,
            size: [10.0; 2],
            bleed: None,
            trim: None,
            inks: vec![0, 1],
            anchor: [0.0; 2],
        }],
        inks: vec![ink("Black"), ink("White")],
        about: None,
    }
}

fn describes(sheets: wire::Sheets) -> Answer {
    answer(move |_, _| {
        Ok(wire::Response::Described(wire::Described::Pages(
            sheets.clone(),
        )))
    })
}

/// [`small`] changed by `change`.
fn changed(change: impl Fn(&mut wire::Sheets)) -> Answer {
    let mut sheets = small();
    change(&mut sheets);
    describes(sheets)
}

/// every answer over a limit or out of place, and a panic, fails the opening or the drawing
/// with its own reason and is never drawn; the file is asked nothing more until it is opened again,
/// and the extension goes on. A read outside the file is the reader's to answer for. A cancel ends
/// a draw and leaves the file whole.
#[test]
fn a_hostile_reader_breaks_its_file_alone() {
    let now: Arc<Mutex<Option<Hostile>>> = Arc::default();
    let draws = Arc::new(AtomicUsize::new(0));
    let make: GuestMaker = {
        let (now, draws) = (Arc::clone(&now), Arc::clone(&draws));
        Arc::new(move || {
            let hostile = now.lock().unwrap().clone();
            let draws = Arc::clone(&draws);
            Box::new(Reads {
                format: wire::FormatDecl {
                    id: "sample.hostile".to_string(),
                    name: "Hostile".to_string(),
                    extensions: vec!["hostile".to_string()],
                    starts: Vec::new(),
                    gives: wire::Gives::Pages,
                    turns: false,
                },
                read: Box::new(move |reach, request| {
                    let hostile = hostile.as_ref().expect("a reader made for a file");
                    match request {
                        wire::Request::Describe { .. } => (hostile.describe)(reach, 0),
                        wire::Request::Draw {
                            region: [left, top, right, bottom],
                            ..
                        } => {
                            draws.fetch_add(1, Ordering::SeqCst);
                            (hostile.draw)(reach, ((right - left) * (bottom - top)) as usize)
                        }
                        _ => unreachable!("only what is about a format"),
                    }
                }),
            })
        })
    };
    let mut bench = Bench::new("hostile", make);
    let w = bench.window;
    let good = answer(|reach, samples| {
        reach.plate(0, vec![0; samples])?;
        reach.plate(1, vec![255; samples])?;
        Ok(wire::Response::Done)
    });
    let long = "x".repeat(256);
    type Change = Box<dyn Fn(&mut wire::Sheets)>;
    let change = |change: fn(&mut wire::Sheets)| -> Change { Box::new(change) };
    let sheets: Vec<(&str, Change)> = vec![
        ("0 pages", change(|s| s.pages.clear())),
        (
            "10001 pages",
            change(|s| s.pages = vec![s.pages[0].clone(); 10_001]),
        ),
        ("0 inks", change(|s| s.inks.clear())),
        (
            "65 inks",
            change(|s| {
                let ink = |n| wire::SheetInk {
                    name: format!("Ink {n}"),
                    cmyk: None,
                };
                s.inks = (0..65).map(ink).collect();
            }),
        ),
        ("the ink 1 twice", change(|s| s.pages[0].inks = vec![1, 1])),
        (
            "the ink 2 twice, or no",
            change(|s| s.pages[0].inks = vec![2]),
        ),
        ("its size is [0.0", change(|s| s.pages[0].size[0] = 0.0)),
        ("its size is [0.009", change(|s| s.pages[0].size[0] = 0.009)),
        (
            "its size is [NaN",
            change(|s| s.pages[0].size[0] = f64::NAN),
        ),
        (
            "its size is [inf",
            change(|s| s.pages[0].size[0] = f64::INFINITY),
        ),
        (
            "its size is [200000.5",
            change(|s| s.pages[0].size[0] = 200_000.5),
        ),
        (
            "a box of [NaN",
            change(|s| s.pages[0].trim = Some([f64::NAN, 0.0, 1.0, 1.0])),
        ),
        (
            "a box of [5.0",
            change(|s| s.pages[0].bleed = Some([5.0, 0.0, 1.0, 1.0])),
        ),
        (
            "page 1: a name",
            change(|s| s.pages[0].name = Some("a\nb".to_string())),
        ),
        (
            "page 1: a name",
            change(|s| s.pages[0].name = Some("a\u{202e}b".to_string())),
        ),
        (
            "page 1: a name",
            Box::new({
                let long = long.clone();
                move |s| s.pages[0].name = Some(long.clone())
            }),
        ),
        ("the ink 0 has no name", change(|s| s.inks[0].name.clear())),
        (
            "the ink 0 has no name",
            change(|s| s.inks[0].name = "All".to_string()),
        ),
        (
            "the ink 1 has no name",
            change(|s| s.inks[1].name = "None".to_string()),
        ),
        (
            "the ink 1 has no name",
            Box::new(move |s| s.inks[1].name = long.clone()),
        ),
        (
            "two inks named “Black”",
            change(|s| s.inks[1].name = "Black".to_string()),
        ),
    ];
    let mut rows: Vec<(&str, Answer)> = (sheets.into_iter())
        .map(|(reason, of)| (reason, changed(of)))
        .collect();
    rows.extend([
        (
            "out of place to `describe`",
            answer(|_, _| Ok(wire::Response::Done)),
        ),
        (
            "the reader breaks",
            answer(|_, _| panic!("the reader breaks")),
        ),
        (
            "which the page has not",
            answer(|reach, _| {
                let _ = reach.plate(0, Vec::new());
                Ok(wire::Response::Described(wire::Described::Pages(small())))
            }),
        ),
    ]);
    for (reason, describe) in rows {
        *now.lock().unwrap() = Some(Hostile {
            describe,
            draw: Arc::clone(&good),
        });
        bench.open(w, "a.hostile", b"hostile");
        bench.settle();
        let error = bench
            .message()
            .unwrap_or_else(|| panic!("{reason}: it opened"));
        assert_eq!(error.code, "format.failed", "{reason}: {error}");
        assert!(
            error.get("reason").is_some_and(|r| r.contains(reason)),
            "{reason}: {error}"
        );
        assert_eq!(
            bench.session.view(w).and_then(|v| v.document()),
            None,
            "{reason}"
        );
    }
    assert_eq!(draws.load(Ordering::SeqCst), 0);

    // Reads outside the file are told to the reader, which goes on.
    let told: Arc<Mutex<Vec<bool>>> = Arc::default();
    let reads = {
        let told = Arc::clone(&told);
        answer(move |reach, _| {
            let tries = [
                (0, 0, 7),
                (0, 7, 0),
                (0, 0, 8),
                (0, 8, 0),
                (0, u64::MAX, 1),
                (1, 0, 1),
            ];
            let mut list: Vec<bool> = (tries.iter())
                .map(|(file, at, length)| reach.read(*file, *at, *length).is_ok())
                .collect();
            list.push(reach.ask(wire::Query::Unit).is_ok());
            *told.lock().unwrap() = list;
            Ok(wire::Response::Described(wire::Described::Pages(small())))
        })
    };
    let draw_rows: [(&str, Answer); 8] = [
        (
            "a plate is missing",
            answer(|reach, samples| {
                reach.plate(0, vec![0; samples])?;
                Ok(wire::Response::Done)
            }),
        ),
        (
            "a second plate of the ink 0",
            answer(|reach, samples| {
                // Its failure taken lightly: the call has ended all the same.
                let _ = reach.plate(0, vec![0; samples]);
                let _ = reach.plate(0, vec![0; samples]);
                let _ = reach.plate(1, vec![0; samples]);
                Ok(wire::Response::Done)
            }),
        ),
        (
            "a plate of the ink 7",
            answer(|reach, samples| {
                reach.plate(7, vec![0; samples])?;
                Ok(wire::Response::Done)
            }),
        ),
        (
            " samples of ",
            answer(|reach, samples| {
                reach.plate(0, vec![0; samples - 1])?;
                Ok(wire::Response::Done)
            }),
        ),
        (
            "out of place to `draw`",
            answer(|_, _| Ok(wire::Response::Checked(true))),
        ),
        (
            "the drawing breaks",
            answer(|_, _| panic!("the drawing breaks")),
        ),
        (
            "its own words",
            answer(|_, _| Err(wire::Failure::new("sample.wrong").arg("reason", "its own words"))),
        ),
        (
            "its first line its second",
            answer(|_, _| {
                let words = format!("its first line\r\n\u{1b}its second {}", "ю".repeat(1 << 20));
                Err(wire::Failure::new("sample.wrong").arg("reason", words))
            }),
        ),
    ];
    for (reason, draw) in draw_rows {
        *now.lock().unwrap() = Some(Hostile {
            describe: Arc::clone(&reads),
            draw,
        });
        bench.session.set_zoom(w, Zoom::Pixels(72.0), None);
        draws.store(0, Ordering::SeqCst);
        bench.open(w, "b.hostile", b"hostile");
        bench.settle();
        let refused = |bench: &Bench| {
            let view = bench.session.view(w).expect("the window");
            let DrawState::Refused(error) = view.state() else {
                panic!("{reason}: {:?}", view.state());
            };
            assert_eq!(error.code, "format.failed", "{reason}: {error}");
            let told = error.get("reason").unwrap_or_default();
            assert!(told.contains(reason), "{reason}: {error}");
            let fits = told.chars().count() <= 255 && !told.contains(char::is_control);
            assert!(fits, "{reason}: {} bytes", told.len());
        };
        refused(&bench);
        let asked = draws.load(Ordering::SeqCst);
        bench.session.set_zoom(w, Zoom::Pixels(144.0), None);
        bench.settle();
        refused(&bench);
        assert_eq!(draws.load(Ordering::SeqCst), asked, "{reason}: asked again");
    }
    let expected = [true, true, false, false, false, false, false];
    assert_eq!(
        *told.lock().unwrap(),
        expected,
        "the reads the reader was given"
    );

    // So is a read over a call's most bytes, of a file that has them.
    let most = 16 << 20;
    let given = Arc::clone(&told);
    *now.lock().unwrap() = Some(Hostile {
        describe: answer(move |reach, _| {
            *given.lock().unwrap() = [most, most + 1]
                .map(|length| reach.read(0, 0, length).is_ok())
                .to_vec();
            Ok(wire::Response::Described(wire::Described::Pages(small())))
        }),
        draw: Arc::clone(&good),
    });
    bench.open(w, "long.hostile", &vec![0; most as usize + 1]);
    bench.settle();
    assert_eq!(bench.message(), None);
    assert_eq!(*told.lock().unwrap(), [true, false], "a call's most bytes");

    // The canceled draw waits in its reach; the next one draws.
    static WAITS: AtomicUsize = AtomicUsize::new(0);
    *now.lock().unwrap() = Some(Hostile {
        describe: describes(small()),
        draw: answer(move |reach, samples| {
            if WAITS.fetch_add(1, Ordering::SeqCst) == 0 {
                loop {
                    reach.ask(wire::Query::Canceled)?;
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            good(reach, samples)
        }),
    });
    bench.session.set_zoom(w, Zoom::Pixels(72.0), None);
    bench.open(w, "c.hostile", b"hostile");
    bench.until("the reader draws", |_| WAITS.load(Ordering::SeqCst) > 0);
    bench.session.stop_drawing(w);
    bench.settle();
    assert_eq!(bench.message(), None, "a cancel is no failure");
    bench.session.set_zoom(w, Zoom::Fit, None);
    bench.session.set_zoom(w, Zoom::Pixels(72.0), None);
    bench.settle();
    let tiles = bench.tiles(w);
    let white = tiles[0].plate("White").expect("its ink");
    assert!(
        white.samples.iter().all(|v| *v == 255),
        "drawn after a cancel"
    );
}

/// The sample's reader in this process, what it is asked noted in `calls`; while `holds`, a draw waits in
/// its reach until the reach ends it.
fn counted(calls: &Arc<Mutex<Vec<String>>>, holds: &Arc<AtomicBool>) -> GuestMaker {
    let (calls, holds) = (Arc::clone(calls), Arc::clone(holds));
    Arc::new(move || {
        let (calls, holds) = (Arc::clone(&calls), Arc::clone(&holds));
        let mut reader = sheet::Reader::default();
        Box::new(Reads {
            format: sheet::declaration(),
            read: Box::new(move |reach, request| {
                calls.lock().unwrap().push(format!("{request:?}"));
                while matches!(request, wire::Request::Draw { .. }) && holds.load(Ordering::SeqCst)
                {
                    reach.read(0, 0, 1)?;
                    std::thread::sleep(Duration::from_millis(1));
                }
                reader.answer(reach, request).expect("about a format")
            }),
        })
    })
}

/// the extension switched off with its file open ends the draw at work and asks its reader
/// nothing more: what is drawn stays, a place that is not says the extension is off, and an opening
/// is refused so. On again, the same view draws.
#[test]
fn a_file_of_an_extension_switched_off_waits_for_it() {
    let (calls, holds): (Arc<Mutex<Vec<String>>>, _) = (Arc::default(), Arc::default());
    let mut bench = Bench::new("off", counted(&calls, &holds));
    let w = bench.window;
    let switch = |bench: &mut Bench, on: bool| {
        bench.run(w, "app.extension", json!({ "id": "sample", "on": on }));
    };
    let off = |bench: &Bench| {
        let state = bench.session.view(w).expect("the window").state().clone();
        matches!(state, DrawState::Refused(error) if error.code == "extension.off")
    };
    bench.open(w, "a.sheet", &sheet_file());
    bench.settle();
    let drawn = bench.tiles(w);

    switch(&mut bench, false);
    let before = calls.lock().unwrap().len();
    bench.settle();
    assert_eq!(bench.tiles(w), drawn, "what is drawn stays");
    bench.session.go_to_page(w, |_, _| 2);
    bench.settle();
    assert!(off(&bench), "a page that is not drawn");
    let other = bench.window();
    bench.open(other, "b.sheet", &sheet_file());
    bench.settle();
    let refused = bench.session.view(other).and_then(|view| view.message());
    assert_eq!(refused.map(|error| error.code), Some("extension.off"));
    assert_eq!(calls.lock().unwrap().len(), before, "asked while off");

    switch(&mut bench, true);
    bench.settle();
    assert!(!bench.tiles(w).is_empty(), "drawn again");

    holds.store(true, Ordering::SeqCst);
    let before = calls.lock().unwrap().len();
    bench.session.set_zoom(w, Zoom::Pixels(144.0), None);
    bench.until("the reader draws", |_| calls.lock().unwrap().len() > before);
    switch(&mut bench, false);
    bench.settle();
    assert!(off(&bench), "the draw at work ends");
    holds.store(false, Ordering::SeqCst);
    switch(&mut bench, true);
    bench.settle();
    bench.tiles(w);
}

/// a frame that failed because the extension that reads its file was off is read
/// to its end once it is on, with nothing asked again.
#[test]
fn a_frame_refused_while_the_extension_was_off_is_asked_anew() {
    let mut bench = Bench::new("anew", counted(&Arc::default(), &Arc::default()));
    let w = bench.window;
    let switch = |bench: &mut Bench, on: bool| {
        bench.run(w, "app.extension", json!({ "id": "sample", "on": on }));
        bench.settle();
    };
    let frame = |bench: &Bench| {
        let frame = bench.session.frame_held_by(w, "barcodes");
        frame.expect("a frame").state.clone()
    };
    bench.open(w, "a.sheet", &sheet_file());
    bench.settle();

    switch(&mut bench, false);
    let [right, top] = SIZE.map(|side| side / 2);
    let rect = json!({ "page": 1, "left": 0, "bottom": 0, "right": right, "top": top });
    bench.run(w, "barcodes.frame", rect);
    bench.settle();
    // Its other commands leave it as it is.
    bench.run(w, "barcodes.list", json!({}));
    bench.settle();
    let held = frame(&bench);
    assert!(
        matches!(&held, FrameState::Failed(error) if error.code == "extension.off"),
        "{held:?}"
    );

    switch(&mut bench, true);
    let held = frame(&bench);
    assert!(matches!(held, FrameState::Read), "{held:?}");
}

/// The message that an extension is off goes from every window as that extension goes on, whatever
/// the window shows: here the Tape Measure, refused to be taken, in a window with a file of
/// another extension and in an empty one. Another extension's switch leaves it.
#[test]
fn a_message_that_an_extension_is_off_goes_as_it_goes_on() {
    const TAPE: &str = "view.tape";
    let mut bench = Bench::new("message", counted(&Arc::default(), &Arc::default()));
    let (w, empty) = (bench.window, bench.window());
    let switch = |bench: &mut Bench, id: &str, on: bool| {
        bench.run(w, "app.extension", json!({ "id": id, "on": on }));
        bench.settle();
    };
    bench.open(w, "a.sheet", &sheet_file());
    bench.settle();
    switch(&mut bench, TAPE, false);
    let mut cx = RunContext::new(&mut bench.session, Some(w), &bench.jobs);
    let pick = json!({ "id": TAPE });
    let refused = (bench.registrar.registry()).run_json(&mut cx, "tool.pick", pick);
    let refused = refused.expect_err("the Tape Measure is off");
    assert_eq!(
        (refused.code, refused.get("id")),
        ("extension.off", Some(TAPE))
    );
    let messages = |bench: &Bench| {
        [w, empty].map(|window| {
            bench
                .session
                .view(window)
                .and_then(|view| view.message().cloned())
        })
    };
    // As the window shows a command's refusal.
    for window in [w, empty] {
        bench.session.refuse(window, refused.clone());
    }
    for on in [false, true] {
        switch(&mut bench, "sample", on);
        assert_eq!(
            messages(&bench),
            [Some(refused.clone()), Some(refused.clone())]
        );
    }
    switch(&mut bench, TAPE, true);
    assert_eq!(messages(&bench), [None, None]);
}



#[test]
fn a_piece_refused_and_taken_late_is_asked_anew() {
    let [right, top] = SIZE.map(|side| side / 2);
    let rect = json!({ "page": 1, "left": 0, "bottom": 0, "right": right, "top": top });
    let (calls, holds): (Arc<Mutex<Vec<String>>>, Arc<AtomicBool>) = Default::default();
    let mut bench = Bench::new("late", counted(&calls, &holds));
    let w = bench.window;
    bench.open(w, "a.sheet", &sheet_file());
    bench.settle();
    calls.lock().unwrap().clear();
    holds.store(true, Ordering::SeqCst);
    bench.run(w, "barcodes.frame", rect);
    bench.until("the piece is drawn", |_| {
        (calls.lock().unwrap().iter()).any(|call| call.starts_with("Draw"))
    });
    // Its job ends off, and nothing takes its result till the extension is on.
    bench.run(w, "app.extension", json!({ "id": "sample", "on": false }));
    std::thread::sleep(Duration::from_millis(100));
    holds.store(false, Ordering::SeqCst);
    bench.run(w, "app.extension", json!({ "id": "sample", "on": true }));
    bench.settle();
    let frame = bench.session.frame_held_by(w, "barcodes").expect("a frame");
    assert!(matches!(frame.state, FrameState::Read), "{:?}", frame.state);
}

/// a pass refused because the extension that reads its file
/// is off, or a block of it that ends then and is taken once it is on, is asked anew, and the page
/// comes to its end with nothing asked again.
#[test]
fn a_pass_refused_or_taken_late_is_asked_anew() {
    for late in [false, true] {
        let (calls, holds): (Arc<Mutex<Vec<String>>>, Arc<AtomicBool>) = Default::default();
        let mut bench = Bench::new("pass", counted(&calls, &holds));
        let trial = Trial::open("shop.tiles", "tiles");
        (bench.registrar.guest_module(Arc::new(trial.maker()))).expect("the module registers");
        (bench.registrar.give_points(&mut bench.session)).expect("the points hold");
        let w = bench.window;
        let switch = |bench: &mut Bench, on: bool| {
            bench.run(w, "app.extension", json!({ "id": "sample", "on": on }));
        };
        bench.open(w, "a.sheet", &sheet_file());
        bench.settle();
        if late {
            calls.lock().unwrap().clear();
            holds.store(true, Ordering::SeqCst);
            bench.run(w, "tiles.read", json!({}));
            bench.until("the block is drawn", |_| {
                (calls.lock().unwrap().iter()).any(|call| call.starts_with("Draw"))
            });
            // Its job ends off, and nothing takes its result till the extension is on.
            switch(&mut bench, false);
            std::thread::sleep(Duration::from_millis(100));
            holds.store(false, Ordering::SeqCst);
        } else {
            switch(&mut bench, false);
            bench.settle();
            bench.run(w, "tiles.read", json!({}));
            bench.settle();
            assert_eq!(trial.passes[0].taken(), [], "refused");
        }
        switch(&mut bench, true);
        bench.settle();
        let told = trial.passes[0].told();
        let page = told.pages.values().next().expect("the page searched");
        let blocks = page.raster.0.div_ceil(1024) * page.raster.1.div_ceil(1024);
        assert_eq!(
            page.blocks.len(),
            blocks as usize,
            "late {late}: to its end"
        );
    }
}

/// what a reader does not give is empty or grayed, never an error. Layers and Fonts read as of a
/// PDF with none; Document names the format and the page, and what a PDF alone has is not in the
/// format; smoothing and outlines have nothing to act on, a mode kept from a PDF shows the file as
/// Preview does, and each tile is drawn once.
#[test]
fn what_a_reader_does_not_give_is_gray() {
    let calls = Arc::default();
    let mut bench = Bench::new("gray", counted(&calls, &Arc::default()));
    let (of_sheet, of_pdf) = (bench.window, bench.window());
    let outlined = bench.window();
    bench.open(outlined, "kept.pdf", &pdf_file());
    bench.settle();
    bench.run(outlined, "view.wireframe", json!({ "on": true }));
    bench.settle();
    bench.open(of_sheet, "a.sheet", &sheet_file());
    bench.settle();
    // A part of the page, whose first picture is a rough one of a PDF alone.
    let near = bench.window();
    bench.open(near, "near.sheet", &sheet_file());
    bench.settle();
    bench.session.set_zoom(near, Zoom::Pixels(720.0), None);
    bench.session.poll(&bench.jobs);
    bench.until("the part is drawn", |session| {
        let held = session.view(near).expect("the window").held_tiles();
        assert!(held.iter().all(|tile| tile.key.k != ROUGH_K));
        !session.busy()
    });
    let mut asked = calls.lock().unwrap().clone();
    asked.retain(|request| request.starts_with("Draw"));
    asked.sort();
    assert!(
        !asked.is_empty() && asked.windows(2).all(|two| two[0] != two[1]),
        "{asked:?}"
    );
    for (window, name, bytes) in [
        (of_pdf, "a.pdf", pdf_file()),
        (outlined, "kept.sheet", sheet_file()),
    ] {
        bench.open(window, name, &bytes);
    }
    bench.settle();
    for window in [of_sheet, of_pdf] {
        let all = 0..u32::MAX;
        let near = ifpdf_view_commands::RowsNear {
            panel: "view.objects".to_string(),
            id: "tree".to_string(),
            ranges: vec![all],
        };
        bench.session.set_rows_near(window, near);
    }
    let session = &bench.session;
    let content = |window, panel| {
        let panel = bench.registrar.find_panel(panel).expect("the section");
        format!("{:?}", panel.content(&PanelView::new(session, window)))
    };
    for panel in ["view.objects", "view.fonts"] {
        assert_eq!(content(of_sheet, panel), content(of_pdf, panel), "{panel}");
    }
    let document = content(of_sheet, "view.document");
    assert!(
        document.contains("\"Sample sheet\"") && document.contains("\"Front\""),
        "{document}"
    );
    assert_eq!(
        document.matches("info-not-in-format").count(),
        5,
        "{document}"
    );
    assert!(!content(of_pdf, "view.document").contains("info-not-in-format"));
    for id in ["view.smoothing", "view.smoothing.set", "view.wireframe"] {
        assert!(!session.command_available(of_sheet, id), "{id}");
        assert!(session.command_available(of_pdf, id), "{id}");
    }
    let view = |window| session.view(window).expect("the window");
    for window in [of_sheet, outlined] {
        assert!(view(window).smoothing().on);
        bench.tiles(window);
    }
    let shown = |window| view(window).shown().expect("a picture").rgba.clone();
    assert!(shown(outlined) == shown(of_sheet), "a mode kept from a PDF");
    assert_eq!(
        session.mode_options(outlined),
        [],
        "no options of a mode with nothing to outline"
    );
}

/// a page of a format's file stands on the top row of its raster, in its copies too. Of
/// the 150 rows of a page of 150.4 pt with a trim box from 10.7 to 110.7 pt from the top, row 11 is
/// the first wholly in the box, all Magenta, and row 109 the last, all Varnish. The middle of row 10
/// is over the box: the picture has the end of the copy above there. The Ink Meter reads row 11 at
/// 11.2 pt.
#[test]
fn a_formats_page_repeats_by_its_own_rows() {
    let size = [100u32, 150];
    let sheets = wire::Sheets {
        pages: vec![wire::Sheet {
            name: None,
            size: [100.0, 150.4],
            bleed: None,
            trim: Some([0.0, 10.7, 100.0, 110.7]),
            inks: vec![0, 1],
            anchor: [0.0; 2],
        }],
        inks: vec![
            wire::SheetInk {
                name: "Magenta".to_string(),
                cmyk: None,
            },
            wire::SheetInk {
                name: "Varnish".to_string(),
                cmyk: Some([0, 500, 1000, 0]),
            },
        ],
        about: None,
    };
    let plates = [11, 109].map(|row| {
        let mut plate = vec![0u8; (size[0] * size[1]) as usize];
        plate[row * size[0] as usize..][..size[0] as usize].fill(255);
        plate
    });
    let make = counted(&Arc::default(), &Arc::default());
    let mut bench = Bench::new("own-rows", make);
    let w = bench.window;
    bench.open(w, "rows.sheet", &sheet::write(&sheets, &[size], &plates));
    bench.settle();
    bench.run(w, "repeat.on", json!({}));
    (bench.session).set_zoom(w, Zoom::Pixels(72.0), None);
    bench.settle();
    let sheet = bench.session.sheet(w).expect("the page's sheet");
    assert_eq!((sheet.sides, sheet.bottom), ((100, 150), false));

    let view = bench.session.view(w).expect("the window");
    let image = view.shown().expect("a picture");
    assert_eq!(image.ppi, 72);
    let color = |row: i64| {
        let [left, top] = image.corner;
        let x = (50 - left - i64::from(image.region.x)) as usize;
        let y = (row - top - i64::from(image.region.y)) as usize;
        let at = (y * image.region.width as usize + x) * 4;
        <[u8; 3]>::try_from(&image.rgba[at..at + 3]).expect("a pixel")
    };
    let (magenta, varnish, paper) = (color(11), color(109), color(60));
    assert!(magenta != varnish && ![magenta, varnish].contains(&paper));
    assert_eq!(color(10), varnish, "the end of the copy above");

    let at = PagePoint {
        page: 1,
        x: 50.0,
        y: 150.4 - 11.2,
    };
    let Live::Ready(reading) = bench.session.meter_at(w, at) else {
        panic!("the tiles are held");
    };
    let of = |ink: &str| reading.sums.get(ink).copied().unwrap_or_default();
    assert_eq!([of("Magenta"), of("Varnish")], [255, 0]);
}

/// a spot ink to which the file gives no color is not in the picture, and Messages
/// names it under "Not Drawn", in both languages; with a color chosen for it, or shown alone in
/// black, the picture has it and nothing is said.
#[test]
fn an_ink_without_a_color_is_named_as_not_drawn() {
    // The file of `sheet_file`, its Varnish without a color.
    let of = |cmyk| {
        let ink = |name: &str, cmyk| wire::SheetInk {
            name: name.to_string(),
            cmyk,
        };
        let sheets = wire::Sheets {
            pages: vec![wire::Sheet {
                name: None,
                size: [40.0; 2],
                bleed: None,
                trim: None,
                inks: vec![0, 1],
                anchor: [0.0; 2],
            }],
            inks: vec![ink("Magenta", None), ink("Varnish", cmyk)],
            about: None,
        };
        let plates = [vec![0; 1600], vec![255; 1600]];
        sheet::write(&sheets, &[[40; 2]], &plates)
    };
    let mut bench = Bench::new("colorless", counted(&Arc::default(), &Arc::default()));
    let (w, given) = (bench.window, bench.window());
    bench.open(w, "none.sheet", &of(None));
    bench.open(given, "given.sheet", &of(Some([0, 500, 1000, 0])));
    bench.settle();
    let messages = |bench: &Bench, window| {
        let panel = bench.registrar.find_panel("view.messages");
        let Content::List(items) =
            (panel.expect("Messages")).content(&PanelView::new(&bench.session, window))
        else {
            panic!("a list");
        };
        // What the rows under the heading say, by language.
        ["en", "ru"].map(|tag| {
            let say = |text: &Text| match text {
                Text::Message { key, args } => {
                    (bench.registrar.text_tables()).get(&Language::new(tag), key, args)
                }
                Text::Key(key) => bench
                    .registrar
                    .text_tables()
                    .get(&Language::new(tag), key, &[]),
                _ => None,
            };
            // What a row says, then the note right under it; a note under no row is not a row's.
            let mut row_before = false;
            let said = items.iter().map(Content::told).flat_map(|item| {
                let under = std::mem::replace(&mut row_before, matches!(item, Content::Row { .. }));
                match item {
                    Content::Row { items, .. } => (items.iter())
                        .filter_map(|item| match item {
                            Content::Label(text) => say(text),
                            _ => None,
                        })
                        .collect(),
                    Content::Note(text) if under => say(text).into_iter().collect(),
                    _ => Vec::new(),
                }
            });
            said.collect::<Vec<String>>()
        })
    };
    let picture = |bench: &Bench, window| {
        let view = bench.session.view(window).expect("the window");
        view.shown().expect("a picture").rgba.clone()
    };
    let [english, russian] = messages(&bench, w);
    assert!(
        english[0] == "Ink “Varnish”" && english[1].contains("no color"),
        "{english:?}"
    );
    assert!(
        russian[0] == "Краска «Varnish»" && russian[1].contains("цвет"),
        "{russian:?}"
    );
    assert!(bench.session.omitted_status(w).is_some());
    assert!(messages(&bench, given).concat().is_empty());
    let without = picture(&bench, w);
    assert!(without != picture(&bench, given), "the varnish is seen");

    bench.run(
        w,
        "ink.color.rgb",
        json!({ "ink": "Varnish", "r": 0, "g": 0, "b": 255 }),
    );
    bench.settle();
    assert!(without != picture(&bench, w), "drawn in the color chosen");
    assert!(messages(&bench, w).concat().is_empty());

    bench.run(w, "ink.color.reset", json!({ "ink": "Varnish" }));
    bench.settle();
    assert_eq!(messages(&bench, w)[0].len(), 2);
    bench.run(w, "ink.black", json!({ "on": true }));
    bench.run(w, "ink.alone", json!({ "ink": "Varnish" }));
    bench.settle();
    assert!(without != picture(&bench, w), "alone, in black");
    assert!(messages(&bench, w).concat().is_empty());
}

/// A guest counted as it goes.
struct Alive(Box<dyn wire::Guest>, Arc<AtomicUsize>);

impl Drop for Alive {
    fn drop(&mut self) {
        self.1.fetch_add(1, Ordering::SeqCst);
    }
}

impl wire::Guest for Alive {
    fn declare(&self) -> wire::Declaration {
        self.0.declare()
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        self.0.handle(reach, request)
    }
}

/// an instance that drew a file stays for what is asked soon after, another page
/// among it, and is let go once nothing has asked for a time, for which the window wakes, or at
/// once when the memory runs short; the file draws on.
#[test]
fn a_reader_at_rest_is_let_go_in_time() {
    let bench = |name: &str| {
        let (made, gone) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let make: GuestMaker = {
            let make = counted(&Arc::default(), &Arc::default());
            let (made, gone) = (Arc::clone(&made), Arc::clone(&gone));
            Arc::new(move || {
                made.fetch_add(1, Ordering::SeqCst);
                Box::new(Alive(make(), Arc::clone(&gone)))
            })
        };
        let mut bench = Bench::new(name, make);
        bench.session.set_around(Around::Off);
        bench.session.set_map(false);
        let of = |count: &AtomicUsize| count.load(Ordering::SeqCst);
        // The guest registered is no instance of a file.
        (bench, move || (of(&made) - 1, of(&gone)))
    };
    let (mut kept, counts) = bench("kept");
    let w = kept.window;
    kept.open(w, "a.sheet", &sheet_file());
    kept.settle();
    for page in [2, 1] {
        kept.session.go_to_page(w, |_, _| page);
        kept.session
            .set_zoom(w, Zoom::Scale(3.0 + page as f64), None);
        kept.settle();
        assert!(!kept.tiles(w).is_empty());
        assert_eq!(counts().1, 0, "none let go between two draws");
    }
    let wakes = kept.session.wake_at().expect("the window wakes for them");
    assert!(wakes > Instant::now() + Duration::from_secs(5), "in a time");
    kept.session.on_pressure(Pressure::Warning);
    let (made, gone) = counts();
    assert_eq!(
        (made > 0, gone),
        (true, made),
        "let go as the memory runs short"
    );
    assert_eq!(kept.session.wake_at(), None, "nothing to wake for");

    let (mut timed, counts) = bench("timed");
    let w = timed.window;
    timed.session.set_reader_idle(Duration::from_millis(100));
    timed.open(w, "a.sheet", &sheet_file());
    timed.settle();
    assert!(!timed.tiles(w).is_empty());
    // As the window does: nothing but the wake asks for the poll.
    for _ in 0..5 {
        if let Some(at) = timed.session.wake_at() {
            std::thread::sleep(at.saturating_duration_since(Instant::now()));
            timed.session.poll(&timed.jobs);
        }
    }
    let (made, gone) = counts();
    assert_eq!((made > 0, gone), (true, made), "let go in time");
}

/// what names the file goes by the file's own SHA-256, not by the key of its tiles,
/// which has its reader in it. A report takes the file and finds it the one opened; an own frame
/// is kept for the file. So of a file a PDF was made of, whose log has the length of both and the
/// numbers of its remarks by level, with no text of theirs.
#[test]
fn a_file_is_told_by_its_own_hash() {
    let make = counted(&Arc::default(), &Arc::default());
    told_by_its_own_hash(Bench::new("told", make), "Sheet", &sheet_file(), None);
    let (pdf, switches) = (pdf_file(), Arc::<wrapped::Switches>::default());
    let (given, bench) = (pdf.clone(), Bench::wrapped("told-made", &switches));
    switches.makes(move |reach| {
        let of = |level| wire::Remark {
            level,
            text: wire::Text::Plain(A_NAME.to_string()),
            places: Vec::new(),
            asks: false,
        };
        let levels = [
            wire::Level::Note,
            wire::Level::Error,
            wire::Level::Warning,
            wire::Level::Note,
            wire::Level::Note,
            wire::Level::Warning,
        ];
        wrapped::give(reach, &given, levels.map(of).to_vec())
    });
    let numbers = [
        ("made_bytes", pdf.len()),
        ("remark_errors", 1),
        ("remark_warnings", 2),
        ("remark_notes", 3),
    ];
    told_by_its_own_hash(bench, "Wrapped", &wrapped::wrap(&pdf), Some(numbers));
}

/// A name out of the file, in the text of its remarks.
const A_NAME: &str = "Holm Grotesk Nine";

fn told_by_its_own_hash(
    mut first: Bench,
    extension: &str,
    bytes: &[u8],
    made: Option<[(&str, usize); 4]>,
) {
    let w = first.window;
    first.open(w, &format!("a.{extension}"), bytes);
    first.settle();
    let attached = format!("document.{}", extension.to_lowercase());
    let hex = |hash: [u8; 32]| -> String { hash.iter().map(|b| format!("{b:02x}")).collect() };

    let report = first.folder.join("report.zip");
    let settings = json!({ "path": report.to_str().expect("a path"), "attach": true });
    first.run(w, "log.report", settings);
    first.until("the report is written", |_| report.is_file());
    assert_eq!(zip_tests::system_list(&report)[0], attached);
    let about = zip_tests::system_unzip(&report, "about.txt");
    let about = String::from_utf8(about).expect("about.txt");
    assert!(
        about.contains(&format!("{attached}: attached, its SHA-256 matches")),
        "{about}"
    );
    assert!(zip_tests::system_unzip(&report, &attached) == bytes);
    let log = zip_tests::system_unzip(&report, "file-log.jsonl");
    let log = String::from_utf8(log).expect("the file's log");
    let line = (log.lines())
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("a line of JSON"))
        .find(|line| line["event"] == "document")
        .expect("its document line");
    assert_eq!(line["bytes"], bytes.len(), "{line}");
    let logged = [
        "made_bytes",
        "remark_errors",
        "remark_warnings",
        "remark_notes",
    ];
    for name in logged {
        let number = made.and_then(|made| made.into_iter().find(|(field, _)| *field == name));
        let number = number.map(|(_, number)| json!(number));
        assert_eq!(line.get(name), number.as_ref(), "{name}: {line}");
    }
    assert!(!log.contains(A_NAME), "a remark's text is in the log");

    let rect = json!({ "page": 1, "left": 10, "bottom": 10, "right": 100, "top": 100 });
    first.run(w, "repeat.own", json!({ "rect": rect }));
    let kept =
        serde_json::from_str::<serde_json::Value>(&first.session.start_arrangement().to_json());
    assert_eq!(
        kept.expect("JSON")["own_frames"][0]["document"],
        hex(ifpdf_view_document::sha256(bytes))
    );
    first.run(w, "repeat.on", json!({ "on": false }));
}

/// A guest that declares formats, and two commands of which one takes a file.
struct Declares(Vec<wire::FormatDecl>);

impl wire::Guest for Declares {
    fn declare(&self) -> wire::Declaration {
        let command = |id: &str, properties: serde_json::Value| wire::CommandDecl {
            id: id.to_string(),
            settings: json!({ "type": "object", "properties": properties }),
            output: json!({ "type": "object" }),
            ..Default::default()
        };
        wire::Declaration {
            about: wire::About {
                id: "sample".to_string(),
                version: "1.0.0".to_string(),
                ..Default::default()
            },
            commands: vec![
                command("sample.take", json!({ "path": { "type": "string" } })),
                command("sample.look", json!({ "at": { "type": "string" } })),
            ],
            formats: self.0.clone(),
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        _: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        unreachable!("nothing is opened")
    }
}

/// the formats that would lead a file nowhere, or to two
/// commands, stop the start. A row: whose the formats are, each with its extension, its
/// leading byte and where its files go, and why the start is refused.
#[test]
fn a_format_that_leads_nowhere_is_refused() {
    use Origin::{BuiltIn, Module, Outside};
    // Its extension, none where empty, its leading byte, and where its files go.
    type Format = (&'static str, &'static [u8], To);
    #[derive(Clone, Copy, Debug)]
    enum To {
        Pages,
        Command(&'static str),
        Pdf { from_pdf: bool },
    }
    let plan = |to| -> Format { ("plan", b"", To::Command(to)) };
    let read = |extension| -> Format { (extension, b"", To::Pages) };
    let made = |extension, from_pdf| -> Format { (extension, b"P", To::Pdf { from_pdf }) };
    let to_command = "gives its files to a command";
    let rows: Vec<(Origin, Vec<Format>, Option<&str>)> = vec![
        (Module, vec![plan("sample.take")], None),
        (BuiltIn, vec![plan("sample.take")], None),
        (Module, vec![read("plan"), read("plan")], None),
        (Outside, vec![plan("sample.take")], Some(to_command)),
        (
            Module,
            vec![("plan", b"P", To::Command("sample.take"))],
            Some(to_command),
        ),
        (
            Module,
            vec![("pdf", b"", To::Command("sample.take"))],
            Some("the extension `pdf`"),
        ),
        (Module, vec![read("pdf")], Some("the extension `pdf`")),
        (Module, vec![plan("sample.take"), read("plan")], None),
        (Module, vec![read("plan"), plan("sample.take")], None),
        (
            Module,
            vec![plan("sample.take"), plan("sample.take")],
            Some("the extension `plan`"),
        ),
        (Module, vec![plan("sample.gone")], Some("nobody registered")),
        (Module, vec![plan("sample.look")], Some("takes no `path`")),
        (Module, vec![plan("file.open")], Some("opens files itself")),
        (Module, vec![made("", false), made("art", true)], None),
        (Outside, vec![made("art", false)], Some("gives a PDF")),
        (Module, vec![made("", true)], Some("names no extension")),
    ];
    let started = |origin: Origin, formats: &[Format]| {
        let decl = |(at, (extension, start, to)): (usize, &Format)| wire::FormatDecl {
            id: format!("sample.{at}"),
            name: "Sample".to_string(),
            extensions: (!extension.is_empty())
                .then(|| (*extension).to_string())
                .into_iter()
                .collect(),
            starts: (!start.is_empty())
                .then(|| wire::Start {
                    at: 0,
                    bytes: start.to_vec(),
                })
                .into_iter()
                .collect(),
            gives: match *to {
                To::Pages => wire::Gives::Pages,
                To::Command(id) => wire::Gives::Command {
                    id: id.to_string(),
                    several: false,
                },
                To::Pdf { from_pdf } => wire::Gives::Pdf {
                    from_pdf,
                    lines: false,
                },
            },
            turns: false,
        };
        let formats: Vec<_> = formats.iter().enumerate().map(decl).collect();
        let make: GuestMaker = Arc::new(move || Box::new(Declares(formats.clone())));
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        registrar.guest_made(origin, make)?;
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        registrar.give_points(&mut session)?;
        Ok::<_, Error>(session)
    };
    for (origin, formats, refused) in rows {
        let row = format!("{origin:?}, {formats:?}");
        match (started(origin, &formats), refused) {
            (Ok(session), None) => {
                let command = (formats.iter()).any(|(_, _, to)| matches!(to, To::Command(_)));
                assert_eq!(session.goes_to_command("a.plan"), command, "{row}");
            }
            (Err(error), Some(refused)) => {
                assert_eq!(error.code, "extension.failed", "{row}: {error}");
                let reason = error.get("reason").unwrap_or_default();
                assert!(reason.contains(refused), "{row}: {reason}");
            }
            (started, _) => panic!("{row}: {:?}", started.err()),
        }
    }
}

/// a file a PDF is made of shows what that PDF shows, under the key of its tiles; the window,
/// Recent Files and the next start name the file itself, and there is no path for a changed PDF.
#[test]
fn a_wrapped_pdf_is_its_pdf() {
    let mut bench = Bench::wrapped("wrapped", &Arc::default());
    let (of_file, of_pdf) = (bench.window, bench.window());
    let pdf = pdf_file();
    bench.open(of_file, "same.wrapped", &wrapped::wrap(&pdf));
    bench.settle();
    let tiles = bench.tiles(of_file);
    bench.open(of_pdf, "same.pdf", &pdf);
    bench.settle();
    assert_eq!(tiles, bench.tiles(of_pdf));
    let view = |window| bench.session.view(window).expect("the window");
    let inks = |window| format!("{:?}", view(window).inks().list());
    assert_eq!(inks(of_file), inks(of_pdf));
    let hash = |window| bench.shown(window).expect("a document").hash();
    assert_eq!(hash(of_file), hash(of_pdf));

    let formats: Vec<_> = bench.session.formats().map(|(name, _)| name).collect();
    assert_eq!(formats, ["DXF", "Wrapped PDF", "Asked PDF"]);
    assert_eq!(view(of_file).document_name(), Some("same.wrapped"));
    let file = bench.folder.join("same.wrapped");
    let id = view(of_file).document().expect("a document");
    assert_eq!(bench.session.source_path(id), Some(&*file));
    assert_eq!(bench.session.document_path(id), None);
    let recent = bench.session.recent().files();
    assert_eq!(recent.last().map(String::as_str), file.to_str());
    let kept = bench.session.windows_to_reopen(0).windows;
    assert!(
        kept.iter()
            .any(|window| window.file.as_ref() == Some(&file))
    );
}

/// what a maker gives that is no PDF, a failure and a broken answer each keep the file from
/// opening with a message of its own; the window's document stands, and the next file opens.
#[test]
fn what_is_given_is_checked() {
    use wrapped::{Making, give, remark};
    fn making(
        making: impl Fn(&mut dyn wire::Reach) -> Result<wire::Response, wire::Failure>
        + Send
        + Sync
        + 'static,
    ) -> Making {
        Arc::new(making)
    }
    let pdf = pdf_file();
    // The standard security handler (ISO 32000-2, 7.6.4) with a password nobody gave.
    let zeros = "0".repeat(64);
    let encrypt = format!(
        "trailer\n<< /Encrypt << /Filter /Standard /V 2 /R 3 /Length 128 /P -4 /O <{zeros}> \
         /U <{zeros}> >> /ID [<00> <00>] "
    );
    let text = String::from_utf8(pdf.clone()).expect("a PDF of ASCII");
    let encrypted = text.replace("trailer\n<< ", &encrypt).into_bytes();
    let given = |bytes: Vec<u8>| {
        let reason = ifpdf_view_document::Document::open(bytes.clone()).err();
        let reason = reason.expect("no PDF to the engine").to_string();
        let gives = making(move |reach| give(reach, &bytes, Vec::new()));
        (gives, "format.pdf", reason)
    };
    let torn = |name: &'static str| {
        making(move |_| {
            let failure = wire::Failure::new("sample.torn").arg(name, 7);
            Err(failure.arg("reason", "its own words"))
        })
    };
    let switches: Arc<wrapped::Switches> = Arc::default();
    let (whole, ends, breaks) = (pdf.clone(), pdf.clone(), Arc::clone(&switches));
    let rows: Vec<(&str, (Making, &str, String))> = vec![
        ("nothing", given(Vec::new())),
        ("no PDF", given(b"no PDF at all".to_vec())),
        ("a PDF cut off", given(pdf[..40].to_vec())),
        ("an encrypted PDF", given(encrypted)),
        (
            "an own code",
            (
                making(|_| Err(wire::Failure::new("sample.torn").arg("n", 7))),
                "sample.torn",
                String::new(),
            ),
        ),
        (
            "an own code, an argument nobody named",
            (
                torn("nobody_named"),
                "format.failed",
                "its own words".to_string(),
            ),
        ),
        (
            "a read past the end",
            (
                making(|reach| {
                    reach.read(0, 1 << 40, 1)?;
                    unreachable!("nothing is there")
                }),
                "format.failed",
                "1 bytes at 1099511627776 of a file of".to_string(),
            ),
        ),
        (
            "a panic",
            (
                making(|_| panic!("the maker breaks")),
                "format.failed",
                "the maker breaks".to_string(),
            ),
        ),
        (
            "a panic as the instance goes",
            (
                making(move |reach| {
                    breaks.breaks.store(true, Ordering::SeqCst);
                    give(reach, &ends, Vec::new())
                }),
                "format.failed",
                "the maker's end breaks".to_string(),
            ),
        ),
        (
            "another answer",
            (
                making(|_| Ok(wire::Response::Done)),
                "format.failed",
                "out of place".to_string(),
            ),
        ),
        (
            "a part too long",
            (
                making(|reach| {
                    reach.give(&vec![0; (16 << 20) + 1])?;
                    unreachable!("it is refused")
                }),
                "format.failed",
                "a part of 16777217 bytes".to_string(),
            ),
        ),
        (
            "a remark, an argument nobody named",
            (
                making(move |reach| {
                    give(reach, &whole, Vec::new())?;
                    let remarks = vec![remark("nobody_named", 1).into()];
                    Ok(wire::Response::Made {
                        remarks,
                        about: None,
                    })
                }),
                "format.failed",
                "nobody_named".to_string(),
            ),
        ),
    ];
    let mut bench = Bench::wrapped("given", &switches);
    let (w, file) = (bench.window, wrapped::wrap(&pdf));
    for (what, (making, code, reason)) in rows {
        *switches.making.lock().unwrap() = None;
        bench.open(w, "good.wrapped", &file);
        bench.settle();
        assert_eq!(bench.message(), None, "before {what}");
        let document = |bench: &Bench| bench.session.view(w).and_then(|view| view.document());
        let good = document(&bench);
        assert!(good.is_some(), "before {what}");
        *switches.making.lock().unwrap() = Some(making);
        bench.open(w, "bad.wrapped", &file);
        bench.settle();
        let error = bench.message().unwrap_or_else(|| panic!("{what}: opened"));
        assert_eq!(error.code, code, "{what}: {error}");
        match code {
            "sample.torn" => assert_eq!(error.get("n"), Some("7"), "{what}"),
            "format.pdf" => {
                assert_eq!(error.get("name"), Some("bad.wrapped"), "{what}");
                assert_eq!(error.get("reason"), Some(&*reason), "{what}");
            }
            _ => {
                let told = error.get("reason").unwrap_or_default();
                assert!(told.contains(&reason), "{what}: {told}");
            }
        }
        assert_eq!(document(&bench), good, "{what}: the earlier document");
    }
}

/// a maker that computes, asking nothing, sees each of the three ends of its call by
/// [`wire::Stopped`], from a thread of its own: the person's Stop, which frees the window at once, the
/// extension's switch, and the end of the call itself. An opening ended by the switch says so, though
/// the extension be on again by then; a failure keeps its own words.
#[test]
fn a_stop_reaches_a_making_that_computes() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Ends {
        Stop,
        Off,
        OffAndOn,
        Fails,
    }
    let pdf = pdf_file();
    for ends in [Ends::Stop, Ends::Off, Ends::OffAndOn, Ends::Fails] {
        let switches: Arc<wrapped::Switches> = Arc::default();
        let mut bench = Bench::wrapped(&format!("computes-{ends:?}"), &switches);
        let w = bench.window;
        let [sees, returns]: [Arc<AtomicBool>; 2] = Default::default();
        let (seen, may_return, given) = (Arc::clone(&sees), Arc::clone(&returns), pdf.clone());
        switches.makes(move |reach| {
            let (stopped, seen) = (reach.stopped(), Arc::clone(&seen));
            std::thread::spawn(move || {
                while !stopped.is_set() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                seen.store(true, Ordering::SeqCst);
            });
            if ends == Ends::Fails {
                return Err(wire::Failure::new("sample.torn").arg("n", 7));
            }
            while !may_return.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            wrapped::give(reach, &given, Vec::new())
        });
        bench.open(w, "a.wrapped", &wrapped::wrap(&pdf));
        let began = Arc::clone(&switches);
        bench.until("the making begins", |_| {
            began.made.load(Ordering::SeqCst) > 0
        });
        let opening = |session: &Session| session.view(w).expect("the window").opening();
        let saw = |_: &Session| sees.load(Ordering::SeqCst);
        match ends {
            Ends::Stop => {
                bench.session.stop_drawing(w);
                bench.session.poll(&bench.jobs);
                assert!(!opening(&bench.session), "free while the call goes on");
            }
            Ends::Off | Ends::OffAndOn => bench.switch(false),
            Ends::Fails => {}
        }
        bench.until(&format!("{ends:?} is seen"), saw);
        if ends == Ends::OffAndOn {
            bench.switch(true);
        }
        returns.store(true, Ordering::SeqCst);
        bench.settle();
        let message = bench.message();
        let code = message.as_ref().map(|error| error.code);
        let expected = match ends {
            Ends::Stop => None,
            Ends::Off => Some("extension.off"),
            Ends::OffAndOn => Some("format.failed"),
            Ends::Fails => Some("sample.torn"),
        };
        assert_eq!(code, expected, "{ends:?}: {message:?}");
        assert!(bench.shown(w).is_none(), "{ends:?}");
    }
}

/// a file stopped once it is read, before the session has looked, is not made into a PDF.
#[test]
fn a_file_stopped_as_its_reading_ends_is_not_made() {
    let switches: Arc<wrapped::Switches> = Arc::default();
    let mut bench = Bench::wrapped("read", &switches);
    let (ended, ends) = std::sync::mpsc::channel();
    let wake = move || {
        let _ = ended.send(());
    };
    bench.jobs = Jobs::new(2, Some(Arc::new(wake)));
    let w = bench.window;
    bench.open(w, "a.wrapped", &wrapped::wrap(&pdf_file()));
    // No poll until the reading has ended: the session does not know it yet.
    ends.recv_timeout(Duration::from_secs(60))
        .expect("the reading ends");
    bench.session.stop_drawing(w);
    bench.settle();
    assert_eq!(switches.made.load(Ordering::SeqCst), 0);
    assert!(bench.shown(w).is_none());
}

/// as many makings at work as the pool has workers leave the drawing its workers.
#[test]
fn makings_leave_the_drawing_free() {
    let switches: Arc<wrapped::Switches> = Arc::default();
    let returns: Arc<AtomicBool> = Arc::default();
    let pdf = pdf_file();
    let (may_return, given) = (Arc::clone(&returns), pdf.clone());
    switches.makes(move |reach| {
        while !may_return.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        wrapped::give(reach, &given, Vec::new())
    });
    let mut bench = Bench::wrapped("free", &switches);
    let makings = [bench.window, bench.window()];
    for (n, window) in makings.into_iter().enumerate() {
        bench.open(window, &format!("{n}.wrapped"), &wrapped::wrap(&pdf));
    }
    let began = Arc::clone(&switches);
    bench.until("both are at work", |_| {
        began.made.load(Ordering::SeqCst) == makings.len()
    });
    let other = bench.window();
    bench.open(other, "plain.pdf", &pdf);
    bench.until("the PDF is drawn", |session| {
        let view = session.view(other).expect("the window");
        *view.state() == DrawState::Idle && view.shown().is_some()
    });
    let drawn = bench.tiles(other);
    returns.store(true, Ordering::SeqCst);
    bench.settle();
    for window in makings {
        assert_eq!(bench.tiles(window), drawn);
    }
}

/// A making of `pdf` that waits until the flag returned is set.
fn held_making(switches: &wrapped::Switches, pdf: &[u8]) -> Arc<AtomicBool> {
    let returns: Arc<AtomicBool> = Arc::default();
    let (may_return, given) = (Arc::clone(&returns), pdf.to_vec());
    switches.makes(move |reach| {
        while !may_return.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        wrapped::give(reach, &given, Vec::new())
    });
    returns
}

/// while the PDF of another file is made in its window, the document shown is drawn,
/// read and checked; then the new one is shown.
#[test]
fn the_document_shown_lives_while_a_pdf_is_made() {
    let switches: Arc<wrapped::Switches> = Arc::default();
    let pdf = pdf_file();
    let returns = held_making(&switches, &pdf);
    let mut bench = Bench::wrapped("lives", &switches);
    let w = bench.window;
    bench.run(w, "coverage.measured", json!({ "on": true }));
    bench.open(w, "plain.pdf", &pdf);
    bench.settle();
    let old = bench.session.view(w).and_then(|view| view.document());
    bench.open(w, "b.wrapped", &wrapped::wrap(&pdf));
    bench.until("the making begins", |_| {
        switches.made.load(Ordering::SeqCst) == 1
    });

    let image = |session: &Session| session.view(w).and_then(|view| view.shown().cloned());
    let fit = image(&bench.session).expect("the page at fit");
    bench.run(w, "view.zoom.set", json!({ "scale": 3.0 }));
    let ppi = bench.session.view(w).expect("the window").ppi();
    assert_ne!(fit.ppi, ppi);
    bench.until("the picture of the zoom", |session| {
        image(session).is_some_and(|image| image.ppi == ppi)
    });
    let page = image(&bench.session).expect("the picture");
    bench.run(w, "view.wireframe", json!({ "on": true }));
    bench.until("Wireframe", |session| {
        image(session).is_some_and(|image| image.rgba != page.rgba)
    });
    bench.run(w, "view.wireframe", json!({ "on": false }));
    bench.run(w, "meter.point", json!({ "page": 1, "x": 40, "y": 240 }));
    bench.until("the point's reading", |session| {
        (session.view(w)).is_some_and(|view| view.meter().readings.len() == 1)
    });
    bench.run(
        w,
        "check.pick",
        json!({ "id": "view.coverage", "on": true }),
    );
    bench.until("the page's coverage", |session| {
        let status = format!("{:?}", session.check_status(w));
        status.contains("status-coverage-shown")
    });
    let view = bench.session.view(w).expect("the window");
    let of = PictureOf {
        area: [0.0, 0.0, 100.0, 100.0],
        longest: 100,
        inks: view.inks().filed(),
    };
    assert!(bench.session.page_picture(w, of).is_ok());
    assert!(view.opening(), "the making is still held");
    assert_eq!(view.document(), old);

    returns.store(true, Ordering::SeqCst);
    bench.settle();
    let made = bench.shown(w).and_then(|document| document.made());
    assert!(made.is_some(), "the new document");
    bench.tiles(w);
}

/// a file read for long under the document shown is made into a PDF all the same.
#[test]
fn a_long_reading_ends_in_a_making() {
    let switches: Arc<wrapped::Switches> = Arc::default();
    let pdf = pdf_file();
    let mut bench = Bench::wrapped("long", &switches);
    bench.session.set_reading(Duration::ZERO);
    let w = bench.window;
    bench.open(w, "plain.pdf", &pdf);
    bench.settle();
    let holds: Vec<_> = (0..bench.jobs.workers())
        .map(|_| {
            let (hold, held) = std::sync::mpsc::channel::<()>();
            let job = move |_: &_| {
                let _ = held.recv();
                Ok(Box::new(()) as _)
            };
            bench.jobs.spawn_reading(Job::new(job));
            hold
        })
        .collect();
    bench.open(w, "b.wrapped", &wrapped::wrap(&pdf));
    bench.session.poll(&bench.jobs);
    let view = bench.session.view(w).expect("the window");
    assert!(view.being_opened() && !view.stands_still());
    drop(holds);
    bench.settle();
    let made = bench.shown(w).and_then(|document| document.made());
    assert!(made.is_some(), "{:?}", bench.message());
}

/// no save replaces the file a PDF is made of, neither while it is made nor after.
#[test]
fn no_save_replaces_the_source_of_a_made_pdf() {
    let switches: Arc<wrapped::Switches> = Arc::default();
    let returns: Arc<AtomicBool> = Arc::default();
    let pdf = pdf_file();
    let (may_return, given) = (Arc::clone(&returns), pdf.clone());
    switches.makes(move |reach| {
        while !may_return.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        wrapped::give(reach, &given, Vec::new())
    });
    let mut bench = Bench::wrapped("save", &switches);
    let (w, source) = (bench.window, wrapped::wrap(&pdf));
    bench.open(w, "a.wrapped", &source);
    let file = bench.folder.join("a.wrapped");
    let began = Arc::clone(&switches);
    bench.until("the making begins", |_| {
        began.made.load(Ordering::SeqCst) > 0
    });
    for when in ["while it is made", "after"] {
        bench.run(w, "log.save", json!({ "path": file.to_str().unwrap() }));
        bench.until(&format!("the save's answer {when}"), |session| {
            session.view(w).is_some_and(|view| view.message().is_some())
        });
        let refused = Error::new("save.open").arg("name", "a.wrapped");
        assert_eq!(bench.message(), Some(refused), "{when}");
        returns.store(true, Ordering::SeqCst);
        bench.settle();
        assert!(bench.shown(w).is_some(), "{when}");
    }
    assert!(std::fs::read(&file).expect("the source") == source);
}

/// What `rows` of a section say, each by its form.
fn rows_of(content: Content) -> Vec<String> {
    match content {
        Content::List(rows) => rows.iter().map(|row| format!("{row:?}")).collect(),
        content => panic!("{content:?}"),
    }
}

/// Messages has the remarks of a making by level, errors first, each level in the order
/// given; of more than the hundred shown the notes go first, then the warnings. A name out of the
/// file neither turns nor breaks the line of its text.
#[test]
fn remarks_stand_by_level_and_no_error_is_dropped() {
    use wire::Level::{Error, Note, Warning};
    let switches: Arc<wrapped::Switches> = Arc::default();
    let mut bench = Bench::wrapped("levels", &switches);
    let (w, pdf) = (bench.window, pdf_file());
    let mut shown = |levels: Vec<wire::Level>, name: &str| -> Vec<(wire::Level, usize)> {
        let (given, of) = (pdf.clone(), levels.clone());
        let mut remarks: Vec<_> = (1..)
            .zip(of)
            .map(|(n, level)| wrapped::told(level, n))
            .collect();
        let first = remarks.iter_mut().find(|remark| remark.level == Error);
        if let Some(wire::Text::Message { args, .. }) = first.map(|remark| &mut remark.text) {
            args[0].1 = "7\n\u{202e}8".to_string();
        }
        switches.makes(move |reach| wrapped::give(reach, &given, remarks.clone()));
        bench.open(w, name, &wrapped::wrap(&pdf));
        bench.settle();
        assert_eq!(bench.message(), None);
        let rows = rows_of(bench.section(w, "view.messages"));
        let mut level = Note;
        let mut found = Vec::new();
        for row in &rows {
            if row.contains("\"remark-error\"") {
                level = Error;
            } else if row.contains("\"remark-warning\"") {
                level = Warning;
            } else if row.contains("sample-remark") {
                let number = row.split("(\"n\", \"").nth(1).expect("its number");
                let number = number.split('"').next().expect("its end");
                let first = levels.iter().position(|level| *level == Error);
                let number = match number {
                    // The first error's own argument, a space for the two characters.
                    "7 8" => first.expect("an error") + 1,
                    number => number.parse().expect("a number"),
                };
                found.push((std::mem::replace(&mut level, Note), number));
            }
        }
        found
    };
    let of = |levels: &[wire::Level], level: wire::Level| -> Vec<(wire::Level, usize)> {
        ((1..).zip(levels))
            .filter(|(_, of)| **of == level)
            .map(|(n, _)| (level, n))
            .collect()
    };
    let by_level = |levels: &[wire::Level]| -> Vec<(wire::Level, usize)> {
        let all = [Error, Warning, Note]
            .map(|level| of(levels, level))
            .concat();
        all.into_iter().take(wire::REMARKS_MAX).collect()
    };

    let mut mixed: Vec<_> = (0..wire::REMARKS_MAX)
        .map(|n| if n % 3 == 1 { Warning } else { Note })
        .collect();
    mixed.push(Error);
    let told = shown(mixed.clone(), "mixed.wrapped");
    assert_eq!(told, by_level(&mixed));
    assert_eq!(told[0], (Error, wire::REMARKS_MAX + 1));

    let many = [vec![Warning; 90], vec![Error; 20]].concat();
    let told = shown(many.clone(), "many.wrapped");
    assert_eq!(told, by_level(&many));
    assert_eq!(told[19..=20], [(Error, 110), (Warning, 1)]);
}

/// a warning and an error are seen with the panels closed, by the status line, and have in
/// Messages the triangle in the color of their level and its word; notes stand there by their text
/// alone.
#[test]
fn an_error_and_a_warning_are_told_apart() {
    use wire::Level::{Error, Warning};
    let switches: Arc<wrapped::Switches> = Arc::default();
    let mut bench = Bench::wrapped("signs", &switches);
    let (w, pdf) = (bench.window, pdf_file());
    let status = |key: &str, args: Vec<(&'static str, &str)>| Text::Message {
        key: ifpdf_view_commands::TextKey::message(key),
        args: (args.into_iter())
            .map(|(name, number)| (name, number.to_string()))
            .collect(),
    };
    let note = || wire::Remark::from(wrapped::remark("n", 9));
    let told = wrapped::told;
    let cases = [
        (
            "errors and warnings",
            vec![note(), told(Warning, 1), told(Error, 2), told(Error, 3)],
            Some(status(
                "status-remark-both",
                vec![("errors", "2"), ("warnings", "1")],
            )),
            ["error", "text", "error", "text", "warning", "text", "text"].as_slice(),
        ),
        (
            "errors",
            vec![told(Error, 1), note()],
            Some(status("status-remark-errors", vec![("errors", "1")])),
            &["error", "text", "text"],
        ),
        (
            "warnings",
            vec![told(Warning, 1), told(Warning, 2)],
            Some(status("status-remark-warnings", vec![("warnings", "2")])),
            &["warning", "text", "warning", "text"],
        ),
        ("notes", vec![note(), note()], None, &["text", "text"]),
        ("nothing", Vec::new(), None, &[]),
    ];
    for (what, remarks, line, kinds) in cases {
        let given = pdf.clone();
        switches.makes(move |reach| wrapped::give(reach, &given, remarks.clone()));
        bench.open(w, "a.wrapped", &wrapped::wrap(&pdf));
        bench.settle();
        assert_eq!(bench.session.remarks_status(w), line, "{what}");
        let rows = rows_of(bench.section(w, "view.messages"));
        let headed = rows[0].contains("\"remarks-title\"");
        assert_eq!(headed, !kinds.is_empty(), "{what}: {rows:?}");
        let found: Vec<_> = (rows.iter().skip(usize::from(headed)))
            .take_while(|row| !row.contains("\"omitted-title\""))
            .map(|row| match row {
                row if row.starts_with("Whole(") => "text",
                row if row.contains("\"remark-error\"") && row.contains("level: Error") => "error",
                row if row.contains("\"remark-warning\"") && row.contains("level: Warning") => {
                    "warning"
                }
                row => panic!("{what}: {row}"),
            })
            .collect();
        assert_eq!(found, kinds, "{what}");
    }
}

/// the remarks of a making stand in Messages before what the engine left out of the page,
/// and go with the document.
#[test]
fn remarks_stand_in_messages() {
    let switches: Arc<wrapped::Switches> = Arc::default();
    let mut bench = Bench::wrapped("remarks", &switches);
    let (w, plain) = (bench.window, bench.window());
    let pdf = ifpdf_view_document::testing::omissions_pdf();
    let given = pdf.clone();
    let remarks = vec![
        wrapped::remark("n", 1).into(),
        wrapped::remark("n", 2).into(),
    ];
    switches.makes(move |reach| wrapped::give(reach, &given, remarks.clone()));
    bench.open(w, "a.wrapped", &wrapped::wrap(&pdf));
    bench.open(plain, "a.pdf", &pdf);
    bench.settle();
    let rows = |bench: &Bench, window| rows_of(bench.section(window, "view.messages"));
    let (told, left_out) = (rows(&bench, w), rows(&bench, plain));
    assert!(!left_out.is_empty());
    // The heading and the two texts, then, as of the PDF itself, the layer the file keeps off.
    assert_eq!((&told[0], &told[3..]), (&left_out[0], &left_out[1..]));
    bench.open(w, "b.pdf", &pdf);
    bench.settle();
    assert_eq!(rows(&bench, w), left_out);
}

/// a PDF an extension made has its maker's remarks alone, and the
/// same PDF opened itself View's warnings of the colors it converts.
#[test]
fn a_made_pdf_has_no_warning_of_its_colors() {
    let switches: Arc<wrapped::Switches> = Arc::default();
    let mut bench = Bench::wrapped("converted", &switches);
    let (w, plain) = (bench.window, bench.window());
    let pdf = ifpdf_view_document::testing::mixed_colors_pdf();
    let given = pdf.clone();
    let remark = wrapped::told(wire::Level::Warning, 1);
    switches.makes(move |reach| wrapped::give(reach, &given, vec![remark.clone()]));
    bench.open(w, "a.wrapped", &wrapped::wrap(&pdf));
    bench.open(plain, "a.pdf", &pdf);
    bench.settle();
    let warnings = |window| match bench.session.remarks_status(window) {
        Some(Text::Message { args, .. }) => args,
        other => panic!("{other:?}"),
    };
    assert_eq!(warnings(w), [("warnings", "1".to_string())]);
    assert_eq!(warnings(plain), [("warnings", "3".to_string())]);
    let rows = rows_of(bench.section(w, "view.messages"));
    assert!(
        rows.iter().any(|row| row.contains("sample-remark")),
        "{rows:?}"
    );
    assert!(!rows.iter().any(|row| row.contains("colors-")), "{rows:?}");
}

/// the places of the remarks of a making: 101 of one, and one good place,
/// its corners in reverse, among five that lead nowhere; a note's are left out. Defects: a bad place
/// that panics, fails the file or leads nowhere; a list cut told as whole.
#[test]
fn a_place_that_leads_nowhere_is_dropped() {
    let switches: Arc<wrapped::Switches> = Arc::default();
    let mut bench = Bench::wrapped("places", &switches);
    let w = bench.window;
    let pdf = ifpdf_view_document::testing::omissions_pdf();
    let given = pdf.clone();
    let place = |page: usize, rect: [f64; 4]| wire::PageRect { page, rect };
    let good = [20.0, 20.0, 40.0, 50.0];
    let remark = |level, n, places: &[wire::PageRect]| wire::Remark {
        places: places.to_vec(),
        ..wrapped::told(level, n)
    };
    let remarks = vec![
        remark(wire::Level::Error, 1, &[place(1, good); 101]),
        remark(
            wire::Level::Warning,
            2,
            &[
                place(0, good),
                place(7, good),
                place(2, [f64::NAN, 20.0, 40.0, 50.0]),
                place(2, [20.0, 20.0, f64::INFINITY, 50.0]),
                place(2, [200.0, 20.0, 300.0, 50.0]),
                place(2, [40.0, 50.0, 20.0, 20.0]),
            ],
        ),
        remark(wire::Level::Note, 3, &[place(1, good)]),
    ];
    switches.makes(move |reach| wrapped::give(reach, &given, remarks.clone()));
    bench.open(w, "a.wrapped", &wrapped::wrap(&pdf));
    bench.settle();
    assert_eq!(bench.message(), None);
    let Content::List(rows) = bench.section(w, "view.messages") else {
        panic!("a list");
    };
    // The rows about the file, each with the number it runs with and its note, then the texts under
    // them with theirs.
    let number = |run: &ifpdf_view_commands::Invocation| {
        assert_eq!(run.id, "remarks.show");
        run.settings["remark"].as_u64()
    };
    let told: Vec<(Option<u64>, Option<String>)> = (rows.iter().skip(1))
        .take_while(|row| !matches!(row, Content::Heading { .. }))
        .map(|row| match row {
            Content::Row { items, run, .. } => {
                let note = items.iter().find_map(|item| match item {
                    Content::Note(Text::Message { key, args }) => {
                        let english = Language::ENGLISH;
                        (bench.registrar.text_tables()).get(&english, key, args)
                    }
                    _ => None,
                });
                (run.as_ref().and_then(number), note)
            }
            Content::Under { run, .. } => (number(run), None),
            Content::Whole(_) => (None, None),
            Content::Button { run, .. } => {
                assert_eq!(run.id, "objects.view");
                (None, None)
            }
            other => panic!("{other:?}"),
        })
        .collect();
    let places = Some("100+ places".to_string());
    assert_eq!(
        told,
        [
            (Some(1), places),
            (Some(1), None),
            (Some(2), None),
            (Some(2), None),
            (None, None),
            // The layer the file keeps off, its text and its button.
            (None, None),
            (None, None),
            (None, None),
        ]
    );

    bench.run(
        w,
        "window.drawer",
        json!({ "id": "view.messages", "open": true }),
    );
    bench.run(w, "remarks.show", json!({ "remark": 2 }));
    bench.settle();
    assert_eq!(bench.session.view(w).expect("the window").page(), 2);
    let mut overlay = ifpdf_view_commands::Overlay::default();
    bench.session.omitted_overlay(w, &mut overlay);
    let [left, bottom, right, top] = good;
    let corners = [[left, bottom], [right, bottom], [right, top], [left, top]];
    let bold = ifpdf_view_commands::Shape::Frame {
        corners,
        strong: true,
    };
    assert_eq!(overlay.marks.last().map(|mark| &mark.shape), Some(&bold));
}

/// Document has the size and the format of the file, says of a PDF's version and claim that
/// they are not in it, and lists what the PDF made of it holds.
#[test]
fn a_made_pdf_in_the_document_section() {
    let mut bench = Bench::wrapped("section", &Arc::default());
    let (of_file, of_pdf) = (bench.window, bench.window());
    let pdf = pdf_file();
    let file = wrapped::wrap(&pdf);
    bench.open(of_file, "a.wrapped", &file);
    bench.open(of_pdf, "a.pdf", &pdf);
    bench.settle();
    let rows = |window| match bench.section(window, "view.document") {
        Content::List(rows) => rows
            .iter()
            .map(|row| format!("{row:?}"))
            .collect::<Vec<_>>(),
        content => panic!("{content:?}"),
    };
    let (made, plain) = (rows(of_file), rows(of_pdf));
    let size = format!(
        "{:?}",
        ifpdf_view_commands::units::file_size(file.len() as u64)
    );
    let row = |rows: &[String], label: &str| {
        let at = rows.iter().position(|row| row.contains(label));
        at.unwrap_or_else(|| panic!("{label}: {rows:?}"))
    };
    assert!(made[row(&made, "info-size")].contains(&size));
    assert!(made[row(&made, "info-format")].contains("\"Wrapped PDF\""));
    let absent = made.iter().filter(|row| row.contains("info-not-in-format"));
    assert_eq!(absent.count(), 2);
    let lists = |rows: &[String]| rows[row(rows, "info-claim") + 1..].to_vec();
    assert_eq!(lists(&made), lists(&plain));
    assert!(made.iter().any(|row| row.contains("DeviceCMYK")));
}

/// a file with a PDF's header is asked about once, and only under the name a format with
/// `from_pdf` declares, its extension on; a yes makes its document, all else opens the PDF as it is.
/// The making is told the extension's settings, whichever way the file came to it.
#[test]
fn a_pdf_is_asked_about_by_its_declared_name() {
    struct Row {
        name: &'static str,
        takes: bool,
        on: bool,
        fails: bool,
        /// Whether the file begins as a PDF: else it is the wrapped one, told by its leading bytes.
        header: bool,
        asked: usize,
        made: bool,
    }
    let row = |name, takes, asked, made| Row {
        name,
        takes,
        on: true,
        fails: false,
        header: true,
        asked,
        made,
    };
    let rows = [
        row("a.asked", true, 1, true),
        row("capitals.ASKED", true, 1, true),
        row("a.asked", false, 1, false),
        row("a.other", true, 0, false),
        row("a.pdf", true, 0, false),
        row("a.wrapped", true, 0, false),
        Row {
            on: false,
            ..row("a.asked", true, 0, false)
        },
        Row {
            header: false,
            ..row("a.asked", true, 0, true)
        },
        Row {
            fails: true,
            ..row("a.asked", true, 1, false)
        },
    ];
    let switches: Arc<wrapped::Switches> = Arc::default();
    let mut bench = Bench::wrapped("asked", &switches);
    let (w, plain) = (bench.window, bench.window());
    let pdf = pdf_file();
    bench.open(plain, "plain.pdf", &pdf);
    bench.settle();
    for (n, row) in rows.iter().enumerate() {
        let what = format!("row {n}, {}", row.name);
        let mut start = bench.session.start_arrangement().clone();
        let settings = json!({ "takes": row.takes });
        (start.extension_settings).insert("sample".to_string(), settings.clone());
        bench.session.set_start_arrangement(start);
        bench.switch(row.on);
        *switches.settings.lock().unwrap() = None;
        switches.fails.store(row.fails, Ordering::SeqCst);
        let before = switches.asked.load(Ordering::SeqCst);
        let wrapped = (!row.header).then(|| wrapped::wrap(&pdf));
        bench.open(w, row.name, wrapped.as_ref().unwrap_or(&pdf));
        bench.settle();
        let asked = switches.asked.load(Ordering::SeqCst) - before;
        assert_eq!(asked, row.asked, "{what}");
        let shown = bench.shown(w).expect("a document");
        assert_eq!(shown.made().is_some(), row.made, "{what}");
        let told = switches.settings.lock().unwrap().clone();
        assert_eq!(told, row.made.then_some(settings), "{what}");
        assert_eq!(bench.tiles(w), bench.tiles(plain), "{what}");
    }
}

/// Four pages of 100 × 100 points: a clean one, one with a fill the engine draws with a repair (a
/// real has no exponent, ISO 32000-2, 7.3.3), one with an image it leaves out (its color space is
/// `/Pattern`, not allowed by Table 87 there), and one with both.
fn faults_pdf() -> Vec<u8> {
    let mended = "10 40 .2e2 20 re f ";
    let missing = "q 20 0 0 20 60 10 cm BI /W 1 /H 1 /CS /Pattern /BPC 8 ID 0 EI Q ";
    let page = |faults: &str| {
        let content = format!("0 0 0 1 k 10 80 80 12 re f {faults}");
        ("<< >>".to_string(), content.into_bytes())
    };
    let pages = [
        page(""),
        page(mended),
        page(missing),
        page(&[missing, mended].concat()),
    ];
    pages_pdf(100.0, 100.0, &pages)
}

fn key(id: &str) -> Text {
    Text::Key(ifpdf_view_commands::TextKey::message(id))
}

/// The tooltip of `sentences`, joined by a space.
fn tip(sentences: &[&str]) -> Text {
    if let [one] = sentences {
        return key(one);
    }
    let mut parts = Vec::new();
    for sentence in sentences {
        parts.extend((!parts.is_empty()).then(|| Text::Plain(" ".to_string())));
        parts.push(key(sentence));
    }
    Text::Join(parts)
}

/// The signs Pages shows at the page shown: their names and levels, and the tooltip of all.
fn in_pages(bench: &Bench, window: WindowId) -> Option<(Vec<(Text, wire::Level)>, Text)> {
    let content = bench.section(window, ifpdf_view_commands::PAGES);
    let all = match content {
        Content::List(items) => items,
        content => vec![content],
    };
    let signs = all.into_iter().find_map(|item| match item {
        Content::Own(own) => match ViewKind::of(&own) {
            Some(ViewKind::Thumbnails(pages)) => Some(pages.signs.clone()),
            _ => None,
        },
        _ => None,
    });
    let signs = signs.expect("the pages in small")?;
    let marks = signs.marks.into_iter();
    Some((
        marks.map(|(_, name, level)| (name, level)).collect(),
        signs.tip,
    ))
}

/// The middle of a sign's box.
fn middle(sign: &Sign) -> [f64; 2] {
    let [left, top, right, bottom] = sign.at;
    [(left + right) / 2.0, (top + bottom) / 2.0]
}

/// one triangle for an error or a warning about the file and an
/// object not drawn, in the color of the worst, which its name and its press go by, its tooltip a
/// sentence for each; the wrench yellow beside it; the same in Pages, one tooltip for both signs;
/// the rows of Messages in the same colors.
#[test]
fn a_sign_has_the_color_and_the_heading_of_the_worst() {
    use wire::Level::{Error, Note, Warning};
    type Says = (
        wire::Level,
        &'static str,
        &'static str,
        &'static [&'static str],
    );
    let missing: Says = (
        Error,
        "omitted-mark",
        "omitted-title",
        &["omitted-mark-tip"],
    );
    // What is said about the file, the triangle of a page drawn whole, and of one with an object
    // not drawn.
    let cases: [(Option<wire::Level>, Option<Says>, Says); 4] = [
        (None, None, missing),
        (Some(Note), None, missing),
        (
            Some(Warning),
            Some((
                Warning,
                "remarks-warning-mark",
                "remarks-title",
                &["remarks-warning-mark-tip"],
            )),
            (
                Error,
                "omitted-mark",
                "omitted-title",
                &["omitted-mark-tip", "remarks-warning-mark-tip"],
            ),
        ),
        (
            Some(Error),
            Some((
                Error,
                "remarks-mark",
                "remarks-title",
                &["remarks-mark-tip"],
            )),
            (
                Error,
                "remarks-mark",
                "remarks-title",
                &["remarks-mark-tip", "omitted-mark-tip"],
            ),
        ),
    ];
    let switches: Arc<wrapped::Switches> = Arc::default();
    let mut bench = Bench::wrapped("worst", &switches);
    let (w, pdf) = (bench.window, faults_pdf());
    for (file, whole, lacking) in cases {
        let given = pdf.clone();
        switches.makes(move |reach| {
            let remarks = file.map(|level| wrapped::told(level, 1));
            wrapped::give(reach, &given, remarks.into_iter().collect())
        });
        bench.open(w, "a.wrapped", &wrapped::wrap(&pdf));
        bench.settle();
        let pages = [
            (1, whole, false),
            (2, whole, true),
            (3, Some(lacking), false),
            (4, Some(lacking), true),
        ];
        for (page, triangle, mended) in pages {
            let what = format!("{file:?}, page {page}");
            bench.run(w, "view.page.go", json!({ "page": page }));
            bench.settle();
            let wrench: Option<Says> = mended.then_some((
                Warning,
                "repaired-mark",
                "repaired-title",
                &["repaired-mark-tip"],
            ));
            let signs = bench.session.signs(w);
            for (sign, says) in signs.iter().zip([triangle, wrench]) {
                let found = sign.as_ref().map(|sign| {
                    let press = bench.session.omitted_press(w, middle(sign));
                    assert_eq!(press, Some(sign.heading), "{what}");
                    (
                        sign.level,
                        sign.name.clone(),
                        sign.heading,
                        sign.tip.clone(),
                    )
                });
                let says =
                    says.map(|(level, name, heading, tips)| (level, key(name), heading, tip(tips)));
                assert_eq!(found, says, "{what}");
            }

            let mut overlay = ifpdf_view_commands::Overlay::default();
            bench.session.omitted_overlay(w, &mut overlay);
            let filled: Vec<_> = (overlay.marks.iter())
                .filter(|mark| matches!(mark.shape, ifpdf_view_commands::Shape::Polygon(_)))
                .map(|mark| mark.style)
                .collect();
            let all = || triangle.iter().chain(&wrench);
            let colors: Vec<_> = all()
                .map(|(level, ..)| ifpdf_view_commands::Style::Sign(*level))
                .collect();
            assert_eq!(filled, colors, "{what}");

            let marks: Vec<_> = all().map(|(level, name, ..)| (key(name), *level)).collect();
            let sentences: Vec<_> = all().flat_map(|(.., tips)| tips.iter().copied()).collect();
            let both = matches!(file, None | Some(Note)) && page == 4;
            let says = match both {
                true => key("omitted-repaired-mark-tip"),
                false => tip(&sentences),
            };
            let expected = (!marks.is_empty()).then_some((marks, says));
            assert_eq!(in_pages(&bench, w), expected, "{what}, in Pages");

            let rows = rows_of(bench.section(w, "view.messages"));
            for (heading, level, stands) in [
                ("omitted-title", Error, page > 2),
                ("repaired-title", Warning, mended),
            ] {
                let marks: Vec<_> = (rows.iter())
                    .filter(|row| {
                        row.contains(&format!("label: {:?}", key(heading)))
                            && row.starts_with("Row")
                    })
                    .collect();
                assert_eq!(!marks.is_empty(), stands, "{what}: {rows:?}");
                let colored = |row: &&String| row.contains(&format!("level: {level:?}"));
                assert!(marks.iter().all(colored), "{what}: {marks:?}");
            }
        }
    }
}

/// the sign of an error in the file stands from the opening on, before
/// a page is drawn, in every window, on every page, at any zoom, and in Pages, with every panel
/// closed, till the file is opened without the error.
#[test]
fn an_error_stays_at_the_page() {
    use wire::Level::{Error, Note, Warning};
    let switches: Arc<wrapped::Switches> = Arc::default();
    let mut bench = Bench::wrapped("stays", &switches);
    let (w, second) = (bench.window, bench.window());
    let pdf = pdf_file();
    let make = |remarks: Vec<wire::Remark>| {
        let given = pdf.clone();
        switches.makes(move |reach| wrapped::give(reach, &given, remarks.clone()));
    };
    let stands = |bench: &Bench, window: WindowId| -> [f64; 4] {
        let drawer = bench.session.arrangement(window).expect("a window");
        assert_eq!(drawer.layout.drawer, None, "every panel closed");
        let [triangle, wrench] = bench.session.signs(window);
        assert_eq!(wrench, None);
        let triangle = triangle.expect("the triangle");
        assert_eq!(triangle.level, Error);
        let pages = in_pages(bench, window);
        assert_eq!(
            pages,
            Some((vec![(key("remarks-mark"), Error)], key("remarks-mark-tip")))
        );
        triangle.at
    };
    assert_eq!(bench.session.signs(w), [None, None], "the empty view");

    make(vec![wrapped::told(Error, 1)]);
    for window in [w, second] {
        bench.open(window, "a.wrapped", &wrapped::wrap(&pdf));
        bench.until("the document opens", |session| {
            (session.view(window)).is_some_and(|view| view.document().is_some())
        });
        let view = bench.session.view(window).expect("the window");
        assert!(view.shown().is_none(), "nothing is drawn yet");
        stands(&bench, window);
        bench.settle();
        stands(&bench, window);
    }
    for page in [2, 1] {
        bench.run(w, "view.page.go", json!({ "page": page }));
        stands(&bench, w);
        bench.settle();
        stands(&bench, w);
    }
    // The page past the area: the sign at the area's own corner, 8 inside it.
    bench.run(w, "view.zoom.set", json!({ "scale": 32 }));
    bench.settle();
    assert_eq!(stands(&bench, w), [776.0, 8.0, 792.0, 24.0]);

    make(vec![wrapped::told(Warning, 1)]);
    bench.open(w, "b.wrapped", &wrapped::wrap(&pdf));
    bench.settle();
    let [triangle, _] = bench.session.signs(w);
    assert_eq!(triangle.map(|sign| sign.level), Some(Warning));
    for remarks in [vec![wrapped::told(Note, 1)], Vec::new()] {
        make(remarks);
        bench.open(w, "b.wrapped", &wrapped::wrap(&pdf));
        bench.settle();
        assert_eq!(bench.session.signs(w), [None, None]);
    }
    stands(&bench, second);
}

/// Two pages of layers A and B, page 2 of another size and ArtBox: A of Magenta at `tint` percent, B
/// of Cyan, on page 2 a square of the spot Varnish over all where `spot`. `double`: page 2 is twice as
/// wide and high.
fn layered(tint: u64, spot: bool, double: bool) -> Vec<u8> {
    let tint = tint as f64 / 100.0;
    let page = |media: &str, art: &str, content: u32| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [{media}] /ArtBox [{art}] /Contents {content} 0 R \
             /Resources << /Properties << /A 5 0 R /B 6 0 R >> /ColorSpace << /V {} >> >> >>",
            separation("Varnish", [0.0, 0.5, 1.0, 0.0])
        )
    };
    let stream = |content: String| {
        let length = content.len();
        format!("<< /Length {length} >>\nstream\n{content}\nendstream")
    };
    let layers = format!(
        "/OC /A BDC 0 {tint} 0 0 k 20 20 60 60 re f EMC\n/OC /B BDC 1 0 0 0 k 100 20 60 60 re f EMC"
    );
    let second = if double { "0 0 400 320" } else { "0 0 200 160" };
    let varnish = if spot {
        "/V cs 1 scn 20 90 60 40 re f"
    } else {
        ""
    };
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R 6 0 R] \
         /D << /Order [5 0 R 6 0 R] >> >> >>"
            .to_string(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_string(),
        page("0 0 300 280", "10 10 290 270", 7),
        page(second, "5 15 190 150", 8),
        "<< /Type /OCG /Name (A) >>".to_string(),
        "<< /Type /OCG /Name (B) >>".to_string(),
        stream(layers.clone()),
        stream(format!("{layers}\n{varnish}")),
    ];
    let mut pdf = String::from("%PDF-1.7\n");
    let mut table = String::from("0000000000 65535 f \n");
    for (index, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", pdf.len());
        pdf += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
    }
    let (at, size) = (pdf.len(), objects.len() + 1);
    pdf += &format!(
        "xref\n0 {size}\n{table}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n"
    );
    pdf.into_bytes()
}

/// A bench whose making gives [`layered`] by the settings `{ "tint", "spot", "double" }`, held while
/// the flag beside it is up.
fn layered_bench(name: &str) -> (Bench, Arc<wrapped::Switches>, Arc<AtomicBool>) {
    let (switches, held): (Arc<wrapped::Switches>, Arc<AtomicBool>) = Default::default();
    let holds = Arc::clone(&held);
    switches.makes(move |reach| {
        let settings = wrapped::settings(reach)?;
        let stopped = reach.stopped();
        while holds.load(Ordering::SeqCst) && !stopped.is_set() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let tint = settings["tint"].as_u64().unwrap_or(20);
        let (spot, double) = (settings["spot"] != false, settings["double"] == true);
        let pdf = layered(tint, spot, double);
        wrapped::give(reach, &pdf, Vec::new())
    });
    (Bench::wrapped(name, &switches), switches, held)
}

/// Sets in `window` what a person may: page 2, a zoom about a corner, the back side, layer B off, an
/// ink hidden, one with a color of its own, one of another kind and one of another method, the
/// substrate, a point held on layer A, the inks shifted by the ways of a number.
fn set_by_hand(bench: &mut Bench, window: WindowId) {
    bench.run(window, "view.page.next", json!({}));
    bench.settle();
    (bench.session).set_zoom(window, Zoom::Pixels(600.0), Some([700.0, 500.0]));
    for (command, settings) in [
        ("view.back", json!({ "back": true })),
        ("layer.visible", json!({ "layer": "6 0", "on": false })),
        ("ink.visible", json!({ "ink": "Yellow", "on": false })),
        (
            "ink.color.rgb",
            json!({ "ink": "Magenta", "r": 0, "g": 128, "b": 0 }),
        ),
        ("ink.kind", json!({ "ink": "Varnish", "kind": "technical" })),
        ("substrate.color.rgb", json!({ "r": 200, "g": 90, "b": 40 })),
        ("ink.method", json!({ "ink": "Cyan", "method": "flexo" })),
        ("meter.point", json!({ "page": 2, "x": 40, "y": 40 })),
        ("misregistration.again", json!({ "seed": 5 })),
    ] {
        bench.run(window, command, settings);
    }
    bench.settle();
}

/// What [`set_by_hand`] sets, and the boxes of the page, as `window` has them.
fn set_there(bench: &Bench, window: WindowId) -> Vec<String> {
    let view = bench.session.view(window).expect("the window");
    vec![
        format!("page {}", view.page()),
        format!("{:?}, {}", view.zoom(), view.scale()),
        format!("{:?}, {:?}", view.origin(), view.orientation()),
        format!("{:?}", view.layers()),
        format!("{:?}, {:?}", view.inks(), view.substrate()),
        format!("{:?}, {:?}", view.meter().mark, view.meter().mode),
        format!("{:?}, {:?}", view.page_size(), view.page_boxes()),
        format!("{:?}", bench.session.apart(window)),
    ]
}

/// a document made anew by its extension's other settings keeps the place and all the person
/// set, and shows what a window opened with those settings and set the same way shows: its tiles, its
/// readings, no picture of the old one. Guests and attendants hear whose it is.
#[test]
fn a_document_made_anew_keeps_what_was_set() {
    let (mut bench, switches, _) = layered_bench("anew");
    let (w, fresh) = (bench.window, bench.window());
    let file = wrapped::wrap(b"any");
    bench.open(w, "a.wrapped", &file);
    bench.settle();
    set_by_hand(&mut bench, w);
    let shown = |bench: &Bench, window| (bench.session.view(window)?).document();
    let (before, old) = (set_there(&bench, w), shown(&bench, w).expect("a document"));
    let readings = |bench: &Bench, window| {
        let view = bench.session.view(window).expect("the window");
        format!("{:?}", view.meter().readings)
    };
    let (old_tiles, old_readings) = (bench.tiles(w), readings(&bench, w));
    bench.news.lock().unwrap().clear();
    switches.opened.lock().unwrap().clear();

    bench.run(w, wrapped::REMAKE, json!({ "tint": 80 }));
    bench.until("another document", |session| {
        session.view(w).and_then(|view| view.document()) != Some(old)
    });
    assert_ne!(readings(&bench, w), old_readings, "of the old document");
    bench.settle();
    bench.settle();
    let new = shown(&bench, w).expect("a document");
    assert_ne!(new, old);
    assert_eq!(set_there(&bench, w), before);
    let heard = std::mem::take(&mut *bench.news.lock().unwrap());
    let opened = |document, before, again| News::Opened {
        window: w,
        document,
        before: Some(before),
        again,
    };
    let closed = |document| News::Closed {
        window: w,
        document,
    };
    assert_eq!(heard, [opened(new, old, true), closed(old)]);

    bench.open(fresh, "b.wrapped", &file);
    bench.settle();
    set_by_hand(&mut bench, fresh);
    assert_eq!(set_there(&bench, fresh), before);
    assert_eq!(bench.tiles(w), bench.tiles(fresh));
    assert_ne!(bench.tiles(w), old_tiles, "another content");
    assert_eq!(readings(&bench, w), readings(&bench, fresh));

    // The places before are still behind, though the document is another: the three moves of
    // `set_by_hand` are at most three steps, by the time each place stood.
    for _ in 0..3 {
        bench.run(w, "view.place.previous", json!({}));
    }
    let view = bench.session.view(w).expect("the window");
    assert_eq!((view.page(), view.zoom()), (1, Zoom::Fit));

    bench.run(w, "view.page.next", json!({}));
    bench.run(w, "layer.printed", json!({}));
    bench.open(w, "c.wrapped", &wrapped::wrap(b"another"));
    bench.settle();
    let last = shown(&bench, w).expect("a document");
    let heard = std::mem::take(&mut *bench.news.lock().unwrap());
    let of_window: Vec<_> = (heard.iter())
        .filter(|news| !matches!(news, News::Opened { window, .. } if *window == fresh))
        .copied()
        .collect();
    assert_eq!(of_window, [opened(last, new, false), closed(new)]);
    assert_eq!(bench.session.view(w).expect("the window").page(), 1);
    let told = switches.opened.lock().unwrap().clone();
    assert_eq!(told, [(w.0, true), (fresh.0, false), (w.0, false)]);
}





#[test]
fn a_made_document_is_reloaded() {
    let (mut bench, switches, _) = layered_bench("reloaded");
    let w = bench.window;
    bench.open(w, "a.wrapped", &wrapped::wrap(b"any"));
    bench.settle();
    set_by_hand(&mut bench, w);
    let line = json!({ "page": 2, "from_x": 20, "from_y": 20, "to_x": 90, "to_y": 20 });
    bench.run(w, "tool.pick", json!({ "id": "view.tape" }));
    bench.run(w, "tape.set", line);
    let measured = |bench: &Bench| {
        let mut overlay = Overlay::default();
        let tool = bench.registrar.make_tool("view.tape").expect("the tape");
        tool.overlay(&ToolView::new(&bench.session, w), &mut overlay);
        let view = bench.session.view(w).expect("the window");
        (!overlay.marks.is_empty(), view.meter().mark.is_some())
    };
    assert_eq!(measured(&bench), (true, true));
    let shown = |bench: &Bench| {
        let view = bench.session.view(w).expect("the window");
        view.document().expect("a document")
    };
    let before = set_there(&bench, w);

    for same in [true, false] {
        let made = switches.made.load(Ordering::SeqCst);
        let old = shown(&bench);
        bench.news.lock().unwrap().clear();
        switches.opened.lock().unwrap().clear();
        if !same {
            let bytes = wrapped::wrap(b"another one");
            std::fs::write(bench.folder.join("a.wrapped"), bytes).expect("the file is written");
        }
        bench.run(w, "file.reload", json!({}));
        bench.settle();
        let new = shown(&bench);
        assert_ne!(new, old);
        assert_eq!(switches.made.load(Ordering::SeqCst), made + 1);
        let heard = std::mem::take(&mut *bench.news.lock().unwrap());
        let opened = News::Opened {
            window: w,
            document: new,
            before: Some(old),
            again: same,
        };
        let closed = News::Closed {
            window: w,
            document: old,
        };
        assert_eq!(heard, [opened, closed]);
        assert_eq!(*switches.opened.lock().unwrap(), [(w.0, same)]);
        assert_eq!(measured(&bench), (same, same));
        assert_eq!(bench.session.view(w).expect("the window").page(), 2);
        if same {
            assert_eq!(set_there(&bench, w), before);
        }
    }
}


#[test]
fn a_reload_stopped_leaves_the_next_alone() {
    let (mut bench, switches, held) = layered_bench("stopped");
    let w = bench.window;
    bench.open(w, "a.wrapped", &wrapped::wrap(b"any"));
    bench.settle();
    let old = bench.session.view(w).and_then(|view| view.document());
    let made = switches.made.load(Ordering::SeqCst);
    let save = |bench: &Bench, bytes: &[u8]| {
        let path = bench.folder.join("a.wrapped");
        std::fs::write(path, wrapped::wrap(bytes)).expect("the file is written");
    };
    held.store(true, Ordering::SeqCst);
    save(&bench, b"the second");
    bench.run(w, "file.reload", json!({}));
    bench.until("it is made", |_| {
        switches.made.load(Ordering::SeqCst) > made
    });
    bench.run(w, "view.draw.stop", json!({}));
    save(&bench, b"the third one");
    bench.run(w, "file.reload", json!({}));
    // The end of the first comes while the second runs.
    bench.until("the second is made", |_| {
        switches.made.load(Ordering::SeqCst) > made + 1
    });
    held.store(false, Ordering::SeqCst);
    bench.settle();
    let new = bench.session.view(w).and_then(|view| view.document());
    assert!(new.is_some() && new != old);
}

/// what is made anew into another document opens as any file does: at page 1, fit, with the
/// file's own layers. A file that is gone gives its message and leaves the document as it was.
#[test]
fn a_document_made_anew_into_another_opens_as_one() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Now {
        AnotherFile,
        AnotherSize,
        Gone,
        ThePdfItself,
    }
    for now in [
        Now::AnotherFile,
        Now::AnotherSize,
        Now::Gone,
        Now::ThePdfItself,
    ] {
        let name = format!("another-{now:?}");
        let (mut bench, switches) = if now == Now::AnotherSize {
            let (bench, switches, _) = layered_bench(&name);
            (bench, switches)
        } else {
            let switches: Arc<wrapped::Switches> = Arc::default();
            (Bench::wrapped(&name, &switches), switches)
        };
        let w = bench.window;
        let (first, last) = match now {
            Now::AnotherSize => (json!({}), json!({ "double": true })),
            _ => (json!({ "takes": true }), json!({ "takes": false })),
        };
        let name = match now {
            Now::ThePdfItself => "a.asked",
            _ => "a.wrapped",
        };
        let written = |pdf: Vec<u8>| match now {
            Now::ThePdfItself => pdf,
            _ => wrapped::wrap(&pdf),
        };
        bench.run(w, wrapped::REMAKE, first);
        bench.open(w, name, &written(layered(20, true, false)));
        bench.settle();
        assert!(bench.shown(w).expect("a document").made().is_some());
        set_by_hand(&mut bench, w);
        let before = set_there(&bench, w);
        let old = bench.session.view(w).expect("the window").document();
        bench.news.lock().unwrap().clear();
        switches.opened.lock().unwrap().clear();
        let path = bench.folder.join(name);
        match now {
            Now::AnotherFile => std::fs::write(&path, written(pdf_file())).expect("written"),
            Now::Gone => std::fs::remove_file(&path).expect("removed"),
            Now::AnotherSize | Now::ThePdfItself => {}
        }

        bench.run(w, wrapped::REMAKE, last);
        bench.settle();
        let view = bench.session.view(w).expect("the window");
        let told = switches.opened.lock().unwrap().clone();
        if now == Now::Gone {
            assert!(view.message().is_some());
            assert_eq!((view.document(), set_there(&bench, w)), (old, before));
            assert_eq!(told, []);
            continue;
        }
        assert_eq!(view.message(), None, "{now:?}");
        assert_eq!((view.page(), view.zoom()), (1, Zoom::Fit), "{now:?}");
        assert!(view.layers().printed(), "{now:?}");
        assert_eq!(told, [(w.0, false)], "{now:?}");
        let heard = bench.news.lock().unwrap().clone();
        assert!(
            matches!(
                heard[..],
                [News::Opened { again: false, .. }, News::Closed { .. }]
            ),
            "{now:?}: {heard:?}"
        );
    }
}

/// an opening in flight when the extension's settings change begins again with them, staying
/// what it was: of a file, with the place it is to go to; of a document made anew, with all that was
/// set there. A file of nobody's that the person opens over such a document is let be.
#[test]
fn an_opening_begins_again_with_the_new_settings() {
    let (mut bench, switches, held) = layered_bench("begins-again");
    let (w, placed) = (bench.window, bench.window());
    let file = wrapped::wrap(b"any");
    let anew = |bench: &mut Bench, tint: u64| {
        bench.run(bench.window, wrapped::REMAKE, json!({ "tint": tint }));
    };
    let makes = |bench: &mut Bench, count: usize| {
        let switches = Arc::clone(&switches);
        bench.until("a making begins", |_| {
            switches.made.load(Ordering::SeqCst) >= count
        });
    };
    let tint = |bench: &mut Bench, window| {
        bench.session.set_zoom(window, Zoom::Fit, None);
        bench.settle();
        let at = PagePoint {
            page: bench.session.view(window).expect("the window").page(),
            x: 40.0,
            y: 40.0,
        };
        let Live::Ready(reading) = bench.session.meter_at(window, at) else {
            panic!("a reading");
        };
        format!("{reading:?}")
    };

    // (a) A first opening, the place it is to go to known.
    bench.open(placed, "placed.wrapped", &file);
    bench.settle();
    bench.run(placed, "view.page.next", json!({}));
    bench.session.set_zoom(placed, Zoom::Pixels(300.0), None);
    bench.settle();
    let kept = |bench: &Bench, name: &str| {
        let file = Some(bench.folder.join(name));
        let windows = bench.session.windows_to_reopen(0).windows;
        (windows.into_iter().find(|window| window.file == file)).expect("the window")
    };
    let place = kept(&bench, "placed.wrapped");
    held.store(true, Ordering::SeqCst);
    let made = switches.made.load(Ordering::SeqCst);
    let watch = bench.session.watch(w);
    bench.open(w, "a.wrapped", &file);
    bench.session.restore(w, &place);
    makes(&mut bench, made + 1);
    let begun = bench.session.opening_number(w);
    anew(&mut bench, 80);
    assert_ne!(bench.session.opening_number(w), begun, "it begins again");
    // Who watched it watches on.
    assert_eq!(bench.session.opening_watched(watch), Opening::Runs);
    held.store(false, Ordering::SeqCst);
    bench.settle();
    bench.settle();
    assert_eq!(bench.session.opening_watched(watch), Opening::Shown);
    assert_eq!(bench.message(), None);
    assert_eq!(set_there(&bench, w), set_there(&bench, placed));
    assert_eq!(
        tint(&mut bench, w),
        tint(&mut bench, placed),
        "both by the new settings"
    );
    let of_80 = tint(&mut bench, w);

    // (b) A document made anew twice, the first making held; its name tells no format.
    bench.open(w, "a.odd", &file);
    bench.settle();
    set_by_hand(&mut bench, w);
    let (before, place) = (set_there(&bench, w), kept(&bench, "a.odd"));
    switches.opened.lock().unwrap().clear();
    held.store(true, Ordering::SeqCst);
    let made = switches.made.load(Ordering::SeqCst);
    anew(&mut bench, 50);
    makes(&mut bench, made + 1);
    anew(&mut bench, 40);
    assert_eq!(kept(&bench, "a.odd"), place, "while it is made");
    held.store(false, Ordering::SeqCst);
    bench.settle();
    bench.settle();
    assert_eq!(set_there(&bench, w), before);
    let told = switches.opened.lock().unwrap().clone();
    let of_window: Vec<_> = told.iter().filter(|(of, _)| *of == w.0).collect();
    assert_eq!(of_window, [&(w.0, true)]);
    bench.run(w, "layer.printed", json!({}));
    bench.settle();
    assert_eq!(
        tint(&mut bench, w),
        tint(&mut bench, placed),
        "both by the last settings"
    );
    assert_ne!(tint(&mut bench, w), of_80);

    // (c) A plain PDF opened over it, no poll between.
    bench.open(w, "plain.pdf", &pdf_file());
    anew(&mut bench, 60);
    bench.settle();
    assert_eq!(bench.message(), None);
    assert!(bench.shown(w).expect("a document").made().is_none());
}

/// an ink shown alone that the document made anew does not have is alone no more: the page
/// shows all its inks, not none.
#[test]
fn an_ink_alone_that_is_gone_is_alone_no_more() {
    let (mut bench, _, _) = layered_bench("alone");
    let w = bench.window;
    bench.open(w, "a.wrapped", &wrapped::wrap(b"any"));
    bench.settle();
    bench.run(w, "ink.alone", json!({ "ink": "Varnish" }));
    let alone = |bench: &Bench| {
        let view = bench.session.view(w).expect("the window");
        view.inks().alone().map(str::to_string)
    };
    for (spot, stands) in [(true, Some("Varnish")), (false, None)] {
        bench.run(w, wrapped::REMAKE, json!({ "tint": 30, "spot": spot }));
        bench.settle();
        bench.settle();
        assert_eq!(alone(&bench).as_deref(), stands);
    }
}

/// A DXF of these sections, written `code value`, the pairs a comma apart.
fn dxf(unit: Option<u8>, [tables, blocks, entities]: [&str; 3]) -> Vec<u8> {
    let unit = unit.map_or(String::new(), |unit| format!("9 $INSUNITS,70 {unit},"));
    let text = format!(
        "0 SECTION,2 HEADER,{unit}0 ENDSEC,0 SECTION,2 TABLES,0 TABLE,2 LAYER,{tables}0 ENDTAB,\
         0 ENDSEC,0 SECTION,2 BLOCKS,{blocks}0 ENDSEC,0 SECTION,2 ENTITIES,{entities}0 ENDSEC,0 EOF"
    );
    let pairs = text.split(',').map(|pair| {
        let (code, value) = pair.split_once(' ').expect("a code and its value");
        format!("{code}\n{value}\n")
    });
    pairs.collect::<String>().into_bytes()
}

/// A drawing in inches, 4 by 3 and far from its origin: its sides yellow on the layer Wände, and on the
/// layer Achsen, which is off, a line across the middle.
fn plan() -> Vec<u8> {
    let line = |layer: &str, [x0, y0, x1, y1]: [u32; 4]| {
        let [x0, x1] = [x0, x1].map(|x| 1000 + x);
        let [y0, y1] = [y0, y1].map(|y| 2000 + y);
        format!("0 LINE,8 {layer},10 {x0},20 {y0},11 {x1},21 {y1},")
    };
    let tables = "0 LAYER,2 Wände,70 0,62 2,0 LAYER,2 Achsen,70 0,62 -7,";
    let sides = [[0, 0, 4, 0], [4, 0, 4, 3], [4, 3, 0, 3], [0, 3, 0, 0]];
    let entities = sides.map(|side| line("Wände", side)).concat() + &line("Achsen", [2, 0, 2, 3]);
    dxf(Some(1), [tables, "", &entities])
}

/// The inks at the pixel `x`, `y` of the page's grid and how much of each.
fn inks_at(tiles: &[Arc<Tile>], x: u32, y: u32) -> Vec<(&str, u8)> {
    let within = |at: u32, start: u32, side: u32| (start..start + side).contains(&at);
    let tile = (tiles.iter())
        .find(|tile| {
            let of = tile.region;
            within(x, of.x, of.width) && within(y, of.y, of.height)
        })
        .expect("the tile");
    let at = (y - tile.region.y) * tile.region.width + x - tile.region.x;
    (tile.plates.iter())
        .map(|plate| (plate.name.as_str(), plate.samples[at as usize]))
        .filter(|(_, ink)| *ink > 0)
        .collect()
}

/// a drawing in inches far from its origin opens by View's own extension: the ArtBox is its
/// real size, its layers and their states are the file's, the ground is black ink alone, a line has
/// all the ink of its color, and one of a layer that is off is not there.
#[test]
fn a_drawing_opens_at_its_size_with_its_layers() {
    let mut bench = Bench::wrapped("drawing", &Arc::default());
    let w = bench.window;
    bench.open(w, "plan.DXF", &plan());
    bench.settle();
    assert_eq!(bench.message(), None);
    bench.session.set_zoom(w, Zoom::Pixels(72.0), None);
    bench.settle();

    let view = bench.session.view(w).expect("the window");
    let boxes = view.page_boxes().expect("a page").as_ref();
    let art = boxes.expect("its boxes").art;
    assert!(art.declared);
    // The margin: a twentieth of the 288 pt.
    let edges = [
        (art.rect.left, 14.4),
        (art.rect.top, 14.4),
        (art.rect.right, 14.4 + 288.0),
        (art.rect.bottom, 14.4 + 216.0),
    ];
    for (found, expected) in edges {
        assert!((found - expected).abs() < 0.001, "{:?}", art.rect);
    }

    let layers = bench.session.layers_of(w).expect("the information");
    let states: Vec<_> = (layers.expect("the layers").items.iter())
        .map(|layer| (layer.name.as_deref(), layer.default, layer.counts))
        .collect();
    let expected = [(Some("Wände"), true, true), (Some("Achsen"), false, true)];
    assert_eq!(states, expected);

    let tiles = bench.tiles(w);
    let inks = |x, y| inks_at(&tiles, x, y);
    assert_eq!(inks(80, 100), [("Black", 255)], "the ground");
    assert_eq!(inks(158, 100), [("Black", 255)], "the layer that is off");
    // All of the color's ink: as much as a solid of it has.
    let beside = bench.window();
    let solid = b"1 1 0 rg 0 0 72 72 re f".to_vec();
    let solid = pages_pdf(72.0, 72.0, &[("<< >>".to_string(), solid)]);
    bench.open(beside, "solid.pdf", &solid);
    bench.settle();
    let solid = bench.tiles(beside);
    let yellow = inks_at(&solid, 36, 36);
    assert!(yellow.iter().any(|(name, _)| *name == "Yellow"));
    assert_eq!(inks(14, 100), yellow, "a line in full");
}

/// What View's own extension makes of the drawing `file`.
fn made_of(file: &[u8]) -> Vec<u8> {
    struct Files<'a>(&'a [u8], Vec<u8>);
    impl wire::Reach for Files<'_> {
        fn ask(&mut self, query: wire::Query) -> Result<wire::Answer, wire::Failure> {
            assert!(matches!(query, wire::Query::Settings), "{query:?}");
            Ok(wire::Answer::Settings(json!({})))
        }
        fn read(&mut self, _: u32, at: u64, length: u32) -> Result<Vec<u8>, wire::Failure> {
            Ok(self.0[at as usize..][..length as usize].to_vec())
        }
        fn give(&mut self, bytes: &[u8]) -> Result<(), wire::Failure> {
            self.1.extend(bytes);
            Ok(())
        }
    }
    let mut files = Files(file, Vec::new());
    let request = wire::Request::Make {
        format: "view.dxf".to_string(),
        length: file.len() as u64,
        answer: None,
    };
    (ifpdf_view_dxf::guest().handle(&mut files, request)).expect("the drawing is made");
    files.1
}

/// at a zoom of no whole ppi, a part of the page in view, a drawing is drawn once, one sample
/// to a pixel, at the ppi below, and so is its small picture in Pages; smoothing has nothing to act on,
/// the modes have. The PDF made of it, opened as a PDF, is drawn as any: rough first, then smoothed, at
/// the nearest ppi. A line under 1/256 of the page begins with a point of its own; the Tape Measure
/// finds its ends and its middle, and the axis of a long one.
#[test]
fn a_page_of_lines_is_drawn_once_and_a_pdf_as_ever() {
    const INCH: f64 = 72.0;
    const SIDE: f64 = 30.0 * INCH;
    const MARGIN: f64 = SIDE / 20.0;
    // Points from the drawing's bottom left. A line is short under 1/256 of the page, 9.3 points here;
    // this one is 9 long, 7.2 across and 5.4 up, so at 100 % its ends are out of the middle's way.
    let short = [[400.0, 700.0], [407.2, 705.4]];
    let line = |color: u8, [[x0, y0], [x1, y1]]: [[f64; 2]; 2]| {
        let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|at| at / INCH);
        format!("0 LINE,8 Cuts,62 {color},10 {x0},20 {y0},11 {x1},21 {y1},")
    };
    let (far, half) = (SIDE, SIDE / 2.0);
    let entities = line(1, [[0.0, 0.0], [far, 0.0]])
        + &line(1, [[0.0, 0.0], [0.0, far]])
        + &line(1, [[0.0, far], [far, 0.0]])
        + &line(2, [[far, 0.0], [far, far]])
        + &line(2, [[half, 0.0], [half, far]])
        + &line(1, short);
    let drawing = dxf(Some(1), ["0 LAYER,2 Cuts,70 0,62 7,", "", &entities]);
    let pdf = made_of(&drawing);
    // The short line on the page, the margin added: the point, then the line.
    let point = b"\n508 808 m 508 808 l 508 808 m 515.2 813.4 l S\n";
    assert!(pdf.windows(point.len()).any(|part| part == point));

    let mut bench = Bench::wrapped("lines", &Arc::default());
    let (w, of_pdf) = (bench.window, bench.window());
    bench.open(w, "lines.dxf", &drawing);
    bench.open(of_pdf, "lines.pdf", &pdf);
    bench.settle();
    assert_eq!(bench.message(), None);
    for (window, ppi, lines) in [(w, 81, true), (of_pdf, 82, false)] {
        bench
            .session
            .set_zoom(window, Zoom::Scale(81.9 / 72.0), None);
        let ks = std::cell::RefCell::new(std::collections::BTreeSet::new());
        bench.session.poll(&bench.jobs);
        bench.until("the part is drawn", |session| {
            let view = session.view(window).expect("the window");
            let held = view.held_tiles();
            let own = held.iter().filter(|tile| tile.key.ppi == view.ppi());
            ks.borrow_mut().extend(own.map(|tile| tile.key.k));
            !session.busy()
        });
        let view = bench.session.view(window).expect("the window");
        assert_eq!(view.ppi(), ppi);
        let at_rest = |k| bench.tiles(window).iter().all(|tile| tile.key.k == k);
        if lines {
            assert_eq!(ks.into_inner(), [1].into());
        } else {
            assert!(ks.into_inner().contains(&ROUGH_K) && at_rest(2));
        }
        for (id, available) in [
            ("view.smoothing", !lines),
            ("view.smoothing.set", !lines),
            ("view.wireframe", true),
        ] {
            assert_eq!(bench.session.command_available(window, id), available);
        }
    }

    // The colors of the page in the window and in small: the ground's and the lines' in full, which
    // the plates alone give, for a line's inks are whole there, and mixes of them.
    let colors = |rgba: &[u8]| -> std::collections::BTreeSet<[u8; 4]> {
        rgba.as_chunks::<4>().0.iter().copied().collect()
    };
    bench.session.set_zoom(w, Zoom::Fit, None);
    bench.settle();
    let pictures = bench.session.pictures(w);
    let shown = colors(&pictures.last().expect("the page's picture").rgba);
    let document = bench.shown(w).expect("the drawing").clone();
    let mut full = std::collections::BTreeSet::new();
    for tile in bench.tiles(w) {
        let inks = bench.session.shown_inks(w);
        let whole = EngineRender.composite(&document, &tile, &inks);
        full.extend(colors(&whole.expect("the composite").srgb().rgba));
    }
    assert_eq!(full.len(), 3);
    let whole_and_mixed = |shown: &std::collections::BTreeSet<[u8; 4]>, what: &str| {
        assert!(shown.is_superset(&full), "{what}: {shown:?}");
        assert!(shown.len() > full.len(), "{what}: {shown:?}");
    };
    whole_and_mixed(&shown, "the window");
    bench.run(
        w,
        "window.drawer",
        json!({ "id": ifpdf_view_commands::PAGES, "open": true }),
    );
    bench.session.set_near(
        w,
        ifpdf_view_commands::Near {
            pages: 1..=1,
            cells: 1..=1,
            scale: 1.0,
        },
    );
    let start = Instant::now();
    let small = loop {
        bench.settle();
        if let Some(picture) = small_picture(&bench, w) {
            break picture;
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the page in small"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    whole_and_mixed(&colors(&small.rgba), "Pages");

    bench.run(w, "tool.pick", json!({ "id": "view.tape" }));
    // Shown points, y down.
    let on_page = |[x, y]: [f64; 2]| [x + MARGIN, SIDE + MARGIN - y];
    let [from, to] = short.map(on_page);
    let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
    let axis = on_page([half, 300.0]);
    for scale in [1.0, 23.5] {
        bench.session.set_zoom(w, Zoom::Scale(scale), None);
        bench.settle();
        // By logical pixels: across the short line, whose way is 4 to the right and 3 up.
        for (what, place, [dx, dy]) in [
            ("the first end", from, [-1.0, 1.0]),
            ("the last end", to, [1.0, -1.0]),
            ("the middle", middle, [0.3, 0.4]),
            ("the axis", axis, [3.0, 0.0]),
            ("the axis", axis, [-3.0, 0.0]),
        ] {
            let at = [place[0] + dx / scale, place[1] + dy / scale];
            let found = (bench.session.snap_place(w, at, None))
                .unwrap_or_else(|| panic!("{what} at {scale}: nothing"))
                .at;
            let off = (found[0] - place[0]).hypot(found[1] - place[1]);
            assert!(off < 0.001, "{what} at {scale}: {found:?} for {place:?}");
        }
    }
}

/// The page made of a drawing and the same page opened as a PDF, unsmoothed, in one session, whichever
/// is first: the tiles of the drawing carry its lines, those of the PDF none. Defect: one key for
/// both, so the stepped tiles of the PDF are taken from the cache for the drawing.
#[test]
fn a_drawing_and_its_pdf_share_no_tile() {
    let entities = "0 LINE,8 Cuts,62 1,10 0,20 0,11 4,21 3,";
    let drawing = dxf(Some(1), ["0 LAYER,2 Cuts,70 0,62 7,", "", entities]);
    let pdf = made_of(&drawing);
    for drawing_first in [false, true] {
        let mut bench = Bench::wrapped("apart", &Arc::default());
        let (w, of_pdf) = (bench.window, bench.window());
        bench.run(of_pdf, "view.smoothing.set", json!({ "mode": "off" }));
        let mut files = [(of_pdf, "a.pdf", &pdf), (w, "a.dxf", &drawing)];
        if drawing_first {
            files.reverse();
        }
        for (window, name, bytes) in files {
            bench.open(window, name, bytes);
            bench.settle();
        }
        for (window, lines) in [(w, true), (of_pdf, false)] {
            let tiles = bench.tiles(window);
            assert!(tiles.iter().all(|tile| tile.key.k == 1));
            assert!(
                tiles.iter().all(|tile| tile.lines.is_some() == lines),
                "the drawing first: {drawing_first}, lines: {lines}"
            );
        }
    }
}

/// the section Layers is a drawing's alone: not a PDF's, nor that of a PDF an extension
/// makes of another file; its fold is kept meanwhile. Each document has its layers in one place.
#[test]
fn the_layers_of_a_drawing_have_a_section() {
    let drawing = "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n200\n21\n100\n\
                   0\nENDSEC\n0\nEOF\n";
    let mut bench = Bench::wrapped("drawing-section", &Arc::default());
    let w = bench.window;
    let pdf = layers_pdf();
    let wrapped = wrapped::wrap(&pdf);
    let section = |bench: &Bench| {
        let layout = &bench.session.arrangement(w).expect("its frame").layout;
        let panels = bench.session.panels();
        let shown = visible_sections(layout, panels, bench.session.holding(w));
        let spec = panels.iter().find(|spec| spec.id == "view.layers");
        let counted = bench.session.has_section(spec.expect("the section"), w);
        let shown = shown.iter().any(|spec| spec.id == "view.layers");
        assert_eq!(
            shown, counted,
            "where it is shown and where the menus have it"
        );
        shown
    };
    let rows = |bench: &mut Bench, panel: &str| {
        let all = 0..u32::MAX;
        let near = ifpdf_view_commands::RowsNear {
            panel: panel.to_string(),
            id: "tree".to_string(),
            ranges: vec![all],
        };
        bench.session.set_rows_near(w, near);
        let content = format!("{:?}", bench.section(w, panel));
        content.contains("layer.visible")
    };
    let fold = json!({ "id": "view.layers", "folded": true });
    bench.run(w, "window.section.fold", fold);
    for (name, bytes, lines) in [
        ("a.pdf", pdf.as_slice(), false),
        ("a.dxf", drawing.as_bytes(), true),
        ("a.wrapped", &wrapped, false),
        ("a.pdf", &pdf, false),
    ] {
        bench.open(w, name, bytes);
        bench.settle();
        assert_eq!(section(&bench), lines, "{name}");
        assert_eq!(rows(&mut bench, "view.objects"), !lines, "{name}");
        if lines {
            assert!(rows(&mut bench, "view.layers"), "{name}");
        }
        let layout = &bench.session.arrangement(w).expect("its frame").layout;
        let kept = layout.section("view.layers").expect("its place");
        assert!(kept.folded, "{name}");
    }
}

/// The document of a page of lines alone.
fn lines_document(pdf: Vec<u8>) -> ifpdf_view_document::Document {
    let made = ifpdf_view_document::MadeOf {
        id: "view.dxf".to_string(),
        format: "DXF".to_string(),
        bytes: 0,
        hash: [1; 32],
        hash_time: Duration::ZERO,
        time: Duration::ZERO,
        lines: true,
    };
    ifpdf_view_document::Document::open_made(pdf, made).expect("the page opens")
}

/// A hatch over the rectangle `[x0, y0, x1, y1]`: `head` before its loop, `more` after it.
fn hatch(head: &str, [x0, y0, x1, y1]: [f64; 4], more: &str) -> String {
    format!(
        "0 HATCH,8 0,62 8,10 0,20 0,{head},91 1,92 2,72 0,73 1,93 4,10 {x0},20 {y0},10 {x1},20 {y0},\
         10 {x1},20 {y1},10 {x0},20 {y1},97 0,75 0,76 1,{more}98 0,"
    )
}

/// The frame of [`hatched`], millimeters, its two dense areas and the one of five lines.
const FRAME: [f64; 4] = [0.0, 0.0, 187.0, 84.0];
const CROSSED: [f64; 4] = [10.0, 10.0, 74.0, 74.0];
const BROKEN: [f64; 4] = [84.0, 10.0, 148.0, 74.0];
const FEW: [f64; 4] = [158.0, 10.0, 177.0, 29.0];
const SOLID: [f64; 4] = [158.0, 40.0, 170.0, 50.0];
const NAMED: [f64; 4] = [158.0, 60.0, 170.0, 70.0];

/// A drawing in millimeters: a frame of lines and in it five hatches: lines 1 mm apart at 45 and at 135
/// degrees through the middle of the area; lines 4/3 mm apart, each a dash of 2/3 mm, another and a
/// dot, with a gap of 1/3 mm after each; five lines; a solid; one by its name alone.
fn hatched() -> ifpdf_view_document::Document {
    const HALF: f64 = std::f64::consts::FRAC_1_SQRT_2;
    let [middle, third] = [42.0, 1.0 / 3.0];
    let crossed = format!(
        "78 2,53 45,43 {middle},44 {middle},45 -{HALF},46 {HALF},79 0,\
         53 135,43 {middle},44 {middle},45 -{HALF},46 -{HALF},79 0,"
    );
    let [dash, first] = [2.0 * third, BROKEN[1] + 2.0 * third];
    let broken = format!(
        "78 1,53 0,43 {},44 {first},45 0,46 {},79 6,49 {dash},49 -{third},49 {dash},49 -{third},49 0,\
         49 -{third},",
        BROKEN[0],
        4.0 * third
    );
    let few = format!("78 1,53 0,43 0,44 {},45 0,46 4,79 0,", FEW[1] + 1.5);
    let [x0, y0, x1, y1] = FRAME;
    let sides = [
        [x0, y0, x1, y0],
        [x1, y0, x1, y1],
        [x1, y1, x0, y1],
        [x0, y1, x0, y0],
    ];
    let frame =
        sides.map(|[x0, y0, x1, y1]| format!("0 LINE,8 0,62 8,10 {x0},20 {y0},11 {x1},21 {y1},"));
    let entities = [
        frame.concat(),
        hatch("70 0", CROSSED, &crossed),
        hatch("70 0", BROKEN, &broken),
        hatch("70 0", FEW, &few),
        hatch("70 1", SOLID, ""),
        hatch("70 0", NAMED, ""),
    ];
    lines_document(made_of(&dxf(Some(4), ["", "", &entities.concat()])))
}

/// The margin round the drawing of [`hatched`], millimeters.
const AROUND: f64 = 187.0 / 20.0;

/// at every zoom and width the lines of a hatch leave two thirds of its area free, all of
/// them stand where they fit, the middle one always, and the lines of the drawing are whole. Defects:
/// a flat dark area; an empty one; the ranks told in another unit than the drawer reads, or by another
/// tag; a dashed pattern that a thick line closes.
#[test]
fn a_dense_hatch_leaves_the_ground() {
    let document = hatched();
    // Pixels a millimeter: 0.3, 1, 3 and 12.
    for (ppi, width, thinned) in [
        (8, 1, [true, true]),
        (25, 1, [true, true]),
        (75, 1, [true, false]),
        (305, 1, [false, false]),
        (305, 4, [true, false]),
    ] {
        let what = format!("{ppi} ppi, the width {width}");
        let raster = EngineRender.raster(&document, 1, ppi).expect("the raster");
        let page = Region {
            x: 0,
            y: 0,
            width: raster.0,
            height: raster.1,
        };
        let mut shares = vec![0; (raster.0 * raster.1) as usize];
        for tile in lines_tiles_as(&document, ppi, page, LineWeight::new(width)) {
            let of = tile.region;
            let rows = tile
                .lines
                .as_ref()
                .expect("the lines")
                .share
                .chunks(of.width as usize);
            for (y, row) in (of.y..).zip(rows) {
                let from = (y * raster.0 + of.x) as usize;
                shares[from..from + row.len()].copy_from_slice(row);
            }
        }
        let pixel = f64::from(ppi) / 25.4;
        let place = |[x, y]: [f64; 2]| {
            [
                (x + AROUND) * pixel,
                f64::from(raster.1) - (y + AROUND) * pixel,
            ]
        };
        let share = |at: [f64; 2]| {
            let [x, y] = place(at).map(|v| v as u32);
            shares[(y * raster.0 + x) as usize]
        };
        // The rows and columns whose middles lie in an area.
        let within = |[x0, y0, x1, y1]: [f64; 4]| {
            let ([left, top], [right, bottom]) = (place([x0, y1]), place([x1, y0]));
            [[left, right], [top, bottom]].map(|side| {
                let [from, to] = side.map(|v| (v - 0.5).ceil() as u32);
                from..to
            })
        };

        let [x0, y0, x1, y1] = FRAME;
        for part in (0..=100).map(|part| f64::from(part) / 100.0) {
            let (x, y) = (x0 + (x1 - x0) * part, y0 + (y1 - y0) * part);
            for at in [[x, y0], [x, y1], [x0, y], [x1, y]] {
                assert_eq!(share(at), u8::MAX, "{what}: the frame at {at:?}");
            }
        }
        for (name, area, thinned) in [
            ("crossed", CROSSED, thinned[0]),
            ("broken", BROKEN, thinned[1]),
        ] {
            let [columns, rows] = within(area);
            let count = columns.len() * rows.len();
            let sum: f64 = rows
                .flat_map(|y| columns.clone().map(move |x| y * raster.0 + x))
                .map(|at| f64::from(shares[at as usize]) / 255.0)
                .sum();
            let covered = sum / count as f64;
            let least = if thinned { 0.1 } else { 0.0 };
            assert!(
                (least..=0.35).contains(&covered),
                "{what}: {name} covered by {covered}"
            );
        }
        if ppi == 8 {
            let [columns, rows] = within(FEW);
            let x = columns.start.midpoint(columns.end);
            let full = rows.filter(|y| shares[(y * raster.0 + x) as usize] == u8::MAX);
            assert_eq!(full.count(), 1, "{what}: of five lines the middle one");
        }
        let lines = |y: i32| BROKEN[1] + (2.0 + 4.0 * f64::from(y)) / 3.0;
        if ppi == 305 {
            // In the middle of the first dash, and of the gap after it.
            for y in (0..48).map(lines) {
                let [dash, gap] = [1.0 / 3.0, 5.0 / 6.0].map(|x| share([BROKEN[0] + x, y]));
                assert!(dash > 0 && gap == 0, "{what}: {dash} and {gap} at {y}");
            }
        }
        if ppi == 305 && width == 1 {
            // Halfway between two lines of the other family.
            let middle = CROSSED[0].midpoint(CROSSED[2]);
            for line in (-44..=44).map(f64::from) {
                for way in [1.0, -1.0] {
                    let [along, up] = [0.5 - line, 0.5 + line].map(|v| v * 0.5_f64.sqrt());
                    let at = [middle + along * way, middle + up];
                    assert!(share(at) > 0, "{what}: the line {line} at {at:?}");
                }
            }
        }
    }
}

/// the Tape Measure and the Gauge find the frame, the edge of a solid hatch, the outline
/// of one without a pattern and the ground, and no line of a pattern. Defects: a measure that ends at a
/// line of a hatch; a solid or an outline that cannot be measured.
#[test]
fn the_tools_pass_over_a_pattern() {
    let painted = Painted::new(&hatched(), 1, &LayerChoice::default(), &Cancel::new());
    let area = [-1.0, -1.0, 1000.0, 1000.0];
    let edges = painted.expect("the walk").edges(
        area,
        0.01,
        Strokes::Middle,
        &["Black"],
        &mut u64::MAX.clone(),
        None,
    );
    let found: Vec<(bool, [f64; 4])> = (edges.expect("the edges").expect("no bound").iter())
        .map(|edge| {
            let side = |axis: usize, pick: fn(f64, f64) -> f64| {
                let all = edge.points.iter().map(|point| point[axis]);
                all.reduce(pick).expect("a point") * 25.4 / 72.0 - AROUND
            };
            let [low, high] = [f64::min, f64::max];
            (
                edge.stroke,
                [side(0, low), side(1, low), side(0, high), side(1, high)],
            )
        })
        .collect();
    let [x0, y0, x1, y1] = FRAME;
    let expected = [
        (false, [x0 - AROUND, y0 - AROUND, x1 + AROUND, y1 + AROUND]),
        (false, SOLID),
        (true, NAMED),
        (true, [x0, y0, x1, y0]),
        (true, [x1, y0, x1, y1]),
        (true, [x0, y1, x1, y1]),
        (true, [x0, y0, x0, y1]),
    ];
    let near = |a: &[f64; 4], b: &[f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001);
    let same = found.len() == expected.len()
        && (found.iter().zip(&expected)).all(|(a, b)| a.0 == b.0 && near(&a.1, &b.1));
    assert!(same, "{found:?}");
}

/// The tiles of `region` of page 1, by a call of their own.
fn lines_tiles(
    document: &ifpdf_view_document::Document,
    ppi: u32,
    region: Region,
) -> Vec<Arc<Tile>> {
    lines_tiles_as(document, ppi, region, LineWeight::default())
}

fn lines_tiles_as(
    document: &ifpdf_view_document::Document,
    ppi: u32,
    region: Region,
    lines: LineWeight,
) -> Vec<Arc<Tile>> {
    let request = PlatesRequest {
        page: 1,
        ppi,
        region,
        max_k: 1,
        kept: None,
        drawn: Drawn {
            lines,
            ..Drawn::default()
        },
        cancel: Cancel::new(),
        spots: None,
        ceiling: 1,
        rough: false,
    };
    let tiles = EngineRender.plates(document, &request).expect("the tiles");
    tiles.into_iter().map(Arc::new).collect()
}

/// a text set to end on a point ends there on the page, so the widths View writes are
/// those of the letters the engine draws; and each name of a font is drawn by the stand-in that View
/// laid the text out for, one that is a name of the engine's own table too.
#[test]
fn the_letters_are_as_wide_as_measured() {
    // The font; the letters drawn; the capitals of their font and the space right of its `±`, in
    // units of 1/2048.
    let fonts = [
        ("COURIER.SHX", "LiberationMono-Regular.ttf", 1349.0, 118.0),
        ("Symbol", "LiberationSans-Regular.ttf", 1409.0, 64.0),
        (
            "Times New Roman.shx",
            "LiberationSerif-Regular.ttf",
            1341.0,
            86.0,
        ),
    ];
    let height = 10.0;
    let (mut styles, mut entities) = (
        String::new(),
        "0 LINE,8 0,62 8,10 0,20 0,11 100,21 0,".to_string(),
    );
    for (i, (font, ..)) in fonts.iter().enumerate() {
        styles += &format!("0 STYLE,2 S{i},3 {font},");
        let y = 20 * (i + 1);
        entities += &format!(
            "0 TEXT,8 0,62 8,1 HÄжΩ±,7 S{i},10 0,20 0,11 100,21 {y},40 {height},72 2,73 0,"
        );
    }
    let document = lines_document(made_of(&dxf(Some(4), [&styles, "", &entities])));
    let painted = Painted::new(&document, 1, &LayerChoice::default(), &Cancel::new());
    let painted = painted.expect("the walk");
    let area = [-1.0, -1.0, 1000.0, 1000.0];
    let edges = painted.edges(
        area,
        0.01,
        Strokes::Middle,
        &["Black"],
        &mut u64::MAX.clone(),
        None,
    );
    let edges = edges.expect("the edges").expect("no bound");
    let right = |object: Option<u32>| {
        (edges
            .iter()
            .filter(|edge| object.map_or(edge.stroke, |of| edge.object == of)))
        .flat_map(|edge| edge.points.iter().map(|point| point[0]))
        .fold(f64::MIN, f64::max)
    };
    let point = right(None);
    let mut texts: Vec<u32> = (edges.iter().filter(|edge| !edge.stroke && edge.object > 0))
        .map(|edge| edge.object)
        .collect();
    texts.dedup();
    assert_eq!(texts.len(), fonts.len());
    let height = height * 72.0 / 25.4;
    for (text, (font, _, capitals, bearing)) in texts.into_iter().zip(fonts) {
        let end = right(Some(text)) + bearing * height / capitals;
        assert!(
            (end - point).abs() < 0.05 * height,
            "{font}: {end} for {point}"
        );
    }

    let info = document.info(&Cancel::new());
    let found: Vec<_> = (info.fonts().expect("the fonts").iter())
        .map(|font| {
            (
                font.name.as_deref(),
                font.embedded,
                font.substitute.as_deref(),
            )
        })
        .collect();
    let names = ["courier", "symbol", "times new roman"];
    let expected = names
        .iter()
        .zip(fonts)
        .map(|(name, (_, drawn, ..))| (Some(*name), false, Some(drawn)));
    assert_eq!(found, expected.collect::<Vec<_>>());
}





#[test]
fn tiles_of_a_drawing_meet() {
    let line = |color: u8, ends: [f64; 4]| {
        let [x0, y0, x1, y1] = ends;
        let [x0, y0, x1, y1] = [x0 - 24.0, 424.0 - y0, x1 - 24.0, 424.0 - y1].map(|v| v / 72.0);
        format!("0 LINE,8 Cuts,62 {color},10 {x0},20 {y0},11 {x1},21 {y1},")
    };
    let edge = f64::from(TILE_SIDE);
    let entities = line(1, [24.0, 24.0, 504.0, 24.0])
        + &line(1, [24.0, 424.0, 504.0, 424.0])
        + &line(2, [30.0, edge - 0.5, 150.0, edge - 0.5])
        + &line(3, [160.0, edge, 250.0, edge])
        + &line(4, [262.0, 100.0, 480.0, 390.0]);
    let pdf = made_of(&dxf(Some(1), ["0 LAYER,2 Cuts,70 0,62 7,", "", &entities]));
    let document = lines_document(pdf);
    let raster = EngineRender.raster(&document, 1, 72).expect("the raster");
    assert_eq!(raster, (528, 448));
    let asked = |region: Region| lines_tiles(&document, 72, region);
    let whole = asked(Region {
        x: 0,
        y: 0,
        width: raster.0,
        height: raster.1,
    });
    assert_eq!(whole.len(), 6);
    for tile in &whole {
        assert!(tile.lines.is_some());
        let alone = asked(tile.region);
        let at = (tile.key.column, tile.key.row);
        assert!(alone == std::slice::from_ref(tile), "the tile {at:?} alone");
    }
    // The line on the edge: full in one row of the two tiles that meet there, an eighth beside it.
    let share = |x: u32, y: u32| {
        let within = |at: u32, start: u32, side: u32| (start..start + side).contains(&at);
        let tile = whole.iter().find(|tile| {
            let of = tile.region;
            within(x, of.x, of.width) && within(y, of.y, of.height)
        });
        let tile = tile.expect("a tile");
        let at = (y - tile.region.y) * tile.region.width + x - tile.region.x;
        tile.lines.as_ref().expect("the lines").share[at as usize]
    };
    let across = [-2_i32, -1, 0, 1, 2].map(|row| share(200, TILE_SIDE.saturating_add_signed(row)));
    assert_eq!(across, [0, 32, 255, 32, 0]);
    let beside = [-3_i32, -2, -1, 0, 1].map(|row| share(90, TILE_SIDE.saturating_add_signed(row)));
    assert_eq!(beside, [0, 32, 255, 32, 0]);
}

/// dashes of 6 mm with gaps of 4, from the drawing to the tiles. A gap has the inks of what
/// lies under the line: the ground, or a line painted before; a dash those of its own line, as the
/// same drawing has them with its types left out, whose inks are the picture's. A tile alone is
/// the tile of the whole page.
#[test]
fn a_dashed_line_shows_what_its_gaps_leave() {
    const PPI: u32 = 288;
    const PIXEL: f64 = 25.4 / PPI as f64;
    // Color 8 is a gray, of black ink alone; the others are red, green and blue.
    let line = |color: u8, line_type: &str, [x0, y0, x1, y1]: [i32; 4]| {
        format!("0 LINE,8 0,62 {color},{line_type}10 {x0},20 {y0},11 {x1},21 {y1},")
    };
    let dashed = "6 Cutting,";
    let entities = line(5, "", [-10, 10, 110, 10])
        + &line(8, "", [45, -5, 45, 5])
        + &line(1, dashed, [0, 0, 100, 0])
        + &line(1, dashed, [0, 10, 100, 10])
        + &line(3, dashed, [0, 20, 80, 80]);
    let types = "0 LTYPE,2 Cutting,49 6,49 -4,";
    let [document, solid] =
        [types, ""].map(|types| lines_document(made_of(&dxf(Some(4), [types, "", &entities]))));
    let raster = EngineRender.raster(&document, 1, PPI).expect("the raster");
    let page = Region {
        x: 0,
        y: 0,
        width: raster.0,
        height: raster.1,
    };
    let [whole, picture] = [&document, &solid].map(|of| lines_tiles(of, PPI, page));
    // The page is the drawing, 120 by 85 mm, with a margin of 6 round it.
    let at = |tiles: &[Arc<Tile>], [x, y]: [f64; 2]| -> Vec<(String, u8)> {
        let [x, y] = [x + 16.0, 86.0 - y].map(|mm| (mm * f64::from(PPI) / 25.4) as u32);
        let inks = inks_at(tiles, x, y).into_iter();
        inks.map(|(name, ink)| (name.to_string(), ink)).collect()
    };
    let ground = at(&whole, [60.0, 40.0]);
    assert_eq!(ground, [("Black".to_string(), 255)]);
    let slanted = |along: f64| [along * 0.8, 20.0 + along * 0.6];
    let [red, green, blue, gray] =
        [[50.0, 0.0], slanted(50.0), [-5.0, 10.0], [45.0, 3.0]].map(|place| at(&picture, place));
    let inks = [&ground, &red, &green, &blue, &gray];
    for (i, one) in inks.iter().enumerate() {
        assert!(!inks[..i].contains(one), "two of {inks:?}");
    }
    // Ten periods on each line, so ten gaps, in every tile the lines pass.
    let mut places = vec![
        ("the line below, past the dashed", [-5.0, 10.0], &blue),
        ("the upright line", [45.0, 3.0], &gray),
    ];
    for ten in 0..10 {
        let gap = f64::from(10 * ten + 5);
        let under = if gap == 45.0 { &gray } else { &ground };
        places.extend([
            ("a gap", [gap, 0.0], under),
            ("a gap, slanted", slanted(gap), &ground),
            ("a gap over a line", [gap, 10.0], &blue),
        ]);
        // The first dash and the last are half as long.
        for dash in [gap - 4.0, gap + 4.0] {
            places.extend([
                ("a dash", [dash, 0.0], &red),
                ("a dash, slanted", slanted(dash), &green),
                ("a dash over a line", [dash, 10.0], &red),
                ("the edge of a dash over a line", [dash, 10.0 + PIXEL], &red),
            ]);
        }
    }
    for (what, place, expected) in places {
        assert_eq!(&at(&whole, place), expected, "{what} at {place:?}");
    }
    assert!(whole.len() > 1);
    for tile in &whole {
        let alone = lines_tiles(&document, PPI, tile.region);
        let at = (tile.key.column, tile.key.row);
        assert!(alone == std::slice::from_ref(tile), "the tile {at:?} alone");
    }
}

/// The picture of page 1 in the Pages drawer.
fn small_picture(bench: &Bench, window: WindowId) -> Option<Arc<ifpdf_view_drawing::ViewImage>> {
    let of = |item: Content| match item {
        Content::Own(own) => match ViewKind::of(&own) {
            Some(ViewKind::Thumbnails(pages)) => Some(pages.clone()),
            _ => None,
        },
        _ => None,
    };
    let pages = match bench.section(window, ifpdf_view_commands::PAGES) {
        Content::List(items) => items.into_iter().find_map(of),
        content => of(content),
    };
    let mut pictures = pages.expect("the pages in small").pictures.into_iter();
    pictures.find_map(|(page, picture)| (page == 1).then_some(picture))
}

/// the background chosen in the drawings' own tab shows at once in both windows of an open
/// drawing, where the zoom, the place, the layers and the held line stay, and in the next one opened.
#[test]
fn a_drawing_follows_its_background() {
    let mut bench = Bench::wrapped("background", &Arc::default());
    let (w, beside, next) = (bench.window, bench.window(), bench.window());
    let black: Vec<(String, u8)> = vec![("Black".to_string(), 255)];
    let ground = |bench: &mut Bench, window| {
        (bench.session).set_zoom(window, Zoom::Pixels(72.0), None);
        bench.settle();
        let tiles = bench.tiles(window);
        [[80, 100], [158, 100]].map(|[x, y]| {
            let inks = inks_at(&tiles, x, y).into_iter();
            inks.map(|(name, ink)| (name.to_string(), ink))
                .collect::<Vec<_>>()
        })
    };
    let tab = |bench: &Bench| {
        let tab = (bench.session.settings_pages().pop())
            .expect("the page")
            .tab;
        assert_eq!(tab.id(), "dxf.background");
        let Content::List(rows) = bench.session.settings_content(tab, None) else {
            panic!("the rows");
        };
        let Some(Content::Setting { control, .. }) = rows.into_iter().next() else {
            panic!("a row");
        };
        let Content::Choice {
            options, chosen, ..
        } = *control
        else {
            panic!("a choice");
        };
        (options, chosen)
    };
    bench.open(w, "plan.dxf", &plan());
    bench.settle();
    assert_eq!(ground(&mut bench, w), [black.clone(), black]);
    let line = json!({ "page": 1, "from_x": 20, "from_y": 20, "to_x": 200, "to_y": 20 });
    bench.run(w, "tool.pick", json!({ "id": "view.tape" }));
    bench.run(w, "tape.set", line);
    let stands = |bench: &Bench| {
        let layers = bench.session.view(w).expect("the window").layers().clone();
        let mut overlay = Overlay::default();
        let tool = bench.registrar.make_tool("view.tape").expect("the tape");
        tool.overlay(&ToolView::new(&bench.session, w), &mut overlay);
        assert!(!overlay.marks.is_empty(), "the held line");
        format!("{layers:?}, {:?}", overlay.marks)
    };
    let before = stands(&bench);
    assert_eq!(tab(&bench).1, Some(0));

    bench.open(beside, "plan.dxf", &plan());
    bench.settle();
    let corner = Some([700.0, 500.0]);
    (bench.session).set_zoom(beside, Zoom::Pixels(300.0), corner);
    let places = |bench: &Bench| {
        [w, beside].map(|window| {
            let view = bench.session.view(window).expect("the window");
            (view.zoom(), view.origin())
        })
    };
    let placed = places(&bench);

    let (options, _) = tab(&bench);
    let (_, white) = &options[1];
    bench.run(w, &white.id, white.settings.clone());
    bench.settle();
    assert_eq!(tab(&bench).1, Some(1));
    assert_eq!(places(&bench), placed);
    for window in [w, beside] {
        assert_eq!(
            ground(&mut bench, window),
            [vec![], vec![]],
            "the bare page"
        );
    }
    assert_eq!(stands(&bench), before);
    bench.open(next, "next.dxf", &plan());
    bench.settle();
    assert_eq!(
        ground(&mut bench, next),
        [vec![], vec![]],
        "the next drawing"
    );
}

/// a drawing with no unit and with each thing that is not shown, or is shown otherwise, says
/// so by the level it matters; one that cannot be opened says why. Every text is there in both
/// languages.
#[test]
fn a_drawing_tells_what_is_not_shown() {
    use wire::Level::{self, Error, Note, Warning};
    let mut bench = Bench::wrapped("drawing-told", &Arc::default());
    let w = bench.window;
    // The words of a text or a failure, with what was put into them.
    let words = |bench: &Bench, key: &TextKey, args: &[(&'static str, String)]| {
        let texts = bench.registrar.text_tables();
        let [en, ru] = [Language::ENGLISH, Language::RUSSIAN]
            .map(|language| texts.get(&language, key, args).expect("its words"));
        assert_ne!(en, ru, "{key:?}");
        for (_, value) in args {
            assert!(en.contains(value) && ru.contains(value), "{en} / {ru}");
        }
    };

    let line = "0 LINE,8 0,10 0,20 0,11 9,21 0,";
    let blocks = format!(
        "0 BLOCK,2 AWAY,70 4,0 ENDBLK,0 BLOCK,2 ROUND,70 0,{line}0 INSERT,8 0,2 ROUND,0 ENDBLK,\
         0 BLOCK,2 INNER,70 1,{line}0 LEADER,8 0,0 POINT,8 0,10 0,20 0,0 ENDBLK,"
    );
    let square = [0.0, 0.0, 9.0, 9.0];
    let entities = [
        line,
        "0 LINE,8 0,6 DASHED,10 0,20 5,11 9,21 5,",
        "0 LINE,8 0,10 1,20 1,11 1,21 1,",
        // A letter the stand-ins lack, one in a private place; a text of no point; no block. A type may
        // be in small letters.
        "0 text,8 0,10 0,20 0,40 1,1 A\u{e000},0 LEADER,8 0,0 TEXT,8 0,1 B,",
        "0 DIMENSION,8 0,2 NOWHERE,0 ATTDEF,8 0,10 0,20 0,40 1,1 C,",
        "0 DIMENSION,8 0,2 INNER,",
        "0 CIRCLE,8 0,10 0,20 0,40 5,210 1,220 0,230 0,",
        "0 LINE,8 0,67 1,10 0,20 0,11 9,21 9,",
        "0 SPLINE,8 0,71 3,11 0,21 0,11 5,21 5,",
        "0 SPLINE,8 0,71 3,10 0,20 0,",
        "0 INSERT,8 0,2 AWAY,0 INSERT,8 0,2 NOWHERE,0 INSERT,8 0,2 ROUND,",
        // By the name alone, a gradient, a damaged one, and lines without number.
        &hatch("70 0", square, ""),
        &hatch("70 1", square, "").replace("98 0,", "98 0,450 1,"),
        "0 HATCH,8 0,70 1,91 1,",
        &hatch("70 0", square, "78 1,53 0,43 0,44 0,45 0,46 1e-9,79 0,").repeat(3),
    ]
    .concat();
    bench.open(w, "a.dxf", &dxf(None, ["", &blocks, &entities]));
    bench.settle();
    assert_eq!(bench.message(), None);
    let Content::List(rows) = bench.section(w, "view.messages") else {
        panic!("a list");
    };
    let mut level = Note;
    let mut told: Vec<(Level, String)> = Vec::new();
    for row in &rows {
        match row.told() {
            Content::Row { items, .. } => {
                let sign = items.iter().find_map(|item| match item {
                    Content::Mark { level, .. } => Some(*level),
                    _ => None,
                });
                level = sign.unwrap_or(level);
            }
            Content::Whole(text) => {
                let (key, args) = match text {
                    Text::Message { key, args } => (key, args.as_slice()),
                    Text::Key(key) => (key, &[][..]),
                    text => panic!("{text:?}"),
                };
                words(&bench, key, args);
                let args: String = args.iter().map(|(_, value)| format!(" {value}")).collect();
                told.push((std::mem::replace(&mut level, Note), key.id.clone() + &args));
            }
            _ => {}
        }
    }
    let expected = [
        (Error, "remark-dxf-plane 1"),
        (Error, "remark-dxf-external AWAY"),
        (Error, "remark-dxf-missing NOWHERE"),
        (Error, "remark-dxf-cycle ROUND"),
        (Error, "remark-dxf-splines 2"),
        (Error, "remark-dxf-dimensions 1"),
        (Warning, "remark-dxf-unit"),
        (Warning, "remark-dxf-skipped LEADER 2"),
        (Warning, "remark-dxf-skipped ATTDEF 1"),
        (Warning, "remark-dxf-aside 2"),
        (Warning, "remark-dxf-hatches-outline 2"),
        (Warning, "remark-dxf-hatches-many 3"),
        (Warning, "remark-dxf-letters-missing 1"),
        (Note, "remark-dxf-zero 1"),
        (Note, "remark-dxf-paper 1"),
        (Note, "remark-dxf-type-unread DASHED"),
        (Note, "remark-dxf-letters"),
    ];
    assert_eq!(
        told,
        expected.map(|(level, text)| (level, text.to_string()))
    );

    // The words of the question about a drawing's unit, and of what is told after an answer.
    for key in [
        "dxf-unit-title",
        "dxf-unit-unsaid",
        "dxf-unit-mm",
        "dxf-unit-cm",
        "dxf-unit-in",
        "dxf-unit-ft",
        "dxf-unit-m",
        "dxf-unit-scale",
        "dxf-unit-scale-about",
        "error-dxf-unit",
        "error-dxf-unit-large",
        "remark-note",
    ] {
        words(&bench, &TextKey::message(key), &[]);
    }
    for unit in ["mm", "cm", "in", "ft", "m"] {
        // `$unit` is a key and no word, and `$scale` has a comma in Russian: not looked for.
        let texts = bench.registrar.text_tables();
        let args = [("unit", unit.to_string()), ("scale", "0.5".to_string())];
        for (key, args) in [
            ("remark-dxf-unit-taken", &args[..1]),
            ("remark-dxf-unit-scaled", &args[..]),
        ] {
            let [en, ru] = [Language::ENGLISH, Language::RUSSIAN]
                .map(|language| texts.get(&language, &TextKey::message(key), args));
            assert_ne!(en.expect("its words"), ru.expect("its words"), "{key}");
        }
    }

    const LONG: &str = "0 LINE,8 0,10 0,20 0,11 70600,21 0,";
    let of = |blocks: &str, entities: &str| dxf(Some(4), ["", blocks, entities]);
    let many = "0 INSERT,8 0,2 ONE,70 32767,71 32767,44 1,45 1,";
    let cases = [
        ("dxf.not", b"no drawing at all".to_vec()),
        (
            "dxf.broken",
            b"0\nSECTION\n2\nENTITIES\nxx\nLINE\n".to_vec(),
        ),
        (
            "dxf.broken-at",
            b"AutoCAD Binary DXF\r\n\x1a\x00\x00\x00SECTION\x00\x50\x00\x01\x00".to_vec(),
        ),
        (
            "dxf.large",
            of(&format!("0 BLOCK,2 ONE,70 0,{line}0 ENDBLK,"), many),
        ),
        ("dxf.far", of("", LONG)),
        ("dxf.far-unit", dxf(None, ["", "", LONG])),
        ("dxf.empty", of("", "0 TEXT,8 0,1 A,")),
    ];
    for (code, bytes) in cases {
        bench.open(w, "b.dxf", &bytes);
        bench.settle();
        let error = bench.message().unwrap_or_else(|| panic!("{code}: opened"));
        assert_eq!(error.code, code, "{error}");
        words(&bench, &TextKey::error(error.code), &error.args);
        let line = (code == "dxf.broken").then_some("5");
        let byte = (code == "dxf.broken-at").then_some("32");
        assert_eq!((error.get("line"), error.get("byte")), (line, byte));
    }
}

/// while the PDF of another file is made in a window, the log keeps the action of its
/// opening apart from those of the document shown.
#[test]
fn a_making_leaves_the_log_to_the_document_shown() {
    let switches: Arc<wrapped::Switches> = Arc::default();
    let pdf = pdf_file();
    let returns = held_making(&switches, &pdf);
    let mut bench = Bench::wrapped("log", &switches);
    let logs = bench.folder.join("logs");
    bench.session.set_log_folder(Some(logs.clone()));
    let w = bench.window;
    // Every job of the window has ended but for the making.
    let drained = |session: &Session| {
        let count = |name: &str| {
            let events = session.timing().events();
            events.iter().filter(|event| event.name == name).count()
        };
        *session.view(w).expect("the window").state() == DrawState::Idle
            && count("job") == count("job.end") + 1
    };
    let begun = |bench: &mut Bench, name: &str, makings: usize| {
        bench.open(w, name, &wrapped::wrap(&pdf_file()));
        // Wished while the file is read: the document shown is turned as the making begins.
        bench.run(w, "view.media", json!({}));
        bench.until("the making begins", |_| {
            switches.made.load(Ordering::SeqCst) == makings
        });
        last_action(&bench.session, "file.open")
    };
    bench.open(w, "a.pdf", &marked_sheet_pdf());
    bench.settle();
    let plain = log_name(&bench, w);
    bench.run(w, "view.zoom.set", json!({ "scale": 16.0 }));
    bench.settle();
    let now = Instant::now();
    (bench.session).frame_drawn(w, (now, now), Parts::default(), None, Atlas::default());

    // (a) What the area asks for is the shown document's, not the opening's.
    let opening = begun(&mut bench, "b.wrapped", 1);
    assert!(bench.shown(w).expect("a.pdf").shows_media());
    let pushed = bench.session.timing().pushed();
    bench.session.set_area(w, 1500.0, 1300.0, 1.0);
    bench.until("the greater area", drained);
    let (since, _) = bench.session.timing().since(pushed);
    assert!(since.iter().any(|event| event.name == "job"));
    for event in of_action(&bench.session, opening) {
        assert!(
            event.name == "action" || event.text("kind") == Some("opening"),
            "{event:?}"
        );
    }
    let last = |bench: &Bench| {
        let row = bench.session.timing().last(w).expect("a row");
        (i64::try_from(row.a).unwrap(), row.outcome)
    };
    assert_eq!(last(&bench), (opening, None));

    // (b) An action of the document shown settles beside the making.
    bench.run(w, "view.zoom.set", json!({ "scale": 3.0 }));
    let zoom = last_action(&bench.session, "view.zoom.set");
    bench.until("the zoom is settled", |session| {
        named(session, zoom, "milestone").any(|event| event.text("name") == Some("settled"))
    });
    assert_eq!(switches.made.load(Ordering::SeqCst), 1);
    assert!(bench.session.view(w).expect("the window").opening());

    // (c) The document made takes the window from it.
    returns.store(true, Ordering::SeqCst);
    bench.settle();
    let end = named(&bench.session, zoom, "action.end")
        .next()
        .expect("its end");
    assert_eq!(end.text("outcome"), Some("overtaken"));
    assert_eq!(end.int("by"), Some(opening));
    let of_opening = of_action(&bench.session, opening);
    let after: Vec<String> = (of_opening.iter())
        .skip_while(|event| event.name != "document")
        .filter(|event| event.name == "document" || event.name == "milestone")
        .map(|event| event.text("name").unwrap_or(event.name).to_string())
        .collect();
    for name in ["document", "first", "screen", "sharp"] {
        assert!(after.iter().any(|of| of == name), "{name}: {after:?}");
    }
    assert_eq!(last(&bench).0, opening);

    // (d) Each file's log is its own.
    assert!(
        bench
            .session
            .timing_mut()
            .sync_disk(Duration::from_secs(60))
    );
    let (a, b) = (
        json_lines(&logs.join(plain)),
        json_lines(&logs.join(log_name(&bench, w))),
    );
    let has = |log: &[serde_json::Value], a: i64, event: &str| {
        log.iter()
            .any(|line| line["a"] == a && line["event"] == event)
    };
    for event in ["action", "job", "action.end"] {
        assert!(has(&a, zoom, event), "{event}");
    }
    assert!(!a.iter().any(|line| line["a"] == opening));
    let of_zoom = |line: &serde_json::Value| line["a"] == zoom;
    let from = a.iter().position(of_zoom).expect("the zoom");
    assert!(a[from..].iter().any(|line| line["event"] == "poll"));
    let before: Vec<&serde_json::Value> = (b.iter())
        .take_while(|line| line["event"] != "document")
        .filter(|line| line["event"] != "log")
        .collect();
    assert!(!before.is_empty());
    for line in before {
        let event = line["event"].as_str().unwrap_or_default();
        assert_eq!(line["a"], opening, "{line}");
        assert!(["action", "job", "job.end"].contains(&event), "{line}");
    }

    // (e) An opening that comes to no document has its end, and no milestone.
    returns.store(false, Ordering::SeqCst);
    let stopped = begun(&mut bench, "c.wrapped", 2);
    bench.session.stop_drawing(w);
    returns.store(true, Ordering::SeqCst);
    bench.settle();
    switches.makes(|_| Err(wire::Failure::new("sample.torn").arg("n", 7)));
    let refused = begun(&mut bench, "d.wrapped", 3);
    bench.settle();
    assert!(
        bench
            .session
            .timing_mut()
            .sync_disk(Duration::from_secs(60))
    );
    let application = json_lines(&logs.join("application.jsonl"));
    for (a, outcome) in [(stopped, "stopped"), (refused, "refused")] {
        let row = (bench.session.timing().summaries(w).into_iter())
            .find(|row| i64::try_from(row.a) == Ok(a))
            .expect("its row");
        assert_eq!(row.outcome, Some(outcome));
        assert_eq!(named(&bench.session, a, "milestone").count(), 0);
        assert!(
            application.iter().any(|line| line["a"] == a
                && line["event"] == "action.end"
                && line["outcome"] == outcome),
            "{outcome}"
        );
    }
}

/// The events `name` of the action `a`.
fn named<'a>(session: &Session, a: i64, name: &'a str) -> impl Iterator<Item = Arc<Event>> + 'a {
    (of_action(session, a).into_iter()).filter(move |event| event.name == name)
}

fn of_action(session: &Session, a: i64) -> Vec<Arc<Event>> {
    (session.timing().events().into_iter())
        .filter(|event| event.int("a") == Some(a))
        .collect()
}

/// The number of the last action of `command`.
fn last_action(session: &Session, command: &str) -> i64 {
    (session.timing().events().iter().rev())
        .find(|event| event.name == "action" && event.text("command") == Some(command))
        .and_then(|event| event.int("a"))
        .expect("its action")
}

/// The name of the log of the document `window` shows.
fn log_name(bench: &Bench, window: WindowId) -> String {
    let hash = bench.shown(window).expect("a document").file_hash();
    let digits: String = hash[..8].iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{digits}.jsonl")
}

fn json_lines(path: &std::path::Path) -> Vec<serde_json::Value> {
    (std::fs::read_to_string(path).expect("a log").lines())
        .map(|line| serde_json::from_str(line).expect("a line"))
        .collect()
}

/// The width of the `/ArtBox` of the page `window` shows, mm.
fn art_width(bench: &Bench, window: WindowId) -> f64 {
    let view = bench.session.view(window).expect("the window");
    assert_eq!(view.message(), None);
    let boxes = view
        .page_boxes()
        .expect("a page")
        .as_ref()
        .expect("its boxes");
    let art = boxes.art.rect;
    (art.right - art.left) * 25.4 / 72.0
}

/// A run of `dxf.unit` in the bench's window, its error's code where it is refused.
fn unit(bench: &mut Bench, unit: &str, scale: f64) -> Result<(), &'static str> {
    let mut cx = RunContext::new(&mut bench.session, Some(bench.window), &bench.jobs);
    let settings = json!({ "unit": unit, "scale": scale });
    let ran = (bench.registrar.registry()).run_json(&mut cx, "dxf.unit", settings);
    ran.map(|_| ()).map_err(|error| error.code)
}

/// the unit and the scale reach the page, once, and the size the question shows
/// is that of the `/ArtBox`; a drawing that names its unit is asked nothing; a unit too large for a
/// page is refused by the question and by the command, and the page stays.
#[test]
fn a_unit_answered_reaches_the_page() {
    let line = |long: u32| format!("0 LINE,8 0,10 0,20 0,11 {long},21 0,");
    let mut bench = Bench::wrapped("unit", &Arc::default());
    let w = bench.window;
    bench.open(w, "a.dxf", &dxf(None, ["", "", &line(100)]));
    bench.settle();
    for (name, scale, wide) in [("mm", 1.0, 100.0), ("in", 1.0, 2540.0), ("mm", 0.5, 50.0)] {
        assert_eq!(unit(&mut bench, name, scale), Ok(()));
        bench.settle();
        let art = art_width(&bench, w);
        assert!((art - wide).abs() < 0.001, "{name} {scale}: {art}");
        bench.run(w, "remarks.show", json!({ "remark": 1 }));
        let question = bench.session.file_question(w).expect("its question");
        let (_, size) = &question.choices[question.chosen];
        let Some(Text::Message { args, .. }) = size else {
            panic!("a size: {size:?}");
        };
        assert_eq!(args[0], ("w", format!("{art:.2}")), "{name} {scale}");
        bench.session.file_question_closed(w);
    }

    bench.open(w, "b.dxf", &dxf(Some(4), ["", "", &line(100)]));
    bench.settle();
    assert!((art_width(&bench, w) - 100.0).abs() < 0.001);
    assert!(
        bench.session.file_question(w).is_none(),
        "it names its unit"
    );
    assert_eq!(unit(&mut bench, "in", 1.0), Err("dxf.unit"));

    // 100 mm in millimeters, 100 m in meters.
    bench.open(w, "c.dxf", &dxf(None, ["", "", &line(100)]));
    bench.settle();
    let meters = Draft {
        chosen: 4,
        number: Some(1.0),
    };
    bench.session.file_question_set(w, meters);
    let question = bench.session.file_question(w).expect("asked");
    assert!(question.refused.is_some() && question.run.is_none());
    assert_eq!(unit(&mut bench, "m", 1.0), Err("dxf.unit-large"));
    bench.settle();
    assert!(
        (art_width(&bench, w) - 100.0).abs() < 0.001,
        "the page stays"
    );
}

/// A line `long` drawing units long, in a file that names `unit`.
fn line_of(unit: Option<u8>, long: u32) -> Vec<u8> {
    let line = format!("0 LINE,8 0,10 0,20 0,11 {long},21 0,");
    dxf(unit, ["", "", &line])
}

/// What stands chosen in the question of `window`, by its place, and the scale; none where it is not
/// open.
fn asked(bench: &mut Bench, window: WindowId) -> Option<(usize, f64)> {
    let question = bench.session.file_question(window)?;
    Some((question.chosen, question.number.expect("the scale").value))
}

/// The drawings on a white page, or on none.
fn white(bench: &mut Bench, on: bool) {
    let background = if on { "white" } else { "black" };
    let window = bench.window;
    bench.run(
        window,
        "dxf.background",
        json!({ "background": background }),
    );
}

/// every opening asks, each window for itself and from millimeters and 1; a document
/// made anew asks nothing more; an answer goes to its window alone, stands there as a note, and is
/// kept nowhere.
#[test]
fn a_drawing_with_no_unit_is_asked_about_at_every_opening() {
    let mut bench = Bench::wrapped("asks", &Arc::default());
    let (w, beside, next) = (bench.window, bench.window(), bench.window());
    let drawing = line_of(None, 100);
    bench.open(w, "a.dxf", &drawing);
    // Not written again: the first window may still be reading it.
    let path = bench.folder.join("a.dxf");
    bench.run(beside, "file.open", json!({ "path": path }));
    bench.open(next, "b.dxf", &drawing);
    bench.settle();
    let wide = |bench: &Bench, window, mm: f64| {
        let art = art_width(bench, window);
        assert!((art - mm).abs() < 0.001, "{art} for {mm}");
    };
    for window in [w, beside, next] {
        assert_eq!(asked(&mut bench, window), Some((0, 1.0)));
        wide(&bench, window, 100.0);
    }

    bench.session.file_question_closed(w);
    white(&mut bench, true);
    bench.settle();
    assert_eq!(asked(&mut bench, w), None, "made anew");
    let ask = json!({ "remark": 1 });
    bench.run(w, "remarks.show", ask.clone());
    assert_eq!(asked(&mut bench, w), Some((0, 1.0)), "by its row");

    let documents = |bench: &Bench| {
        [beside, next].map(|window| bench.session.view(window).and_then(|view| view.document()))
    };
    let before = documents(&bench);
    let inches = Draft {
        chosen: 2,
        number: None,
    };
    bench.session.file_question_set(w, inches);
    let run = bench.session.file_question_run(w).expect("what OK runs");
    bench.run(w, &run.id, run.settings);
    bench.settle();
    wide(&bench, w, 2540.0);
    assert_eq!(asked(&mut bench, w), None, "answered");
    let told = rows_of(bench.section(w, "view.messages")).concat();
    assert!(told.contains("remark-dxf-unit-taken") && told.contains("remark-note"));
    assert!(!told.contains("remark-warning") && !told.contains("Mark"));
    assert_eq!(documents(&bench), before, "the other windows");
    for window in [beside, next] {
        assert_eq!(asked(&mut bench, window), Some((0, 1.0)));
    }
    bench.run(w, "remarks.show", ask);
    assert_eq!(asked(&mut bench, w), Some((2, 1.0)), "its own answer");

    bench.open(w, "a.dxf", &drawing);
    bench.settle();
    assert_eq!(
        asked(&mut bench, w),
        Some((0, 1.0)),
        "as if for the first time"
    );
    wide(&bench, w, 100.0);
    let kept = &bench.session.start_arrangement().extension_settings;
    assert_eq!(
        kept.get("view.dxf"),
        Some(&json!({ "background": "white" }))
    );
}

/// the answer holds while the drawing is open, whatever makes its page again; a unit
/// the file names goes before it. A new version asks only where nothing was asked before.
#[test]
fn a_unit_answered_holds_while_the_drawing_is_open() {
    let mut bench = Bench::wrapped("holds", &Arc::default());
    let w = bench.window;
    let saved = |bench: &mut Bench, unit, long| {
        std::fs::write(bench.folder.join("a.dxf"), line_of(unit, long)).expect("the file");
        bench.run(w, "file.reload", json!({}));
        bench.settle();
    };
    let state = |bench: &mut Bench| (art_width(bench, w).round(), asked(bench, w).is_some());

    bench.open(w, "a.dxf", &line_of(None, 100));
    bench.settle();
    assert_eq!(unit(&mut bench, "in", 1.0), Ok(()));
    bench.settle();
    saved(&mut bench, None, 200);
    assert_eq!(state(&mut bench), (5080.0, false), "a new version");
    white(&mut bench, true);
    bench.settle();
    assert_eq!(state(&mut bench), (5080.0, false), "made anew");
    // 10 m in millimeters, 254 m in inches.
    saved(&mut bench, None, 10_000);
    assert_eq!(
        state(&mut bench),
        (5080.0, false),
        "too large for the answer"
    );
    let strip = bench.session.file_strip(w).expect("the strip");
    assert_eq!(strip.failed.map(|error| error.code), Some("dxf.far"));
    saved(&mut bench, Some(4), 100);
    assert_eq!(state(&mut bench), (100.0, false), "it names its unit now");
    let told = rows_of(bench.section(w, "view.messages")).concat();
    assert!(!told.contains("remark-dxf-unit"), "{told}");

    // The making that the answer began gives way to that of the new background.
    bench.open(w, "a.dxf", &line_of(None, 100));
    bench.settle();
    assert_eq!(unit(&mut bench, "in", 1.0), Ok(()));
    white(&mut bench, false);
    bench.settle();
    assert_eq!(state(&mut bench), (2540.0, false), "two makings");

    bench.open(w, "a.dxf", &line_of(None, 100));
    bench.settle();
    bench.session.file_question_closed(w);
    saved(&mut bench, None, 200);
    assert_eq!(
        state(&mut bench),
        (200.0, false),
        "closed without an answer"
    );

    bench.open(w, "a.dxf", &line_of(Some(4), 100));
    bench.settle();
    assert_eq!(state(&mut bench), (100.0, false));
    saved(&mut bench, None, 100);
    assert_eq!(
        state(&mut bench),
        (100.0, true),
        "it names no unit any more"
    );
}

/// which drawers have something to show, by the kind of the file and never by what it
/// holds: of several panes every file's kind counts, whichever is the active one, and while two of
/// them blink that of both, at every beat.
#[test]
fn a_drawer_has_something_by_the_kind_of_the_file() {
    const ALL: [&str; 7] = [
        "view.objects",
        "view.pages",
        "view.document",
        "view.ink.details",
        "view.fonts",
        "view.comments",
        "view.messages",
    ];
    let without = |gone: &[&str]| -> Vec<&str> {
        let stays = ALL.into_iter().filter(|id| !gone.contains(id));
        stays.collect()
    };
    fn has(bench: &Bench, window: WindowId) -> Vec<&'static str> {
        let session = &bench.session;
        let ids = (session.drawers_offered(window).into_iter()).map(|spec| spec.id);
        ids.filter(|id| session.drawer_has(window, id)).collect()
    }
    let of_lines = without(&["view.objects", "view.comments"]);

    let mut bench = Bench::wrapped("drawers", &Arc::default());
    let w = bench.window;
    assert_eq!(has(&bench, w), ALL, "no document");
    for (name, file, expected) in [
        ("plain.pdf", pdf_file(), &ALL[..]),
        ("made.wrapped", wrapped::wrap(&pdf_file()), &ALL),
        ("plan.dxf", plan(), &of_lines),
    ] {
        bench.open(w, name, &file);
        bench.settle();
        assert_eq!(has(&bench, w), expected, "{name}");
    }

    let pdf = bench.session.open_tab(w);
    bench.open(pdf, "beside.pdf", &pdf_file());
    bench.settle();
    assert_eq!(has(&bench, w), of_lines, "the PDF has no pane");
    assert!(bench.session.set_panes(w, 2));
    assert_eq!(bench.session.panes(w), [w, pdf]);
    for tab in [w, pdf] {
        bench.session.set_area(tab, 400.0, 600.0, 1.0);
    }
    assert_eq!(has(&bench, w), ALL, "the drawing is the active one");
    assert!(bench.session.turn(pdf));
    assert_eq!(has(&bench, pdf), ALL, "the PDF is the active one");

    bench.run(pdf, "window.tab.blink", json!({ "on": true }));
    assert_eq!(bench.session.blinking(pdf), Some([pdf, w]));
    assert_eq!(has(&bench, pdf), ALL, "the blinking begins");
    bench.session.refreshed();
    bench.settle();
    let since = Instant::now();
    bench.session.beat(since, &[]);
    let every = Duration::from_millis(u64::from(bench.session.blink_every()));
    assert!(bench.session.beat(since + every, &[]));
    assert_eq!(bench.session.blinking(w), Some([w, pdf]), "a beat");
    assert_eq!(has(&bench, w), ALL, "after a beat");
    bench.run(w, "window.tab.blink", json!({ "on": false }));
    assert_eq!(has(&bench, w), ALL, "the blinking is over");

    let mut bench = Bench::new("drawers-pages", counted(&Arc::default(), &Arc::default()));
    let w = bench.window;
    bench.open(w, "a.sheet", &sheet_file());
    bench.settle();
    let of_pages = without(&["view.objects", "view.fonts", "view.comments"]);
    assert_eq!(has(&bench, w), of_pages, "pages an extension draws");
}
