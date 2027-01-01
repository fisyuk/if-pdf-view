//! the frames of Barcodes in the session, through a renderer
//! whose plates are the test codes of `ifpdf_view_barcodes::testing`. The view draws under 300 ppi
//! here, so a call from 300 on is a frame's, or in `pass_tests.rs` a pass's: a call of the search.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ifpdf_view_barcodes::Type;
use ifpdf_view_barcodes::testing::{How, Plate as Painted, code, corners, draw, read_code};
use ifpdf_view_document::Document;
use ifpdf_view_document::testing::{
    CODES, CodeDrawn, PHARMACODES, codes_page_pdf, codes_pdf, info_pdf, inks_pdf, layers_pdf, mm,
    pages_pdf, pharmacodes_pdf, separation,
};
use ifpdf_view_drawing::{
    Composite, DrawError, EngineRender, InkKind, Kept, Overlay, OwnColor, PageBoxes, Plate,
    PlatesRequest, Region, Render, ShownInk, ShownInks, Substrate, Tile, TileCache, TileKey,
    TileStore, WideColor, canceled, testing as drawn, tile_cells, tile_region,
};
use serde_json::{Value, json};

use ifpdf_view_codes::barcodes::guest::{BARCODES_HELD, CodesHeld};
use ifpdf_view_codes::barcodes::{
    AreaRead, CodeInk, Found, FoundCode, Handed, Look, Record, gather,
};
use ifpdf_view_extension as wire;

use super::{BARCODES, FrameRead, Session, WindowId};
use crate::extension::{Invocation, Reply};
use crate::folder_tests::Folder;
use crate::info::InfoState;
use crate::jobs::{JobError, Jobs};
use crate::session::Pressure;
use crate::session::held_frame::{Finder, FrameState, HeldFrame, READING};
use crate::session::tests::to_corner;
use crate::view::Zoom;
use crate::{
    Around, Check, CheckGroup, CheckSpec, Content, Icon, PanelView, Registrar, RestOrder,
    RunContext, Text, ViewExtension, ViewKind, ViewWithout,
};

/// What the tests ask of Barcodes, by [`CodesHeld`].
impl Session {
    fn held_codes<T>(&self, window: WindowId, page: usize, read: impl Fn(&CodesHeld) -> T) -> T {
        self.codes_held(window, BARCODES_HELD, Some(page), read)
            .expect("held")
    }

    /// The codes the frames have read of a page.
    fn codes_read(&self, window: WindowId, page: usize) -> Arc<Found> {
        self.held_codes(window, page, |held| Arc::clone(&held.found))
    }

    fn all_codes(&self, window: WindowId) -> bool {
        self.held_codes(window, 1, |held| held.all)
    }

    fn open_code(&self, window: WindowId, page: usize, _: &Found) -> Option<(usize, usize)> {
        self.held_codes(window, page, |held| held.open)
    }
}

/// 3 × 2 blocks at 300 ppi, the last column and row cut.
const PAGE: [f64; 2] = [504.0, 264.0];
const INKS: [&str; 2] = ["Black", "Spot"];
const SOUND: &str = "4006381333931";
const WRONG: &str = "4006381333937";
/// The corners of the codes in millimeters: in the first block, in the second, across their
/// border (86.7 mm); the wrong one, on the other plate, in the second block too.
const FIRST: [f64; 2] = [20.0, 12.0];
const SECOND: [f64; 2] = [110.0, 12.0];
const ACROSS: [f64; 2] = [72.0, 50.0];
const FAULTY: [f64; 2] = [112.0, 50.0];

/// A call of the search: its page, ppi and region, and whether it was stopped.
type Call = (usize, u32, Region, bool);

struct Stub {
    painted: Mutex<HashMap<u32, Arc<[Painted; 2]>>>,
    calls: Mutex<Vec<Call>>,
    /// The calls of the view so far: the ppi, the greatest k, the region.
    views: Mutex<Vec<(u32, u8, Region)>>,
    /// Of each call as it begins, its ppi and the bytes its store holds.
    stores: Mutex<Vec<(u32, u64)>>,
    /// The calls of the search that go through; after them one waits for its stop.
    free: AtomicUsize,
    /// The call of the search that fails.
    fails: AtomicUsize,
    /// The calls running that nobody has stopped, and the most of them at once.
    running: Mutex<Vec<ifpdf_host::Cancel>>,
    most: AtomicUsize,
    /// The sides of its pages in points.
    page: Mutex<[f64; 2]>,
    /// Every call in the order they end: `v` of a picture, `b` a whole block of the search, `f`
    /// another call of the search; whether it was stopped.
    order: Mutex<Vec<(char, bool)>>,
    /// The calls of the pictures wait while it is set.
    gate: AtomicBool,

    turned: Option<fn() -> Vec<Drawn>>,
}

/// A code a page of the stub draws: its content and how.
type Drawn = (&'static str, How);

impl Default for Stub {
    fn default() -> Self {
        Self {
            painted: Mutex::default(),
            calls: Mutex::default(),
            views: Mutex::default(),
            stores: Mutex::default(),
            free: AtomicUsize::new(usize::MAX),
            fails: AtomicUsize::new(usize::MAX),
            running: Mutex::default(),
            most: AtomicUsize::new(0),
            page: Mutex::new(PAGE),
            order: Mutex::default(),
            gate: AtomicBool::new(false),
            turned: None,
        }
    }
}

impl Stub {

    fn turned() -> Stub {
        Stub {
            turned: Some(|| turned_page().to_vec()),
            ..Stub::default()
        }
    }

    fn plate(&self, ppi: u32) -> Arc<[Painted; 2]> {
        let mut painted = self.painted.lock().unwrap();
        let plates = painted.entry(ppi).or_insert_with(|| {
            let (width, height) = raster(PAGE, ppi);
            let mut plates = [(); 2].map(|()| Painted {
                width,
                height,
                ppi: f64::from(ppi),
                samples: vec![0; width as usize * height as usize],
            });
            let how = |at| How {
                at,
                module: 0.33,
                height: 23.0,
                ..How::default()
            };
            if let Some(page) = self.turned {
                for (text, how) in page() {
                    draw(&mut plates[0], &code(text), &how);
                }
                return Arc::new(plates);
            }
            for at in [FIRST, SECOND, ACROSS] {
                draw(&mut plates[0], &code(SOUND), &how(at));
            }
            draw(&mut plates[1], &code(WRONG), &how(FAULTY));
            Arc::new(plates)
        });
        Arc::clone(plates)
    }

    /// The regions of the search's calls from `from` on that were not stopped, at `ppi`.
    fn asked(&self, ppi: u32, from: usize) -> Vec<(u32, u32)> {
        let calls = self.calls.lock().unwrap();
        let of = calls[from..].iter().filter(|call| call.1 == ppi && !call.3);
        of.map(|call| (call.2.x / 1024, call.2.y / 1024)).collect()
    }

    fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }

    /// The calls of the search that were not stopped.
    fn through(&self) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| !call.3)
            .count()
    }

    /// Lets `more` further calls of the search through; the next one waits for its stop.
    fn let_through(&self, more: usize) {
        self.free.store(self.through() + more, Ordering::SeqCst);
    }

    fn let_all(&self) {
        self.free.store(usize::MAX, Ordering::SeqCst);
    }

    fn views(&self) -> usize {
        self.views.lock().unwrap().len()
    }
}

fn raster(page: [f64; 2], ppi: u32) -> (u32, u32) {
    let side = |points: f64| (points * f64::from(ppi) / 72.0).ceil() as u32;
    (side(page[0]), side(page[1]))
}

impl Render for Stub {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        {
            let mut running = self.running.lock().unwrap();
            running.push(request.cancel.clone());
            let live = running.iter().filter(|cancel| !canceled(cancel));
            self.most.fetch_max(live.count(), Ordering::SeqCst);
        }
        let held = request.kept.as_ref().map_or(0, Kept::held);
        self.stores.lock().unwrap().push((request.ppi, held));
        let search = request.ppi >= 300;
        let waits = || match search {
            true => self.through() >= self.free.load(Ordering::SeqCst),
            false => self.gate.load(Ordering::SeqCst),
        };
        while waits() && !canceled(&request.cancel) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let stopped = canceled(&request.cancel);
        let region = request.region;
        let kind = match (search, region.width == 1024 && region.height == 1024) {
            (false, _) => 'v',
            (true, true) => 'b',
            (true, false) => 'f',
        };
        self.order.lock().unwrap().push((kind, stopped));
        // This call is over: whoever counts next does not see it.
        request.cancel.clone().cancel();
        if search {
            let call = (request.page, request.ppi, request.region, stopped);
            let mut calls = self.calls.lock().unwrap();
            calls.push(call);
            if calls.len() == self.fails.load(Ordering::SeqCst) {
                return Err(DrawError::Refused {
                    code: "draw.region",
                    message: "a stub's refusal".to_string(),
                });
            }
        } else {
            let view = (request.ppi, request.max_k, request.region);
            self.views.lock().unwrap().push(view);
        }
        if stopped {
            return Err(DrawError::Canceled);
        }
        let page = *self.page.lock().unwrap();
        let (raster, painted) = (raster(page, request.ppi), self.plate(request.ppi));
        let cells = tile_cells(request.region, raster)?;
        let tile = |(column, row): (u32, u32)| {
            let region = tile_region(column, row, raster);
            // Blank past what it paints.
            let samples = |plate: &Painted| {
                let rows = region.y as usize..(region.y + region.height) as usize;
                let mut lines = plate
                    .samples
                    .chunks_exact(plate.width as usize)
                    .skip(rows.start);
                let line = |_| {
                    let line = lines.next().unwrap_or_default();
                    let painted = line.iter().skip(region.x as usize).copied();
                    let painted = painted.chain(std::iter::repeat(0));
                    painted.take(region.width as usize).collect::<Vec<u8>>()
                };
                rows.flat_map(line).collect::<Vec<u8>>()
            };
            let plates = painted
                .iter()
                .zip(INKS)
                .map(|(plate, name)| Plate::new(name, Some([0, 0, 0, 32760]), samples(plate)));
            Tile {
                key: TileKey {
                    hash: document.hash(),
                    options: request.drawn.options(),
                    page: request.page,
                    ppi: request.ppi,
                    k: request.max_k,
                    column,
                    row,
                },
                region,
                plates: plates.collect(),
                lines: None,
                ring: None,
                free: false,
            }
        };
        Ok(cells.into_iter().map(tile).collect())
    }

    fn composite(
        &self,
        _: &Document,
        tile: &Tile,
        i: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        Ok(drawn::composite(tile, i))
    }

    fn tints(&self, _: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        Ok(drawn::tints(equivalent))
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        Ok(drawn::from_lab(lab))
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        Ok(drawn::to_lab(color))
    }

    fn size(&self, _: &Document, _: usize) -> Result<[f64; 2], DrawError> {
        Ok(*self.page.lock().unwrap())
    }

    fn raster(&self, _: &Document, _: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        Ok(raster(*self.page.lock().unwrap(), ppi))
    }
}

/// The tool by its id alone: its section is the window's matter.
struct Tool;

impl Check for Tool {
    fn spec(&self) -> CheckSpec {
        CheckSpec {
            id: BARCODES,
            group: CheckGroup::Find,
            icon: Icon("M4 4V20"),
        }
    }

    fn settings(&self, _: &PanelView<'_>) -> Vec<Content> {
        Vec::new()
    }

    fn note(&self, _: &PanelView<'_>) -> Option<Text> {
        None
    }

    fn status(&self, _: &PanelView<'_>) -> Text {
        Text::Plain(String::new())
    }
}

/// View's own extensions, its Barcodes among them.
fn own() -> Registrar {
    let mut registrar = Registrar::new();
    registrar.add(&ViewExtension).unwrap();
    registrar
}

struct Bench {
    session: Session,
    registrar: Registrar,
    jobs: Jobs,
    window: WindowId,
    stub: Arc<Stub>,
    /// The check Barcodes, which the session is not given.
    barcodes: Arc<dyn Check>,
}

impl Bench {
    /// A document whose picture is whole, the window over the first block alone, at its upper left
    /// corner; the tool off.
    fn new(name: &str) -> Bench {
        Bench::of(name, &inks_pdf())
    }

    fn of(name: &str, file: &[u8]) -> Bench {
        Bench::of_stub(name, file, Stub::default())
    }


    fn turned(name: &str) -> Bench {
        Bench::of_stub(name, &inks_pdf(), Stub::turned())
    }

    fn of_stub(name: &str, file: &[u8], stub: Stub) -> Bench {
        Bench::of_registrar(own(), name, file, stub)
    }

    fn of_registrar(registrar: Registrar, name: &str, file: &[u8], stub: Stub) -> Bench {
        let stub = Arc::new(stub);
        let mut bench = Bench::by(registrar, stub.clone(), stub, name, file);
        let w = bench.window;
        bench.session.set_zoom(w, Zoom::Scale(1.25), None);
        to_corner(&mut bench.session, w, [false, false]);
        bench.settle();
        assert_eq!(bench.stub.count(), 0, "the tool is off");
        bench
    }

    /// The document of `file` drawn by `render`, in the window whole.
    fn with(render: Arc<dyn Render>, stub: Arc<Stub>, name: &str, file: &[u8]) -> Bench {
        Bench::by(own(), render, stub, name, file)
    }

    fn by(
        registrar: Registrar,
        render: Arc<dyn Render>,
        stub: Arc<Stub>,
        name: &str,
        file: &[u8],
    ) -> Bench {
        let mut session = Session::new(render);
        registrar.give_points(&mut session).unwrap();
        let mut checks = session.checks.iter();
        let barcodes = checks.find(|check| check.spec().id == BARCODES);
        let barcodes = Arc::clone(barcodes.expect("the check Barcodes"));
        session.set_checks(vec![Arc::new(Tool)]);
        let window = session.open_window();
        session.set_area(window, 250.0, 250.0, 1.0);
        let mut bench = Bench {
            session,
            registrar,
            jobs: Jobs::new(2, None),
            window,
            stub,
            barcodes,
        };
        bench.open(name, file);
        bench
    }

    /// Opens `file` in the window.
    fn open(&mut self, name: &str, file: &[u8]) {
        let folder = Folder::new(&format!("{name}-codes"));
        let path = folder.file(&format!("{name}.pdf"), file);
        self.run("file.open", json!({ "path": path.to_str().unwrap() }));
        self.settle();
    }

    fn run(&mut self, id: &str, settings: Value) -> Value {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        self.registrar
            .registry()
            .run_json(&mut cx, id, settings)
            .unwrap_or_else(|error| panic!("{id}: {error}"))
    }

    /// Polls until `done` holds; fails at once when no job runs and no wake is armed.
    fn until(&mut self, what: &str, done: impl Fn(&Bench) -> bool) {
        let mut start = crate::hang_tests::start();
        while !done(self) {
            self.session.poll(&self.jobs);
            if done(self) {
                break;
            }
            start.polled(&self.session, what);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Polls until nothing runs and nothing waits for the rest, as the window's loop does: a poll
    /// after each of both.
    fn settle(&mut self) {
        // The guard alone: the end is the idleness that `Wait::polled` fails at.
        let start = crate::hang_tests::start();
        let mut quiet = 0;
        while quiet < 2 {
            start.check("the jobs end");
            self.session.poll(&self.jobs);
            let waits = self.session.busy() || self.session.wake_at().is_some();
            quiet = if waits { 0 } else { quiet + 1 };
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Shows or hides the list: it begins no search.
    fn pick(&mut self, on: bool) {
        self.run("check.pick", json!({ "id": BARCODES, "on": on }));
    }

    fn list(&mut self) -> Value {
        self.run("barcodes.list", json!({}))
    }

    fn pan(&mut self, dx: f64) {
        let w = self.window;
        self.session.pan(w, dx, 0.0);
    }

    fn go(&mut self, page: usize) {
        self.run("view.page.go", json!({ "page": page }));
    }

    /// Switches the layer of `layers_pdf()` that the pages have.
    fn layer(&mut self, on: bool) {
        self.layer_named("Artwork", on);
    }

    fn layer_named(&mut self, name: &str, on: bool) {
        let layers = self.session.layers_of(self.window).unwrap().unwrap();
        let named = layers
            .items
            .iter()
            .find(|layer| layer.name.as_deref() == Some(name));
        let [number, generation] = named.unwrap().id;
        let id = format!("{number} {generation}");
        self.run("layer.visible", json!({ "layer": id, "on": on }));
    }

    /// `barcodes.frame` of a rectangle in millimeters from the top left corner of page 1.
    fn frame(&mut self, [x0, y0, x1, y1]: [f64; 4]) {
        let point = |mm: f64| mm * 72.0 / 25.4;
        // The top of the page as shown, in its default user space.
        let view = &self.session.views[&self.window];
        let high = view.shown_point(0.0, 0.0).unwrap()[1];
        let rect = json!({
            "page": 1,
            "left": point(x0),
            "top": high - point(y0),
            "right": point(x1),
            "bottom": high - point(y1),
        });
        self.run("barcodes.frame", rect);
    }

    /// The page shown read by a frame over it, cut to it.
    fn frame_page(&mut self) {
        let page = self.session.view(self.window).unwrap().page;
        let far = 1.0e5;
        let rect = json!({ "page": page, "left": -far, "top": far, "right": far, "bottom": -far });
        self.run("barcodes.frame", rect);
        self.settle();
        assert_eq!(self.framed().0, "Read");
    }

    /// The state of the frame held, and the left edges of its codes in whole millimeters.
    fn framed(&self) -> (String, Vec<String>) {
        let Some((frame, found)) = self.session.code_frame(self.window) else {
            return ("none".to_string(), Vec::new());
        };
        let state = format!("{:?}", frame.state);
        let state = state
            .split([' ', '('])
            .next()
            .unwrap_or_default()
            .to_string();
        let left = |code: &FoundCode| format!("{}", code.mm[1][0].min(code.mm[0][0]).round());
        (state, found.codes.iter().map(left).collect())
    }

    /// The state of the frame held, by its finder alone.
    fn framed_state(&self) -> String {
        let frame = self.session.held_frame(self.window, Finder::BARCODES);
        frame.map_or_else(String::new, |frame| format!("{:?}", frame.state))
    }
}

/// The left edges of the codes listed, in whole millimeters, with `!` after a wrong one.
fn codes(list: &Value) -> Vec<String> {
    let of = |code: &Value| {
        let left = code["corners"][0][0].as_f64().unwrap().round();
        let wrong = code["check"]["verdict"] == "wrong";
        format!("{left}{}", if wrong { "!" } else { "" })
    };
    list["codes"].as_array().unwrap().iter().map(of).collect()
}

/// Whether a call runs that nobody has stopped.
fn flying(bench: &Bench) -> bool {
    let running = bench.stub.running.lock().unwrap();
    running.iter().any(|cancel| !canceled(cancel))
}

fn unread(list: &Value) -> usize {
    list["unread"].as_array().unwrap().len()
}

/// nothing is read by itself: the list shown, another page, another layer, another
/// file; the list hidden in the middle of a frame's reading, which goes on to its end. Back to
/// the former layers the whole list is there with no call.
#[test]
fn nothing_is_searched_by_itself() {
    let mut bench = Bench::of("itself", &layers_pdf());
    let none = |bench: &mut Bench, what: &str| {
        bench.settle();
        assert_eq!(bench.stub.count(), 0, "{what}");
    };
    bench.pick(true);
    none(&mut bench, "the list shown");
    bench.go(2);
    none(&mut bench, "another page");
    bench.layer(false);
    none(&mut bench, "another layer");
    bench.layer(true);
    bench.go(1);
    none(&mut bench, "the former page and layers");

    bench.stub.let_through(0);
    bench.frame([0.0, 0.0, 170.0, 90.0]);
    bench.until("the frame's call", flying);
    bench.pick(false);
    bench.session.poll(&bench.jobs);
    bench.stub.let_all();
    bench.settle();
    assert_eq!(bench.framed().0, "Read", "hidden, it goes on");
    let whole = codes(&bench.list());
    assert_eq!(whole.len(), 4);

    bench.run("barcodes.clear", json!({}));
    let calls = bench.stub.count();
    bench.layer(false);
    bench.settle();
    assert!(codes(&bench.list()).is_empty(), "as with nothing read");
    bench.layer(true);
    bench.settle();
    assert_eq!(codes(&bench.list()), whole);
    assert_eq!(bench.stub.count(), calls, "the former layers, no call");

    bench.pick(true);
    bench.open("itself-other", &inks_pdf());
    bench.settle();
    assert_eq!(bench.stub.count(), calls, "another file");
}

/// The commands of the list, and a page read that is not shown.
#[test]
fn a_row_goes_to_its_codes_and_gives_its_content() {
    let mut bench = Bench::new("rows");
    let w = bench.window;
    bench.go(2);
    bench.frame_page();
    bench.go(1);
    bench.settle();
    let list = bench.run("barcodes.list", json!({ "page": 2 }));
    assert_eq!(codes(&list).len(), 4);
    assert!(codes(&bench.list()).is_empty(), "never read");
    assert!(
        bench
            .stub
            .calls
            .lock()
            .unwrap()
            .iter()
            .all(|call| call.0 == 2)
    );

    bench.frame_page();
    let found = bench.session.codes_read(w, 1);
    let fit = bench.session.view(w).unwrap().scale();
    let mut scales = Vec::new();
    // On a row not open `go` changes nothing. Next and Previous go round, and a click stays.
    let steps = [
        (Some("previous"), 0),
        (Some("next"), 1),
        (None, 1),
        (Some("next"), 2),
        (Some("next"), 0),
        (Some("previous"), 2),
        (Some("previous"), 1),
        (Some("previous"), 0),
        (None, 0),
    ];
    for (go, at) in steps {
        bench.run("barcodes.show", json!({ "row": 2, "go": go }));
        bench.settle();
        assert_eq!(bench.session.open_code(w, 1, &found), Some((1, at)));
        let view = bench.session.view(w).unwrap();
        let code = &found.codes[found.rows[1].codes[at]];
        let [x, y] = [0, 1].map(|axis| {
            let sides = code.mm.map(|corner| corner[axis] * 72.0 / 25.4);
            (sides[0] + sides[2]) / 2.0
        });
        let [x, y] = view.area_point([x, y]).unwrap();
        // In the window, the zoom unmoved.
        assert!(
            (0.0..250.0).contains(&x) && (0.0..250.0).contains(&y),
            "{at}: {x} {y}"
        );
        scales.push(view.scale());
    }
    assert!(scales.iter().all(|scale| *scale == fit), "{scales:?}");

    // A double click: the second press brings the code of the first one nearer, the next of
    // the equal ones not gone to; Next after it goes on.
    let scale = |bench: &Bench| bench.session.view(w).unwrap().scale();
    let show = crate::Invocation {
        id: "barcodes.show".to_string(),
        settings: json!({ "row": 2, "go": null }),
    };
    assert!(bench.session.bring_nearer(w, &show));
    assert!(scale(&bench) > fit);
    assert_eq!(bench.session.open_code(w, 1, &found), Some((1, 0)));
    bench.run("barcodes.show", json!({ "row": 2, "go": "next" }));
    assert_eq!(bench.session.open_code(w, 1, &found), Some((1, 1)));

    bench.run("barcodes.show", json!({}));
    assert_eq!(bench.session.open_code(w, 1, &found), None);

    bench.run("barcodes.copy", json!({ "row": 1 }));
    assert_eq!(bench.session.take_copy().as_deref(), Some(WRONG));
    assert_eq!(bench.session.take_copy(), None);
    bench.run("barcodes.rows", json!({ "all": true }));
    assert!(bench.session.all_codes(w));
    for (id, settings, code) in [
        ("barcodes.copy", json!({ "row": 3 }), "barcodes.row"),
        ("barcodes.show", json!({ "row": 0 }), "barcodes.row"),
        // The row is there, its code is not.
        (
            "barcodes.copy",
            json!({ "row": 2, "code": 0 }),
            "command.settings",
        ),
        (
            "barcodes.copy",
            json!({ "row": 2, "code": 4 }),
            "command.settings",
        ),
        (
            "barcodes.popup",
            json!({ "code": 0, "open": true }),
            "command.settings",
        ),
        // The list's page out of range.
        ("barcodes.list", json!({ "page": 9 }), "barcodes.page"),
    ] {
        let mut cx = RunContext::new(&mut bench.session, Some(w), &bench.jobs);
        let error = bench.registrar.registry().run_json(&mut cx, id, settings);
        let error = error.unwrap_err();
        assert_eq!(error.code, code);
        if code == "command.settings" {
            assert!(error.args.contains(&("id", id.to_string())), "{error:?}");
            // The message prints the reason alone: it names the setting.
            let reason = error.args.iter().find(|(key, _)| *key == "reason");
            let named = reason.is_some_and(|(_, text)| text.starts_with("code "));
            assert!(named, "{error:?}");
        }
    }

    // A frame with no code has none to open, and no range of them is named.
    bench.frame([2.0, 2.0, 8.0, 6.0]);
    bench.settle();
    assert_eq!(bench.framed(), ("Read".to_string(), Vec::new()));
    let mut cx = RunContext::new(&mut bench.session, Some(w), &bench.jobs);
    let popup = json!({ "code": 1, "open": true });
    let registry = bench.registrar.registry();
    let error = registry.run_json(&mut cx, "barcodes.popup", popup);
    let reason = "code names nothing: no code is read in a frame of this window";
    let args = error.unwrap_err().args;
    assert!(args.contains(&("reason", reason.to_string())), "{args:?}");
}

/// A frame waits for the census only where the census decides its resolution: the page's planes,
/// from 4 to the engine's most, take a page this large at 300 or at 200 ppi, a small frame of it at
/// 300 whatever they are, and a much larger one at none.
#[test]
fn a_large_frame_waits_for_the_census() {
    let stub = Stub {
        page: Mutex::new([3401.6, 2834.6]),
        ..Stub::default()
    };
    let mut bench = Bench::of_stub("frame-census", &inks_pdf(), stub);
    let w = bench.window;
    let id = bench.session.views[&w].document.expect("a document");
    let known = bench.session.info.insert(id, InfoState::Reading);
    let known = known.expect("the census gathered");

    let calls = bench.stub.count();
    bench.frame([0.0, 0.0, 1200.0, 1000.0]);
    bench.settle();
    assert_eq!(
        (bench.framed().0.as_str(), bench.stub.count()),
        ("Waiting", calls)
    );
    let frame = bench.session.held_frame(w, Finder::BARCODES).cloned();
    let mut frame = frame.expect("a frame");
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    bench.settle();
    assert_eq!(bench.framed(), ("Read".to_string(), vec!["20".to_string()]));

    // The ppi planned, none for one that waits.
    let plan = |bench: &Bench, frame: &HeldFrame| {
        let plan = bench.session.frame_plan(&bench.session.views[&w], frame);
        plan.map(|plan| plan.map(|plan| plan.ppi))
            .map_err(|error| error.code)
    };
    let error = InfoState::Failed(crate::Error::new("info.read"));
    bench.session.info.insert(id, error);
    assert_eq!(plan(&bench, &frame), Ok(Some(200)), "the engine's most");
    bench.session.info.insert(id, known);
    assert_eq!(plan(&bench, &frame), Ok(Some(300)), "the page's own");
    bench.session.info.insert(id, InfoState::Reading);
    let side = 8200.0 * 72.0 / 25.4;
    *bench.stub.page.lock().unwrap() = [side; 2];
    frame.home = [0.0, 0.0, side, side];
    assert_eq!(plan(&bench, &frame), Err("barcodes.frame-large"));
}

/// a page on its side, its unit twice a point, through the engine.
#[test]
fn the_codes_of_a_page_stand_where_the_file_draws_them() {
    let stub = Arc::new(Stub::default());
    let mut bench = Bench::with(Arc::new(EngineRender), stub, "engine", &codes_pdf());
    let (held, tiles) = (
        bench.session.kept_held(),
        bench.session.tile_cache().stats(),
    );
    bench.frame_page();
    let w = bench.window;
    let found = bench.session.codes_read(w, 1);
    assert!(found.unread.is_empty());
    assert_eq!(found.codes.len(), CODES.len());
    // The two wrong ones and the thin one take a look each, for a frame's looks are fixed once its
    // region is read (`AreaRead::frame_dues`).
    let looked = bench.session.held_codes(w, 1, |held| held.framed.clone());
    assert_eq!(looked, [3]);
    assert_eq!(bench.session.kept_held(), held, "not the document's store");
    assert_eq!(bench.session.tile_cache().stats(), tiles, "nor its tiles");

    let unit = f64::from(mm(1.0)) / 2.0;
    let mut wrong = 0;
    for code in &CODES {
        let [left, bottom, right, top] = code.rect().map(f64::from);
        let own = [[left, bottom], [left, top], [right, top], [right, bottom]];
        let here = found.codes.iter().find(|found| {
            let corners = found.page.iter().flatten().zip(own.iter().flatten());
            corners
                .into_iter()
                .all(|(at, of)| (at / unit - of).abs() < 0.5)
        });
        let here = here.unwrap_or_else(|| panic!("{}: {:#?}", code.text, found.codes));
        assert_eq!((here.code.text.as_str(), here.turn), (code.text, 90));
        let ink = CodeInk {
            name: code.ink.to_string(),
            gaps: code.gaps,
        };
        assert_eq!(here.inks, [ink], "{}", code.text);
        assert_eq!(here.wrong, code.text == WRONG, "{}", code.text);
        wrong += usize::from(here.wrong);
        // As the page is shown: turned clockwise, its own lower left corner at the top left.
        let [x, y] = here.mm[0];
        assert!(
            (x - bottom).abs() < 0.5 && (y - left).abs() < 0.5,
            "{x} {y}"
        );
    }
    assert_eq!(
        (wrong, found.rows[0].codes.len(), found.rows.len()),
        (2, 2, 6)
    );
}

/// a frame reads its own region, in calls of whole tiles through the document's
/// store; it grows once where something cut meets it or nothing counts in it.
#[test]
fn a_frame_reads_its_region_and_grows_once() {
    let mut bench = Bench::new("frame");
    let tiles = bench.session.tile_cache().stats();
    let own = |bench: &Bench| {
        bench
            .session
            .documents
            .values()
            .any(|open| !open.codes.finders().is_empty())
    };
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    bench.settle();
    assert_eq!(bench.framed(), ("Read".to_string(), vec!["20".to_string()]));
    let calls = bench.stub.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "one call around the first code");
    let (_, ppi, region, _) = calls[0];
    assert_eq!((ppi, region.x % 256, region.y % 256), (300, 0, 0));
    assert_eq!(
        (region.width % 256, region.height % 256),
        (0, 0),
        "whole tiles"
    );
    assert_eq!(
        bench.session.tile_cache().stats(),
        tiles,
        "nothing in the tile cache"
    );
    assert!(!own(&bench), "the document's store");

    // A whole code and one half out: the cut one makes it grow, by the new strips alone.
    bench.frame([27.0, 9.0, 127.0, 29.0]);
    bench.settle();
    assert_eq!(bench.framed().1, ["20", "110"], "both read");
    let first = |call: &Call| call.1 == 300 && (256..1792).contains(&call.2.x) && call.2.y < 512;
    let more: Vec<Call> = bench.stub.calls.lock().unwrap()[1..].to_vec();
    assert_eq!(
        more.iter().filter(|call| first(call)).count(),
        2,
        "two calls first"
    );
    assert_eq!(more.len(), 6, "then the strips beside them");
    assert!(!own(&bench), "no store held after the answer");

    // An empty place: grown once, none found; a code whose middle is outside is not told.
    let before = bench.stub.count();
    bench.frame([20.0, 38.0, 40.0, 46.0]);
    bench.settle();
    assert_eq!(bench.framed(), ("Read".to_string(), Vec::new()));
    assert_eq!(
        bench.stub.count() - before,
        4,
        "the region and its three strips"
    );

    // The wrong code, on the other plate: its look, then Wrong.
    let before = bench.stub.count();
    bench.frame([109.0, 47.0, 147.0, 68.0]);
    bench.settle();
    let calls = bench.stub.calls.lock().unwrap()[before..].to_vec();
    let looks = calls.iter().filter(|call| call.1 > 300).count();
    let (_, found) = bench.session.code_frame(bench.window).unwrap();
    let wrong: Vec<bool> = found.codes.iter().map(|code| code.wrong).collect();
    assert_eq!((looks, wrong), (1, vec![true]), "its look, then Wrong");
}

/// a frame of more than one call waits for the memory, one of one call does not;
/// while one has something to read a search and the deeper zoom wait; Stop Drawing, the page,
/// `barcodes.clear` take it away with its call; another choice of layers reads it again.
#[test]
fn a_frame_waits_for_the_memory_and_goes_with_its_page() {
    let mut bench = Bench::of("frame-waits", &layers_pdf());
    let w = bench.window;
    let may = |bench: &Bench| {
        let view = bench.session.views.get(&w).unwrap();
        (
            bench.session.search_ready(),
            bench.session.deeper_may(w, view),
        )
    };
    let free = may(&bench);
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    assert_eq!(
        may(&bench),
        (false, false),
        "they wait for the frame, were {free:?}"
    );
    bench.settle();
    assert_eq!(may(&bench), free, "and not after it");

    bench.session.on_pressure(Pressure::Warning);
    let calls = bench.stub.count();
    bench.frame([17.0, 9.0, 127.0, 29.0]);
    bench.settle();
    assert_eq!(
        (bench.framed().0.as_str(), bench.stub.count()),
        ("Waiting", calls)
    );
    assert_eq!(
        may(&bench).1,
        free.1,
        "a frame that waits holds the deeper zoom not back"
    );
    // Stop Drawing takes the waiting frame away: nothing of it is read at `Normal`.
    bench.run("view.draw.stop", json!({}));
    assert_eq!(
        bench.framed().0,
        "none",
        "Stop Drawing: the waiting frame goes"
    );
    bench.session.on_pressure(Pressure::Normal);
    bench.settle();
    assert_eq!(bench.stub.count(), calls, "nothing read after Stop Drawing");
    bench.session.on_pressure(Pressure::Warning);
    bench.frame([17.0, 9.0, 127.0, 29.0]);
    bench.settle();
    assert_eq!(bench.framed().0, "Waiting");
    bench.session.on_pressure(Pressure::Normal);
    bench.settle();
    assert_eq!(bench.framed().1, ["20", "110"]);

    // Another choice of layers: read again.
    let calls = bench.stub.count();
    bench.layer(false);
    bench.settle();
    assert!(bench.stub.count() > calls, "read again");
    assert_eq!(bench.framed().0, "Read");
    bench.layer(true);
    bench.settle();

    tool::picked(&mut bench);
    let steps = [
        ("clear", 0),
        ("page", 1),
        ("document", 2),
        ("Escape", 3),
        ("tool", 4),
        ("Stop Drawing", 5),
    ];
    for (what, end) in steps {
        bench.stub.let_through(0);
        bench.frame([17.0, 9.0, 52.0, 29.0]);
        bench.until("the frame's call", flying);
        // "Reading…" after 0.3 s wakes the loop.
        let Some((frame, _)) = bench.session.code_frame(w) else {
            panic!("{what}: a frame")
        };
        let FrameState::Reading { since } = frame.state else {
            panic!("{what}: {:?}", frame.state)
        };
        let wakes = bench.session.wake_at();
        assert!(
            wakes.is_some_and(|at| at <= since + READING),
            "{what}: {wakes:?}"
        );
        match end {
            0 => _ = bench.run("barcodes.clear", json!({})),
            1 => bench.go(2),
            2 => bench.open("frame-other", &layers_pdf()),
            3 => {
                let mut barcode = tool::barcode(&bench);
                let Reply::Run(clear) = tool::escape(&bench, barcode.as_mut()) else {
                    panic!("Escape clears the frame")
                };
                bench.run(&clear.id, clear.settings);
            }
            4 => {
                bench.run("tool.pick", json!({ "id": "view.hand" }));
                bench.run("tool.pick", json!({ "id": crate::BARCODE }));
            }
            _ => _ = bench.run("view.draw.stop", json!({})),
        }
        bench.session.poll(&bench.jobs);
        bench.stub.let_all();
        bench.settle();
        assert!(!flying(&bench), "{what}: its call stopped");
        assert_eq!(bench.framed().0, "none", "{what}");
        bench.go(1);
        bench.settle();
    }
}

/// View's own guest, with what View read of its last frame and what its looks gave.
struct Heard(Box<dyn wire::Guest>, Arc<Mutex<Option<FrameRead>>>);

impl wire::Guest for Heard {
    fn declare(&self) -> wire::Declaration {
        self.0.declare()
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        if let wire::Request::Found { output, .. } = &request {
            let mut read = self.1.lock().unwrap();
            match output {
                wire::Output::Codes(handed) => {
                    *read = handed.of::<Handed>().map(|handed| handed.read.clone());
                }
                wire::Output::Native(made) => {
                    let looks = made.of::<Vec<Look>>().expect("a look's");
                    let read = read.as_mut().expect("the region first");
                    read.looked += 1;
                    read.looks.extend(looks.iter().cloned());
                }
                _ => {}
            }
        }
        self.0.handle(reach, request)
    }
}

/// the gathering alone, with no drawing: a record of 200 ppi and one of 300 over the same
/// codes give each code once, where it stands.
#[test]
fn a_record_of_200_ppi_gathers_with_one_of_300() {
    let read = Arc::new(Mutex::new(None));
    let of = Arc::clone(&read);
    let heard = move || -> Box<dyn wire::Guest> {
        Box::new(Heard(
            ifpdf_view_codes::barcodes::guest::guest(),
            Arc::clone(&of),
        ))
    };
    let mut registrar = Registrar::new();
    registrar.add(&ViewWithout(&[BARCODES])).unwrap();
    registrar.guest_module(Arc::new(heard)).unwrap();
    let mut bench = Bench::of_registrar(registrar, "gather", &inks_pdf(), Stub::default());
    bench.frame_page();
    let view = bench.session.view(bench.window).unwrap();
    let read = read.lock().unwrap().take().expect("a frame read");
    let codes = Record::new(AreaRead::framed(read), ());
    let read = &codes.read;
    let asked: Vec<String> = (read.plates.iter())
        .filter(|plate| view.inks.kind(&plate.name) != ifpdf_view_drawing::InkKind::Technical)
        .map(|plate| plate.name.clone())
        .collect();
    let alone = codes.gather(&asked, false, &()).found;
    assert_eq!(alone.codes.len(), 4);
    let by = 200.0 / 300.0;
    let scaled = |rect: [f64; 4]| rect.map(|side| side * by);
    let looks = read.looks.iter().map(|look| Look {
        place: scaled(look.place),
        answer: look.answer.clone().scaled(by),
        ..look.clone()
    });
    let (width, height) = raster(PAGE, 300);
    let [x1, y1] = [width, height].map(|side| f64::from(side) * by);
    let low = FrameRead {
        ppi: 200,
        to_page: read.to_page,
        within: [0.0, 0.0, x1, y1],
        answers: (read.plates.iter())
            .map(|plate| (plate.name.clone(), plate.answer.clone().scaled(by)))
            .collect(),
        looks: looks.collect(),
        looked: read.looked,
    };
    let low = Record::new(AreaRead::framed(low), ());
    let both = gather([(&codes, false), (&low, true)].into_iter(), &asked, &()).found;
    let place = |found: &super::Found| {
        let mut out: Vec<[i64; 2]> = (found.codes.iter())
            .map(|code| code.mm[0].map(|side| (side * 10.0).round() as i64))
            .collect();
        out.sort_unstable();
        out
    };
    assert_eq!(place(&both), place(&alone));
}

/// The engine, with the page records its store holds as each call of the frame begins.
#[derive(Default)]
/// Of each call from 300 ppi on, its page and the page records its store held.
struct Stores(Mutex<Vec<(usize, u64)>>);

impl Render for Stores {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        if request.ppi >= 300 {
            let held = request.kept.as_ref().map_or(0, Kept::pages);
            self.0.lock().unwrap().push((request.page, held));
        }
        EngineRender.plates(document, request)
    }

    fn composite(
        &self,
        d: &Document,
        tile: &Tile,
        i: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        EngineRender.composite(d, tile, i)
    }

    fn tints(&self, d: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        EngineRender.tints(d, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        EngineRender.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        EngineRender.to_lab(color)
    }

    fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        EngineRender.size(d, page)
    }

    fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        EngineRender.raster(d, page, ppi)
    }

    fn boxes(&self, d: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        EngineRender.boxes(d, page)
    }
}

/// a frame of more than one call: one store for all of them, the search's own. Its guest is
/// told the trim box of the page as shown, a point (x, y) of the page at (2y, 2x).
#[test]
fn a_frame_of_two_calls_draws_through_one_store() {
    let render = Arc::new(Stores::default());
    let stub = Arc::new(Stub::default());
    let more = "/Rotate 90 /UserUnit 2 /TrimBox [20 30 120 180]";
    let file = codes_page_pdf(&CODES, [100.0, 140.0], (2.0, more));
    let mut bench = Bench::with(render.clone(), stub, "stores", &file);
    let held = bench.session.kept_held();
    // The page whole: the frame is cut to it.
    let far = 1.0e5;
    let rect = json!({ "page": 1, "left": -far, "top": far, "right": far, "bottom": -far });
    bench.run("barcodes.frame", rect);
    bench.settle();
    let stores: Vec<u64> = render.0.lock().unwrap().iter().map(|of| of.1).collect();
    assert!(stores.len() >= 2, "{stores:?}");
    assert!(
        stores[0] == 0 && stores[1..].iter().all(|pages| *pages > 0),
        "each later call finds what the first one kept: {stores:?}"
    );
    assert_eq!(bench.session.kept_held(), held, "not the document's store");
    let at = bench.session.code_frame_at(bench.window).expect("a frame");
    assert_eq!(at.trim, Some([60.0, 40.0, 360.0, 240.0]));
}

/// View's own guest, the frame alone, over a code with a wrong
/// check digit: its content and its check wrong, no line of its inks or its sizes, in the pop-up,
/// the section and the list; with the pop-ups off the status line says the frame's state.
#[test]
fn the_frame_alone_reads_a_code_and_its_check() {
    let mut bench = Bench::new("own");
    let w = bench.window;
    bench.pick(true);
    bench.frame([109.0, 47.0, 147.0, 68.0]);
    bench.settle();
    assert_eq!(
        bench.framed(),
        ("Read".to_string(), vec!["112".to_string()])
    );

    let (_, tags) = (bench.session.frame_tags(w, Finder::BARCODES)).expect("its pop-up");
    let [tag] = &tags[..] else {
        panic!("one pop-up: {}", tags.len())
    };
    bench.run("barcodes.show", json!({ "row": 1 }));
    let open = (bench.barcodes).settings(&PanelView::new(&bench.session, w));
    let of = |content: &dyn std::fmt::Debug| format!("{content:?}");
    for (what, said) in [("the pop-up", of(&tag.rows)), ("the row", of(&open))] {
        assert!(said.contains("333937"), "{what}: {said}");
        assert!(
            said.contains("code-digit") && said.contains("wrong: true"),
            "{what}: {said}"
        );
        assert!(!said.contains("code-ink"), "{what}: {said}");
    }
    assert!(tag.wrong);
    let list = bench.list();
    let code = list["codes"][0].as_object().unwrap();
    assert_eq!(
        (code["check"]["verdict"].as_str(), code["framed"].as_bool()),
        (Some("wrong"), Some(true))
    );
    assert!(
        !code.contains_key("inks") && !code.contains_key("measured"),
        "{code:?}"
    );

    bench.run("barcodes.popups", json!({ "on": false }));
    bench.frame([2.0, 2.0, 8.0, 6.0]);
    bench.settle();
    let said = of(&bench.session.codes_status(w));
    assert!(said.contains("status-frame-none"), "{said}");
}


fn page_with_a_rule() -> Stub {
    let stub = Stub::default();
    // The wrong code is told by its second look alone, at 1200 ppi.
    for ppi in [300, 1200] {
        let (width, height) = raster(PAGE, ppi);
        let mut plates = [(); 2].map(|()| Painted {
            width,
            height,
            ppi: f64::from(ppi),
            samples: vec![0; width as usize * height as usize],
        });
        let how = |at| How {
            at,
            module: 0.33,
            height: 15.0,
            ..How::default()
        };
        let [_, y0, x1, y1] = draw(&mut plates[0], &code(BESIDE), &how(FIRST));
        plates[0].fill([x1 + 0.66, y0, x1 + 0.96, y1], 255);
        draw(&mut plates[0], &code(WRONG), &how([20.0, 40.0]));
        (stub.painted.lock().unwrap()).insert(ppi, Arc::new(plates));
    }
    stub
}

/// The content of the ITF-14 of [`page_with_a_rule`].
const BESIDE: &str = "15400141288763";

/// A code beside a rule is told with the word of its quiet zone, and it alone: in the list, in its
/// open row and in its pop-up, no fault of it anywhere.
#[test]
fn a_code_beside_a_rule_says_so() {
    let mut bench = Bench::of_stub("quiet", &inks_pdf(), page_with_a_rule());
    let w = bench.window;
    bench.pick(true);
    const FRAMED: [f64; 4] = [12.0, 5.0, 85.0, 60.0];
    bench.frame(FRAMED);
    bench.settle();
    let list = bench.list();
    let listed = |of: &str| {
        let codes = list["codes"].as_array().unwrap();
        let code = codes.iter().find(|code| code["text"] == *of);
        code.unwrap_or_else(|| panic!("{of} in {list}")).clone()
    };
    let (beside, other) = (listed(BESIDE), listed(WRONG));
    assert_eq!([&beside["row"], &other["row"]], [2, 1], "{list}");
    assert_eq!(beside["quiet_zone_not_free"], true, "{beside}");
    assert_eq!(other["quiet_zone_not_free"], false, "{other}");
    let keys = |code: &Value| {
        let code = code.as_object().expect("an object").keys();
        code.cloned().collect::<Vec<_>>()
    };
    let mut every = vec![
        "row",
        "type",
        "text",
        "reversed",
        "add_on",
        "check",
        "turn",
        "corners",
        "parts",
        "rest",
        "framed",
        "quiet_zone_not_free",
    ];
    every.sort_unstable();
    let mut told = keys(&beside);
    told.sort_unstable();
    assert_eq!(told, every);

    // The value of the line of the quiet zone in what is open, and whether it is red.
    let quiet = |items: &[Content]| detail_lines(items, "code-quiet");
    let word = vec![(crate::session::quality::key("code-quiet-taken"), false)];
    for (number, code, wanted) in [(2, 1, word), (1, 2, Vec::new())] {
        bench.run("barcodes.show", json!({ "row": number }));
        bench.settle();
        let open = (bench.barcodes).settings(&PanelView::new(&bench.session, w));
        assert_eq!(content_lines(&open).len(), 1, "row {number} is open");
        assert_eq!(quiet(&open), wanted, "row {number}");
        // The row has taken the frame's pop-ups away with the tool.
        bench.frame(FRAMED);
        bench.settle();
        bench.run("barcodes.popup", json!({ "code": code, "open": true }));
        let (_, tags) = (bench.session.frame_tags(w, Finder::BARCODES)).expect("its pop-ups");
        let popups: Vec<Content> = tags.into_iter().map(|tag| tag.rows).collect();
        assert_eq!(quiet(&popups), wanted, "the pop-up of code {code}");
    }
}

/// The words of View's own guest, in both languages: what
/// the Extensions tab says of it, and its list without the ink. The status line says nothing of a
/// place a frame could not read, which is listed, and counts the code one has read.
#[test]
fn the_frame_alone_speaks_of_what_a_frame_reads() {
    let mut own = Bench::new("words");
    let told = |bench: &Bench, tag: &str| {
        let mut guests = bench.registrar.guests().iter();
        let guest = guests.find(|guest| guest.id() == BARCODES).unwrap();
        let about = crate::TextKey::message(guest.about().about.clone());
        [
            about,
            crate::TextKey::command_description(super::BARCODES_LIST),
        ]
        .map(|key| {
            let texts = bench.registrar.text_tables();
            texts.get(&crate::Language::new(tag), &key, &[]).unwrap()
        })
    };
    let english = "Frame a barcode on the page to read its type, its content and its check digit.";
    let russian = "Считывает штрихкод, обведённый рамкой на странице: показывает его тип, данные и \
        контрольную цифру.";
    for (tag, words, ink) in [("en", english, "ink"), ("ru", russian, "краск")] {
        let [about, list] = told(&own, tag);
        assert_eq!(about, words);
        assert!(!list.contains(ink), "{list}");
    }

    let id = own.session.views[&own.window].document.unwrap();
    own.session.documents.get_mut(&id).unwrap().codes.look_bits = Some(0);
    own.frame([109.0, 47.0, 147.0, 68.0]);
    own.settle();
    let list = own.list();
    assert_eq!((codes(&list).len(), unread(&list)), (0, 1));
    assert_eq!(said(&own).1, "");
    own.frame([17.0, 9.0, 52.0, 29.0]);
    own.settle();
    assert_eq!(codes(&own.list()), ["20"]);
    assert_ne!(said(&own).1, "");
}

/// "Reading…" of a frame of more than one call tells the part of its calls made.
#[test]
fn reading_a_frame_of_more_calls_tells_its_percent() {
    let mut bench = Bench::of("frame-percent", &codes_pdf());
    let w = bench.window;
    bench.stub.let_through(1);
    let far = 1.0e5;
    let rect = json!({ "page": 1, "left": -far, "top": far, "right": far, "bottom": -far });
    bench.run("barcodes.frame", rect);
    let made = |bench: &Bench| {
        let frame = bench.session.code_frame(bench.window);
        frame.and_then(|(frame, _)| frame.calls.percent())
    };
    bench.until("one call made, the next held", |bench| {
        made(bench).is_some_and(|n| n > 0)
    });
    // The frame tells of its reading once it lasts longer than `READING`; the wake is armed for it.
    bench.until("the frame reads for long", |bench| {
        let tags = bench.session.frame_tags(w, Finder::BARCODES);
        tags.is_some_and(|(_, tags)| !tags.is_empty())
    });
    let n = made(&bench).expect("more than one call");
    let (_, tags) = bench
        .session
        .frame_tags(w, Finder::BARCODES)
        .expect("the frame's pop-up");
    let said = format!("{:?}", tags.first().map(|tag| &tag.rows));
    let percent = format!("(\"n\", \"{n}\")");
    let told = ["codes-reading", "codes-percent", &percent];
    assert!(told.iter().all(|part| said.contains(part)), "{said}");
    // With the pop-ups off nothing stands at the frame: the status line says it.
    assert!(
        bench.session.codes_status(w).is_none(),
        "the pop-up says it"
    );
    bench.run("barcodes.popups", json!({ "on": false }));
    assert!(bench.session.frame_tags(w, Finder::BARCODES).is_none());
    let said = format!("{:?}", bench.session.codes_status(w));
    assert!(said.contains("status-frame-reading"), "{said}");
    bench.run("barcodes.popups", json!({ "on": true }));
    bench.stub.let_all();
    // Its looks are jobs of their own, learned of after the region: counted, and the percent never
    // falls.
    let told = std::cell::RefCell::new(vec![(1, n)]);
    bench.until("the frame read", |bench| {
        let (frame, _) = bench.session.code_frame(bench.window).expect("held");
        let now = frame.calls.percent().expect("more than one call");
        let done = frame.calls.done.load(Ordering::Relaxed);
        told.borrow_mut().push((done, now));
        matches!(frame.state, FrameState::Read)
    });
    let told = told.into_inner();
    assert!(told.is_sorted_by_key(|(_, now)| *now), "{told:?}");
    let looks = |call: &&Call| call.1 != 300;
    let looks = bench
        .stub
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(looks)
        .count();
    assert!(looks > 0, "a look among its calls");
    let all = told.last().expect("told").0;
    let mut early = told.iter().filter(|(done, _)| done + 1 < all);
    assert!(early.all(|(_, now)| *now < 99), "{told:?}");
}

/// while a frame has something to read the ring may not start.
#[test]
fn a_frame_holds_the_ring_back() {
    // Before the bench, so gone after it.
    let folder = Folder::new("frame-ring-store");
    let mut bench = Bench::new("frame-ring");
    let store = TileStore::open(&folder.0, 1 << 30).unwrap();
    bench
        .session
        .set_tile_cache(TileCache::new(1 << 30, Some(store)));
    bench.session.set_around(Around::One);
    bench.session.set_rest(Duration::from_secs(30));
    let w = bench.window;
    bench.pan(-300.0);
    bench.until("the ring may start", |bench| bench.session.around_ready(w));
    bench.stub.let_through(0);
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    assert!(!bench.session.around_ready(w), "the frame first");
    bench.stub.let_all();
}



#[test]
fn a_need_of_its_window_lets_a_frame_go_and_it_comes_again() {
    let mut bench = Bench::new("frame-need");
    bench.stub.let_through(0);
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    bench.until("the frame's call", flying);
    let views = bench.stub.views();
    bench.pan(-5.0);
    bench.session.poll(&bench.jobs);
    assert!(flying(&bench), "a pan that asks nothing");
    assert_eq!(bench.stub.views(), views, "a pan that asks nothing");
    to_corner(&mut bench.session, bench.window, [true, false]);
    bench.until("the need's calls", |bench| bench.stub.views() > views);
    bench.stub.let_all();
    bench.settle();
    let calls = bench.stub.calls.lock().unwrap().clone();
    let stopped: Vec<bool> = calls.iter().map(|call| call.3).collect();
    assert_eq!(stopped, [true, false], "let go, then read again");
    assert_eq!(bench.framed().1, ["20"]);
}



#[test]
fn a_frame_starts_beside_another_window_and_its_sharp_box_waits() {
    let mut bench = Bench::new("frame-two");
    let (first, second) = (bench.window, bench.session.open_window());
    bench.session.set_area(second, 250.0, 250.0, 1.0);
    bench.window = second;
    bench.open("frame-two-2", &layers_pdf());
    bench.session.set_zoom(second, Zoom::Scale(1.25), None);
    bench.settle();
    bench.window = first;

    bench.stub.gate.store(true, Ordering::SeqCst);
    bench.session.set_zoom(second, Zoom::Scale(2.0), None);
    bench.until("the other picture held", flying);
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    bench.until("the frame read", |bench| bench.framed().0 == "Read");
    assert!(flying(&bench), "the other picture still held");
    bench.stub.gate.store(false, Ordering::SeqCst);
    bench.settle();

    bench.stub.let_through(0);
    bench.frame([109.0, 47.0, 147.0, 68.0]);
    bench.until("the frame's call", flying);
    let views = bench.stub.views();
    let at = (bench.session.view(second).unwrap())
        .user_point([100.0, 100.0])
        .expect("on the page");
    bench.session.set_deeper(second, Some((at, None, 2)));
    for _ in 0..20 {
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(bench.stub.views(), views, "after the frame's calls");
    bench.stub.let_all();
    bench.until("the sharp box", |bench| bench.stub.views() > views);
    bench.settle();
    assert_eq!(bench.framed().0, "Read");
}

#[path = "barcode_tool_tests.rs"]
mod tool;

#[path = "pass_tests.rs"]
mod passes;






fn turned_page() -> [(&'static str, How); 6] {
    let how = |at: [f64; 2], angle: f64| How {
        at,
        module: 0.33,
        height: 10.0,
        angle,
        ..How::default()
    };
    let turned = how([15.0, 8.0], 30.0);
    // The neighbor's middle 11 mm from the turned one's along its bars, clockwise 30° from down.
    let middle = |text: &str, how: &How| {
        let [x0, y0, x1, y1] = around_code(text, how, 0.0);
        [(x0 + x1) / 2.0, (y0 + y1) / 2.0]
    };
    let [x, y] = middle(SOUND, &turned);
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let next = [x - 11.0 * sin, y + 11.0 * cos];
    let mut beside = how([0.0, 0.0], 30.0);
    let [u, v] = middle(NEIGHBOR, &beside);
    beside.at = [next[0] - u, next[1] - v];
    let low = How {
        height: 8.0,
        ..how([110.0, 22.0], 12.0)
    };
    let fine = How {
        at: [68.0, 45.0],
        module: 0.13,
        height: 8.0,
        angle: 45.0,
        ..How::default()
    };
    [
        (SOUND, how([15.0, 70.0], 0.0)),
        (SOUND, turned),
        (NEIGHBOR, beside),
        (SOUND, how([110.0, 5.0], 0.0)),
        (SOUND, low),
        (SOUND, fine),
    ]
}


const NEIGHBOR: &str = "2987654321096";

/// The rectangle around a code in mm, grown by `by`.
fn around_code(text: &str, how: &How, by: f64) -> [f64; 4] {
    let drawn = corners(&code(text), how);
    drawn.iter().fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[x0, y0, x1, y1], [x, y]| {
            [
                x0.min(x - by),
                y0.min(y - by),
                x1.max(x + by),
                y1.max(y + by),
            ]
        },
    )
}

/// Which codes of [`turned_page`] stand in `found`, each by its content and its corners within a
/// module of the drawn ones, in any order; panics on a code found that is none of them.
fn which(found: &[FoundCode]) -> Vec<usize> {
    let page = turned_page();
    let mut out: Vec<usize> = found
        .iter()
        .map(|found| {
            let along = |(text, how): &(&str, How)| {
                let drawn = corners(&code(text), how);
                found.code.text == *text
                    && drawn.iter().all(|[x, y]| {
                        let near = |[u, v]: &[f64; 2]| (u - x).hypot(v - y) <= how.module;
                        found.mm.iter().any(near)
                    })
            };
            let at = page.iter().position(along);
            at.unwrap_or_else(|| panic!("a code none of the page's: {:?}", found.mm))
        })
        .collect();
    out.sort_unstable();
    out
}

/// a frame around a turned code, another turned alike 1 mm off along its bars, whose
/// middle the frame holds too: one call, no growth, no place not read, the codes' corners along
/// them.
#[test]
fn a_frame_reads_a_turned_code_beside_another() {
    let mut bench = Bench::turned("turned-frame");
    let [_, (text, turned), ..] = turned_page();
    // Wide enough that its tiles hold both codes' upright areas: they cut nothing then.
    let [x0, y0, x1, y1] = around_code(text, &turned, 9.0);
    let calls = bench.stub.count();
    bench.frame([x0, y0, x1, y1]);
    bench.settle();
    let w = bench.window;
    let (frame, found) = bench.session.code_frame(w).unwrap();
    assert_eq!(format!("{:?}", frame.state), "Read");
    assert_eq!((which(&found.codes), found.unread.len()), (vec![1, 2], 0));
    assert_eq!(bench.stub.count() - calls, 1, "one call, no growth");
}

/// turned codes as the engine paints them, on a page as `codes_pdf()`'s (`/Rotate 90`,
/// `/UserUnit 2`): an EAN-13 at 30°, a Code 128 at 300°, the QR code `IFPDF VIEW 1` at 20°, a Data
/// Matrix at 45°, a straight EAN-13. All read with no look; each turn as the file draws it, seen
/// on the page as shown; the corners within 0.5 mm of the drawn ones.
#[test]
fn turned_codes_stand_where_the_file_draws_them() {
    let page = [
        CodeDrawn::of(SOUND, "ean13", [30.0, 10.0], (0.33, 15.0), 30.0),
        CodeDrawn::of("LOT-12345", "code128", [20.0, 120.0], (0.3, 15.0), 300.0),
        CodeDrawn::of("IFPDF VIEW 1", "qr", [65.0, 60.0], (0.5, 0.0), 20.0),
        CodeDrawn::of("ab1", "dm", [70.0, 115.0], (0.5, 0.0), 45.0),
        CodeDrawn::of(SOUND, "ean13", [10.0, 60.0], (0.33, 15.0), 0.0),
    ];
    let file = codes_page_pdf(&page, [100.0, 140.0], (2.0, "/Rotate 90 /UserUnit 2"));
    let stub = Arc::new(Stub::default());
    let mut bench = Bench::with(Arc::new(EngineRender), stub, "engine-turned", &file);
    bench.frame_page();
    let w = bench.window;
    let found = bench.session.codes_read(w, 1);
    let read: Vec<(&str, u16, [f64; 2])> = (found.codes.iter())
        .map(|code| (code.code.text.as_str(), code.turn, code.page[0]))
        .collect();
    let unread: Vec<[f64; 2]> = found.unread.iter().map(|place| place.page[0]).collect();
    assert!(unread.is_empty(), "{read:?} {unread:?}");
    assert_eq!(found.codes.len(), page.len(), "{read:?}");
    let looked = bench.session.held_codes(w, 1, |held| held.framed.clone());
    assert_eq!(looked, [0]);
    let unit = f64::from(mm(1.0)) / 2.0;
    for code in &page {
        let drawn = code.corners().map(|corner| corner.map(f64::from));
        let here = found.codes.iter().find(|found| {
            let near = |[x, y]: &[f64; 2]| {
                (found.page.iter()).any(|[u, v]| (u / unit - x).hypot(v / unit - y) < 0.5)
            };
            found.code.text == code.text && drawn.iter().all(near)
        });
        let here = here.unwrap_or_else(|| panic!("{}: {:#?}", code.text, found.codes));
        // Shown turned clockwise by a quarter: a turn counterclockwise in the page's own space is
        // seen as a quarter less it, clockwise.
        let seen = (90.0 - f64::from(code.turn)).rem_euclid(360.0).round() as u16;
        assert_eq!(here.turn, seen, "{}", code.text);
    }
}

/// Pharmacodes as the engine paints them, on [`pharmacodes_pdf`]'s page as
/// `codes_pdf()`'s: each read once, its type, readings and turn as shown, its corners within
/// 0.5 mm of the drawn ones; the two 25s one row, each with its own content line, the EAN-13
/// another; Copy, the open row's and the pop-up's, gives the content line shown; bars 4 and 4.5 mm
/// high are read in a frame.
#[test]
fn pharmacodes_stand_where_the_file_draws_them_in_rows_of_their_two_readings() {
    let stub = Arc::new(Stub::default());
    let file = pharmacodes_pdf();
    let mut bench = Bench::with(Arc::new(EngineRender), stub, "engine-pharmacode", &file);
    bench.frame_page();
    let list = bench.list();
    let codes = list["codes"].as_array().unwrap();
    assert_eq!(
        (codes.len(), unread(&list)),
        (PHARMACODES.len(), 0),
        "{list:#}"
    );
    // Shown turned clockwise by a quarter: a page point (x, y) mm stands x mm from the top and y
    // from the left.
    let shown = |[x, y]: [f32; 2]| [f64::from(y), f64::from(x)];
    // Each by its turn as shown, brought to 270 to 89 where it is a Pharmacode: its text, its other
    // reading, its turn, its content line.
    let expected = [
        ("pharmacode", "25", json!("20"), 0, "→ 25  ← 20"),
        ("pharmacode", "20", json!("25"), 270, "↑ 20  ↓ 25"),
        (
            "pharmacode",
            "100000",
            json!("99680"),
            30,
            "→ 100000  ← 99680",
        ),
        (
            "ean-13",
            "4006381333931",
            Value::Null,
            90,
            "4 006381 333931",
        ),
    ];
    let found = bench.session.codes_read(bench.window, 1);
    let mut rows = Vec::new();
    for (drawn, (kind, text, reversed, turn, line)) in PHARMACODES.iter().zip(expected) {
        let near = |listed: &&Value| {
            let at: Vec<[f64; 2]> = serde_json::from_value(listed["corners"].clone()).unwrap();
            (drawn.corners().map(shown).iter())
                .all(|[x, y]| at.iter().any(|[u, v]| (u - x).hypot(v - y) < 0.5))
        };
        let listed = (codes.iter().find(near)).unwrap_or_else(|| panic!("{text}: {list:#}"));
        let seen = (
            &listed["type"],
            &listed["text"],
            &listed["reversed"],
            &listed["turn"],
        );
        let wanted = (&json!(kind), &json!(text), &reversed, &json!(turn));
        assert_eq!(seen, wanted, "{text}");
        let code = (found.codes.iter())
            .find(|code| code.code.text == text && code.turn == turn)
            .unwrap();
        assert_eq!(
            ifpdf_view_codes::barcodes::section::printed(&code.code).0,
            line
        );
        rows.push(listed["row"].as_u64().unwrap());
    }
    assert_eq!(rows[0], rows[1], "the two 25s, one row");
    assert!(rows[2] != rows[0] && rows[3] != rows[0] && rows[2] != rows[3]);
    // The open row's Content line is the code's shown, "2 of 2" the 25 seen at 90°.
    for at in [0, 1] {
        bench.run("barcodes.show", json!({ "row": rows[0], "go": "next" }));
        bench.settle();
        let row = usize::try_from(rows[0]).unwrap() - 1;
        let open = bench.session.open_code(bench.window, 1, &found);
        assert_eq!(open, Some((row, at)));
    }
    let panel = bench
        .barcodes
        .settings(&PanelView::new(&bench.session, bench.window));
    let seen = content_lines(&panel);
    let wanted = Text::Join(vec![Text::Plain("↑ 20  ↓ 25".to_string())]);
    assert_eq!(seen, [wanted], "{panel:#?}");
    // The open row's Copy gives the line shown, the second 25's.
    let [copy] = copies(&panel)[..] else {
        panic!("{panel:#?}")
    };
    bench.run(&copy.id, copy.settings.clone());
    assert_eq!(bench.session.take_copy().as_deref(), Some("↑ 20  ↓ 25"));
    bench.run("barcodes.copy", json!({ "row": rows[2] }));
    let copied = bench.session.take_copy();
    assert_eq!(copied.as_deref(), Some("→ 100000  ← 99680"));
    // The pop-up's Copy of the 25 seen at 90°, in a frame of the page again, the row having taken
    // the first away with the tool: the row's second code, its own line.
    bench.frame_page();
    let (_, framed) = bench.session.code_frame(bench.window).unwrap();
    let number = (framed.codes.iter())
        .position(|code| code.code.text == "20" && code.turn == 270)
        .unwrap();
    bench.run(
        "barcodes.popup",
        json!({ "code": number + 1, "open": true }),
    );
    let (_, tags) = bench
        .session
        .frame_tags(bench.window, Finder::BARCODES)
        .expect("the frame's pop-ups");
    let popups: Vec<Content> = tags.into_iter().map(|tag| tag.rows).collect();
    let [copy] = copies(&popups)[..] else {
        panic!("{popups:#?}")
    };
    assert_eq!(copy.settings, json!({ "row": rows[0], "code": 2 }));
    bench.run(&copy.id, copy.settings.clone());
    assert_eq!(bench.session.take_copy().as_deref(), Some("↑ 20  ↓ 25"));



    let short = [
        CodeDrawn {
            height: 4.0,
            ..PHARMACODES[0]
        },
        CodeDrawn {
            height: 4.5,
            at: [60.0, 40.0],
            turn: 90.0,
            ..PHARMACODES[2]
        },
    ];
    let file = codes_page_pdf(&short, [100.0, 140.0], (2.0, "/Rotate 90 /UserUnit 2"));
    let stub = Arc::new(Stub::default());
    let name = "engine-pharmacode-frame";
    let mut bench = Bench::with(Arc::new(EngineRender), stub, name, &file);
    bench.frame_page();
    let (_, found) = bench.session.code_frame(bench.window).unwrap();
    let mut read: Vec<_> = (found.codes.iter())
        .map(|code| (code.code.kind, code.code.text.as_str()))
        .collect();
    read.sort_unstable();
    let wanted = [(Type::Pharmacode, "100000"), (Type::Pharmacode, "25")];
    assert_eq!(read, wanted, "{:?}", bench.framed());
    assert!(found.unread.is_empty());
}

/// The Copy buttons of the rows open.
fn copies(items: &[Content]) -> Vec<&Invocation> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Content::List(items) => out.extend(copies(items)),
            Content::Buttons { first, second, .. } => {
                let runs = [Some(first), second.as_ref()].into_iter().flatten();
                out.extend(
                    runs.map(|(_, run)| run)
                        .filter(|run| run.id == "barcodes.copy"),
                );
            }
            Content::Own(own) => {
                if let Some(ViewKind::Places { right, copy, .. }) = ViewKind::of(own) {
                    out.extend(right.iter().map(|(_, run)| run).chain(copy));
                }
            }
            _ => {}
        }
    }
    out
}

/// The lines `name` of the codes open, the value of each and whether it is red.
fn detail_lines(items: &[Content], of: &str) -> Vec<(Text, bool)> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Content::List(items) => out.extend(detail_lines(items, of)),
            Content::Detail { name, value, wrong } if *name == crate::session::quality::key(of) => {
                out.push((value.clone(), *wrong));
            }
            _ => {}
        }
    }
    out
}

/// The values of the list's Content lines, of the rows open.
fn content_lines(items: &[Content]) -> Vec<Text> {
    let lines = detail_lines(items, "code-content").into_iter();
    lines.map(|(value, _)| value).collect()
}

/// a Pharmacode's content line, its first arrow the nearest of →, ↓, ←, ↑ to the
/// direction its first reading goes as shown, the level one at a tie, the second its opposite.
#[test]
fn a_pharmacode_s_arrows_go_by_its_turn() {
    for (turn, first, second) in [
        (0, '→', '←'),
        (45, '→', '←'),
        (46, '↓', '↑'),
        (270, '↑', '↓'),
        (315, '→', '←'),
    ] {
        // Its corners from its own lower left one, clockwise, turned clockwise on the plate (y
        // down) about its lower left corner.
        let (sin, cos) = f64::from(turn).to_radians().sin_cos();
        let turned = |[x, y]: [f64; 2]| [100.0 + x * cos - y * sin, 100.0 + x * sin + y * cos];
        let corners = [[0.0, 0.0], [0.0, -8.0], [7.0, -8.0], [7.0, 0.0]].map(turned);
        let code = read_code(Type::Pharmacode, "25", corners);
        assert_eq!(code.turn(), turn);
        let line = format!("{first} 25  {second} 20");
        assert_eq!(
            ifpdf_view_codes::barcodes::section::printed(&code),
            (line, 0),
            "{turn}"
        );
    }
}

/// a control character is printed by its abbreviation (RFC 20, 4.1) between single
/// angle quotes, and the same letters of a code in brackets as they are.
#[test]
fn a_control_character_is_printed_by_its_name() {
    let corners = [[0.0, 0.0], [0.0, -8.0], [8.0, -8.0], [8.0, 0.0]];
    for (text, line) in [
        ("A\u{1d}B", "A‹GS›B"),
        ("A\u{7f}B", "A‹DEL›B"),
        ("A<GS>B", "A<GS>B"),
    ] {
        let code = read_code(Type::DataMatrix, text, corners);
        let printed = ifpdf_view_codes::barcodes::section::printed(&code);
        assert_eq!(printed, (line.to_string(), 0));
    }
}

/// The heading's state and the section's words in the status line, in English.
fn said(bench: &Bench) -> (String, String) {
    let cx = PanelView::new(&bench.session, bench.window);
    let english = |text: Text| {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).unwrap();
        let lines = crate::panels::lines(registrar.text_tables(), &Content::Label(text));
        lines.concat().trim().to_string()
    };
    let right = match bench.barcodes.settings(&cx).into_iter().next() {
        Some(Content::Heading { right, .. }) => right.map(english).unwrap_or_default(),
        other => panic!("a heading: {other:?}"),
    };
    (right, english(bench.barcodes.status(&cx)))
}

/// a second look over the memory's bound leaves its place told as not read.
#[test]
fn a_look_over_its_bound_leaves_its_place_not_read() {
    let mut bench = Bench::new("look-bound");
    for open in bench.session.documents.values_mut() {
        open.codes.look_bits = Some(1);
    }
    bench.frame_page();
    let list = bench.list();
    assert_eq!(codes(&list), ["20", "110", "72"]);
    assert_eq!(unread(&list), 1, "{list}");
}

/// `codes_settings_from_before`: a session whose
/// store, read after the extensions registered as the application reads it, holds the key Barcodes
/// kept before it became an extension, off its default, shows the old value and keeps only the
/// extension's entry; `barcode_page`, which no field reads any more, is gone.
#[test]
fn codes_settings_from_before() {
    let mut bench = Bench::new("codes-before");
    let mut stored: Value =
        serde_json::from_str(&crate::Arrangement::defaults(&[]).to_json()).expect("the defaults");
    stored["barcode_page"] = json!(true);
    stored["barcode_popups"] = json!(false);
    let read = crate::Arrangement::from_json(&stored.to_string()).expect("the old form");
    bench.session.set_start_arrangement(read);

    let rows = (bench.barcodes).settings(&PanelView::new(&bench.session, bench.window));
    let popups = rows.iter().find_map(|row| match row {
        Content::Toggle { on, run, .. } if run.id == "barcodes.popups" => Some(*on),
        _ => None,
    });
    assert_eq!(popups, Some(false), "the pop-ups");

    let kept: Value =
        serde_json::from_str(&bench.session.start_arrangement().to_json()).expect("the store");
    assert_eq!(
        kept["extension_settings"],
        json!({ "view.barcodes": { "popups": false } }),
        "the extension's entry"
    );
    for key in ["barcode_page", "barcode_popups"] {
        assert!(kept.get(key).is_none(), "{key}: never written again");
    }
}

/// The red light is that of the picture shown. A solid orange over Magenta at 50 % is 211 in sRGB's
/// red there, 166 in linear light; by the inks summed as CMYK it would be 196.
/// Defect: a code's contrast is taken from another
/// picture than the one on the screen, up to 28 points of 100 apart.
#[test]
fn the_red_light_is_that_of_the_picture() {
    let orange = separation("Orange", [0.0, 0.6, 1.0, 0.0]);
    let resources = format!(
        "<< /ColorSpace << /Orange {orange} >> \
         /ExtGState << /GS0 << /OP true /op true /OPM 1 >> >> >>"
    );
    let content = b"/GS0 gs 0 0.5 0 0 k 0 0 40 40 re f /Orange cs 1 scn 0 0 40 40 re f";
    let pdf = pages_pdf(40.0, 40.0, &[(resources, content.to_vec())]);
    let document = Document::open(pdf).expect("the page opens");
    let region = Region {
        x: 0,
        y: 0,
        width: 40,
        height: 40,
    };
    let request = PlatesRequest {
        page: 1,
        ppi: 72,
        region,
        max_k: 1,
        kept: None,
        cancel: ifpdf_host::Cancel::new(),
        drawn: ifpdf_view_drawing::Drawn::default(),
        spots: None,
        ceiling: 1,
        rough: false,
    };
    let tiles = EngineRender.plates(&document, &request).expect("the tile");
    let ink = |plate: &Plate| ShownInk {
        name: plate.name.clone(),
        color: None,
        kind: InkKind::Normal,
        opacity: 0,
    };
    let shown = ShownInks {
        inks: tiles[0].plates.iter().map(ink).collect(),
        black: false,
        back: false,
        substrate: Substrate::default(),
        overlay: Overlay::Simple,
    };
    let red = super::red_light(&tiles, region, &document, &shown, &EngineRender);
    let middle = red.expect("the red light")[20 * 40 + 20];
    assert!(middle.abs_diff(166) <= 1, "{middle}");
}

/// a turn of Show Whole Media Box empties the list of the barcodes read, though the document
/// stays: the frame is gone with them, and a frame drawn again reads them again.
#[test]
fn a_turn_of_the_area_empties_the_list() {
    let page = [CodeDrawn::of(
        SOUND,
        "ean13",
        [30.0, 40.0],
        (0.33, 15.0),
        0.0,
    )];
    let cut = (1.0, "/CropBox [14 14 269 382]");
    let file = codes_page_pdf(&page, [100.0, 140.0], cut);
    let stub = Arc::new(Stub::default());
    let mut bench = Bench::with(Arc::new(EngineRender), stub, "area", &file);
    for on in [true, false] {
        bench.frame_page();
        assert_eq!(codes(&bench.list()).len(), 1);
        bench.run("view.media", json!({ "shown": on }));
        assert_eq!(codes(&bench.list()), [""; 0], "{on}");
        assert_eq!(bench.framed().0, "none", "{on}");
        bench.settle();
        assert_eq!(codes(&bench.list()), [""; 0], "{on}, at rest");
    }
}

/// The engine, with the resolution of each call for plates and whether a set of paints goes with it.
#[derive(Default)]
struct Noting(Mutex<Vec<(u32, bool)>>);

impl Render for Noting {
    fn plates(&self, d: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        let hides = !request.drawn.paints_out.is_empty();
        self.0.lock().unwrap().push((request.ppi, hides));
        EngineRender.plates(d, request)
    }

    fn composite(
        &self,
        d: &Document,
        tile: &Tile,
        inks: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        EngineRender.composite(d, tile, inks)
    }

    fn tints(&self, d: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        EngineRender.tints(d, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        EngineRender.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        EngineRender.to_lab(color)
    }

    fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        EngineRender.size(d, page)
    }

    fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        EngineRender.raster(d, page, ppi)
    }

    fn boxes(&self, d: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        EngineRender.boxes(d, page)
    }
}


#[test]
fn a_hidden_code_stays_in_the_list() {
    let (render, stub) = (Arc::new(Noting::default()), Arc::new(Stub::default()));
    let mut bench = Bench::with(render.clone(), stub, "codes-hidden", &codes_pdf());
    let w = bench.window;
    bench.pick(true);
    bench.frame_page();
    let (found, list) = (bench.session.codes_read(w, 1), bench.list());
    assert_eq!(found.codes.len(), CODES.len());

    let id = bench.session.views[&w].document().expect("a document");
    let names = drawn::paint_names(&bench.session.documents[&id].document, 1);
    let one: ifpdf_view_drawing::PaintNames = names.into_iter().take(1).collect();
    let set = Some((one.clone(), wire::Native::new(one)));
    render.0.lock().unwrap().clear();
    bench.session.leave_out(w, "tests", id.0, 1, set);
    bench.settle();
    let asked = render.0.lock().unwrap().clone();
    assert!(!asked.is_empty(), "the picture is drawn anew");
    assert!(asked.iter().all(|(_, hides)| *hides), "{asked:?}");
    assert!(Arc::ptr_eq(&found, &bench.session.codes_read(w, 1)));
    assert_eq!(bench.list(), list);
}
