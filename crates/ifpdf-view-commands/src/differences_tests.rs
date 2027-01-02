//! The tab Differences in the session.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ifpdf_host::Cancel;
use ifpdf_view_compare::{Kept, MM, Turn};
use ifpdf_view_document::testing::{
    FILTERED_IMAGE, FILTERED_SIDE, boxed_pages_pdf, filtered_pdf, layers_pdf, pages_pdf, separation,
};
use ifpdf_view_document::{Document, Tilt};
use ifpdf_view_drawing::{
    CommentArea, Composite, DrawError, EngineRender, ImageFilter, OwnColor, PageBoxes,
    PlatesRequest, Render, ShownInks, Tile, ViewImage, WideColor,
};
use ifpdf_view_extension as wire;
use serde_json::json;

use super::{A4, Bench, Folder, Stub, pdf};
use crate::guest::Origin;
use crate::history::Spot;
use crate::link::Stand;
use crate::points::{Now, Point, Points, Which};
use crate::session::differences::{Search, Unfit, fitting, placement};
use crate::texts::TextKey;
use crate::view::Orientation;
use crate::{COVERAGE, Content, Mode, Pressure, Text, WindowId};

const DIFFERENCES: &str = "window.tab.differences";

/// Two linked files of one window with their tab Differences.
struct Compared {
    bench: Bench,
    stub: Arc<Stub>,
    folder: Folder,
    a: WindowId,
    b: WindowId,
    tab: WindowId,
}

impl Compared {
    /// The tab shown, B shown before it.
    fn new(name: &str, file: &[u8]) -> Compared {
        let folder = Folder::new(name);
        let stub = Stub::new(A4, false);
        let mut bench = Bench::new(stub.clone(), 2);
        bench.session.set_rest(Duration::ZERO);
        let a = bench.window;
        bench.session.set_area(a, 400.0, 300.0, 1.0);
        let b = bench.session.open_tab(a);
        for (tab, name) in [(a, "a.pdf"), (b, "b.pdf")] {
            let path = folder.file(name, file);
            bench.run_in(tab, "file.open", json!({ "path": path }));
        }
        bench.drain(&stub);
        bench.run_in(a, "view.link", json!({ "window": b.0 }));
        bench.session.turn(b);
        bench.run_in(b, "view.zoom.set", json!({ "scale": 2.0 }));
        bench.run_in(b, DIFFERENCES, json!({}));
        let tab = bench.session.shown_tab(a).expect("a tab");
        let mut compared = Compared {
            bench,
            stub,
            folder,
            a,
            b,
            tab,
        };
        compared.drain();
        assert_eq!(compared.bench.session.tabs(a), [a, b, tab]);
        compared
    }

    fn drain(&mut self) {
        self.bench.session.refreshed();
        self.bench.drain(&self.stub);
    }

    fn run(&mut self, tab: WindowId, id: &str, settings: serde_json::Value) {
        self.bench.run_in(tab, id, settings);
        self.bench.session.refreshed();
    }

    fn turn(&mut self, tab: WindowId) {
        self.bench.session.turn(tab);
        self.drain();
    }

    fn spot(&self, tab: WindowId) -> Spot {
        let view = self.bench.session.view(tab);
        view.and_then(super::super::View::spot).expect("a page")
    }

    fn shown(&self) -> WindowId {
        self.bench.session.shown_tab(self.a).expect("a tab")
    }

    fn panes(&self) -> Vec<WindowId> {
        self.bench.session.panes(self.a).to_vec()
    }

    fn document(&self, tab: WindowId) -> Option<crate::DocumentId> {
        self.bench
            .session
            .view(tab)
            .and_then(|view| view.document())
    }

    /// X pressed on the tab shown and let go late, as the shell does it: what is shown between.
    fn hold_x(&mut self) -> WindowId {
        let left = self.bench.session.swaps_from(self.a).expect("a tab");
        let shown = self.shown();
        self.run(shown, "window.tab.swap", json!({}));
        let between = self.shown();
        self.bench.session.glance(left);
        self.drain();
        between
    }
}

fn pages() -> Vec<u8> {
    pdf(&[[595, 842]; 3])
}

/// the tab is a view of the second file and stands where that one stands, whatever moves.
#[test]
fn the_tab_stands_where_its_second_file_stands() {
    let mut of = Compared::new("differences-place", &pages());
    let (a, b, tab) = (of.a, of.b, of.tab);
    assert_eq!(of.document(tab), of.document(b));
    assert_eq!(of.spot(tab), of.spot(b));
    let status = |of: &Compared, window| {
        let names = [(a, "A".to_string()), (b, "B".to_string())];
        match of.bench.session.linked_status(window, &names) {
            Some(Text::Message { args, .. }) => args,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(status(&of, a), [("name", "B".to_string())], "not three");
    for window in [b, tab] {
        assert_eq!(status(&of, window), [("name", "A".to_string())]);
    }

    // What is done on it is done to both files.
    of.run(tab, "view.page.next", json!({}));
    of.bench.session.pan(tab, -30.0, -40.0);
    of.drain();
    let stood = of.spot(tab);
    assert_eq!((stood.page, of.spot(a).page), (2, 2));
    assert_eq!((of.spot(a), of.spot(b)), (stood, stood));

    // B alone: the tab is with it, and leads it.
    of.turn(b);
    of.run(b, "view.link.alone", json!({}));
    let left = of.spot(a);
    of.run(b, "view.page.next", json!({}));
    of.bench.session.pan(b, 20.0, 10.0);
    of.turn(tab);
    assert_eq!((of.spot(tab), of.spot(b).page), (of.spot(b), 3));
    of.bench.session.pan(tab, 15.0, 5.0);
    of.drain();
    assert_eq!((of.spot(tab), of.spot(a)), (of.spot(b), left));
    // Linked again, A follows both, and a turn from the tab to B moves nothing.
    of.turn(b);
    of.run(b, "view.link.alone", json!({}));
    of.turn(tab);
    of.bench.session.pan(tab, 10.0, 0.0);
    of.drain();
    assert_ne!(of.spot(a), left);
    let stood = of.spot(b);
    of.turn(b);
    assert_eq!((of.spot(b), of.spot(tab)), (stood, stood));

    // It goes with the link, and the file shown last is shown.
    of.turn(tab);
    of.run(b, "view.unlink", json!({}));
    assert_eq!(of.bench.session.tabs(a), [a, b]);
    assert_eq!(
        (of.shown(), of.bench.session.view(tab).is_none()),
        (b, true)
    );
}

/// A file opened on the tab goes to its second file, which is shown though A was the last one, and
/// the tab closes. Defect: it goes into the tab, and is gone at the next poll.
#[test]
fn a_file_opened_on_the_tab_goes_to_its_second_file() {
    let mut of = Compared::new("differences-opened", &pages());
    let (a, b, tab) = (of.a, of.b, of.tab);
    of.turn(a);
    of.turn(tab);
    let path = of.folder.file("c.pdf", &pages());
    of.run(tab, "file.open", json!({ "path": path }));
    of.drain();
    let name = |window| {
        let view = of.bench.session.view(window);
        view.and_then(|view| view.document_name().map(str::to_string))
    };
    assert_eq!(
        [a, b].map(name),
        ["a.pdf", "c.pdf"].map(|name| Some(name.to_string()))
    );
    assert_eq!((of.bench.session.tabs(a), of.shown()), (&[a, b][..], b));
}

/// X, blinking, the command off and what is kept for the next start go to the files.
#[test]
fn the_tab_is_no_file() {
    let mut of = Compared::new("differences-no-file", &pages());
    let (a, b, tab) = (of.a, of.b, of.tab);
    let kept = json!(of.bench.session.windows_to_reopen(0));
    let kept = kept["windows"].as_array().expect("a list");
    let shown = |name: &str| {
        let of = kept.iter().find(|kept| {
            let file = kept["file"].as_str();
            file.is_some_and(|file| file.ends_with(name))
        });
        of.map(|of| of["tab"]["shown"] == true)
    };
    assert_eq!(kept.len(), 2);
    assert_eq!([shown("a.pdf"), shown("b.pdf")], [Some(false), Some(true)]);

    assert_eq!((of.hold_x(), of.shown()), (b, tab));
    of.run(tab, "window.tab.blink", json!({ "on": true }));
    let mut both = of.bench.session.blinking(a).expect("two files blink");
    both.sort_unstable();
    assert_eq!(both, [a, b]);
    of.run(a, "window.tab.blink", json!({ "on": false }));

    // Beside A alone X goes on from A, and the command off gives B the pane of the tab.
    of.turn(a);
    of.run(a, "window.panes", json!({ "count": 3 }));
    assert_eq!(of.panes(), [a, b, tab]);
    of.bench.session.close_pane(b);
    of.turn(tab);
    assert_eq!(of.panes(), [a, tab]);
    assert_eq!(of.hold_x(), b);
    assert_eq!((of.panes(), of.shown()), (vec![a, tab], a));
    of.turn(tab);
    of.run(tab, "window.tab.swap", json!({}));
    assert_eq!((of.panes(), of.shown()), (vec![b, tab], b));
    of.turn(tab);
    of.run(tab, DIFFERENCES, json!({ "on": false }));
    assert_eq!((of.panes(), of.shown()), (vec![b, a], a));

    // Beside both nothing moves.
    of.run(a, "window.panes", json!({ "count": 3 }));
    of.turn(tab);
    of.run(tab, "window.tab.swap", json!({}));
    assert_eq!((of.panes().len(), of.shown()), (3, a));
    of.run(a, DIFFERENCES, json!({}));
    assert_eq!(of.panes().len(), 2, "both files keep theirs");
    assert_eq!(
        of.bench.session.tabs(a).len(),
        3,
        "the tab stays in the row"
    );
}

/// The windows an extension from outside heard of.
struct Hears(Arc<Mutex<Vec<String>>>);

impl wire::Guest for Hears {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            about: wire::About {
                id: "hears".to_string(),
                name: "hears-name".to_string(),
                version: "1.0.0".to_string(),
                author: "Test".to_string(),
                ..Default::default()
            },
            commands: vec![wire::CommandDecl {
                id: "hears.act".to_string(),
                settings: json!({ "type": "object" }),
                output: json!({ "type": "object" }),
                ..Default::default()
            }],
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "hears-name = Hears\ncommand-hears-act = Act\n    .description = Acts.\n"
                    .to_string(),
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        self.0.lock().unwrap().push(format!("{request:?}"));
        Ok(wire::Response::Done)
    }
}

/// an extension of another hears nothing of the tab and has nothing on it; nor has a check or a
/// mode.
#[test]
fn an_extension_does_not_hear_of_the_tab() {
    let mut of = Compared::new("differences-outside", &pages());
    let (a, b, tab) = (of.a, of.b, of.tab);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let to = Arc::clone(&heard);
    let make: crate::GuestMaker = Arc::new(move || Box::new(Hears(Arc::clone(&to))));
    (of.bench.registrar.guest_made(Origin::Outside, make)).expect("the guest registers");
    let given = of.bench.registrar.give_points(&mut of.bench.session);
    given.expect("the points are given");
    of.run(tab, "view.page.next", json!({}));
    of.turn(b);
    of.turn(tab);
    of.run(tab, "view.page.last", json!({}));
    of.drain();
    let session = &of.bench.session;
    let named = format!("window: {} ", tab.0);
    let heard = heard.lock().unwrap();
    assert!(!heard.is_empty(), "it listens");
    assert!(!heard.iter().any(|news| news.contains(&named)), "{heard:?}");
    let tabs = session.wire_tabs(tab);
    assert_eq!((tabs.shown, tabs.windows), (b.0, vec![a.0, b.0]));
    let link = session.wire_link(a).expect("a link");
    let linked: Vec<u64> = link.windows.iter().map(|linked| linked.window).collect();
    assert_eq!(
        (linked, session.wire_link(tab).is_none()),
        (vec![b.0], true)
    );
    for id in [
        "hears.act",
        "check.pick",
        "repeat.on",
        "view.wireframe",
        "window.tab.close.others",
        "view.link",
        "view.link.alone",
        "view.unlink",
    ] {
        let on = [b, tab].map(|window| session.command_available(window, id));
        assert_eq!(on, [true, false], "{id}");
    }
    assert_eq!(
        session.view(tab).map(|view| view.mode()),
        Some(Mode::Preview)
    );
}

/// the page's area switched on either: both show the new document in the same call.
#[test]
fn the_area_is_switched_on_both() {
    let boxes = "/MediaBox [0 0 595 842] /CropBox [50 50 500 700]".to_string();
    let file = boxed_pages_pdf(&[(boxes, "<< >>".to_string(), Vec::new())]);
    let mut of = Compared::new("differences-area", &file);
    let (b, tab) = (of.b, of.tab);
    // The area, switched on either.
    for (window, on) in [(b, true), (tab, false)] {
        let old = of.document(b);
        of.run(window, "view.media", json!({ "shown": on }));
        assert_eq!(of.document(b), of.document(tab), "in the same call");
        assert_ne!(of.document(b), old);
        assert_eq!(of.bench.session.documents.len(), 2, "the old one is gone");
        of.drain();
    }
}

/// the tab and its second file are the same whichever of them is changed: the layers, a new
/// version of the file.
#[test]
fn the_tab_is_as_its_second_file_is() {
    let mut of = Compared::new("differences-same", &layers_pdf());
    let (a, b, tab) = (of.a, of.b, of.tab);
    let layers = |of: &Compared| {
        [b, tab].map(|window| {
            of.bench
                .session
                .view(window)
                .expect("a view")
                .layers()
                .clone()
        })
    };
    let info = of.bench.session.ready_info(b).expect("read");
    let list = info.configuration(0).expect("layers");
    let ids: Vec<String> = list
        .items
        .iter()
        .map(|item| format!("{} {}", item.id[0], item.id[1]))
        .collect();
    drop(info);
    for (at, window) in [b, tab].into_iter().enumerate() {
        let before = layers(&of);
        of.run(
            window,
            "layer.visible",
            json!({ "layer": ids[at], "on": false }),
        );
        of.drain();
        let now = layers(&of);
        assert!(
            now[0] != before[0] && now[0] == now[1],
            "changed on {window:?}"
        );
    }

    // Another version of the file.
    let old = of.document(b);
    let path = of.folder.file("b.pdf", &pages());
    assert!(path.exists());
    of.bench.session.reload_file(tab, &of.bench.jobs);
    of.drain();
    assert_ne!(of.document(b), old, "reloaded from the tab");
    assert_eq!(of.document(b), of.document(tab));
    assert_eq!(of.bench.session.documents.len(), 2);
    assert_eq!((of.shown(), of.spot(tab)), (tab, of.spot(b)));

    of.run(a, "view.unlink", json!({}));
    assert_eq!(of.bench.session.tabs(a), [a, b]);
}

/// what is done on the tab is in the timing log of its second file, of each new version of it too,
/// an opening under way on the tab or not; not in the first file's and not in the program's own.
/// Defect: a report of the file has nothing of the tab.
#[test]
fn the_tab_writes_into_the_log_of_its_second_file() {
    let mut of = Compared::new("differences-log", &layers_pdf());
    let (b, old) = (of.b, of.tab);
    let logs = of.folder.0.join("logs");
    of.bench.session.set_log_folder(Some(logs.clone()));
    of.bench.session.close_window(old);
    let version = |of: &mut Compared, pages: usize| {
        of.folder.file("b.pdf", &pdf(&vec![[595, 842]; pages]));
        of.bench.session.reload_file(b, &of.bench.jobs);
        of.drain();
    };
    // Other bytes than the first file's: the two have logs of their own.
    version(&mut of, 3);
    of.run(b, DIFFERENCES, json!({}));
    let tab = of.shown();
    assert_ne!(tab, old, "made anew");
    of.drain();
    // One zoom of the tab, then the logs with the tab's zooms and how many each has.
    let acts = |of: &mut Compared, scale: f64| {
        of.run(tab, "view.zoom.set", json!({ "scale": scale }));
        assert!((of.bench.session.timing_mut()).sync_disk(crate::hang_tests::HANG));
        let files = std::fs::read_dir(&logs).expect("the logs");
        (files.map(|file| file.expect("a log").path()))
            // Not a log's lock beside it, which Windows lets nobody read while it is held.
            .filter(|path| path.extension().is_some_and(|kind| kind == "jsonl"))
            .filter_map(|path| {
                let text = std::fs::read_to_string(&path).expect("a log");
                let of_tab = |line: &&str| {
                    let line: serde_json::Value = serde_json::from_str(line).expect("a line");
                    line["command"] == "view.zoom.set" && line["w"] == tab.0
                };
                let count = text.lines().filter(of_tab).count();
                let name = path.file_stem()?.to_str()?.to_owned();
                (count > 0).then_some((name, count))
            })
            .collect::<HashSet<_>>()
    };
    // The log of the second file as it is now, by the first 8 bytes of its hash.
    let log = |of: &Compared| {
        let shown = of.document(b).expect("it is open");
        let hash = (of.bench.session.document(shown).expect("shown")).file_hash();
        (hash[..8].iter().map(|byte| format!("{byte:02x}"))).collect::<String>()
    };
    let mut expected = HashSet::from([(log(&of), 1)]);
    assert_eq!(acts(&mut of, 3.0), expected, "a tab made");

    version(&mut of, 4);
    expected.insert((log(&of), 1));
    assert_eq!(acts(&mut of, 2.0), expected, "a new version");

    // As where an extension's new settings open the tab's document again, and that is refused.
    of.bench.session.timing_opening(tab);
    version(&mut of, 5);
    of.bench.session.opening_stopped(tab);
    expected.insert((log(&of), 1));
    assert_eq!(acts(&mut of, 3.0), expected, "one under an opening");
}

/// A block asked for the comparison: the file, the page, its corner.
type Asked = ([u8; 32], usize, [u32; 2]);

/// The engine; the calls at the comparison's resolutions are counted, and held while `most` are let
/// through.
struct Counted {
    asked: Mutex<Vec<Asked>>,
    landed: Mutex<Vec<Asked>>,
    canceled: AtomicUsize,
    most: AtomicUsize,
    refuses: AtomicBool,
    /// Every call for plates.
    calls: AtomicUsize,
    /// The angle and the filter of images of each call at a resolution of the comparison.
    ways: Mutex<Vec<(Tilt, ImageFilter)>>,
    /// Whether a picture's colors wait.
    composites_held: AtomicBool,
}

impl Counted {
    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    fn landed(&self) -> usize {
        self.landed.lock().unwrap().len()
    }
}

impl Render for Counted {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if ![1200, 600, 300, 150, 72].contains(&request.ppi) {
            return EngineRender.plates(document, request);
        }
        let corner = [request.region.x, request.region.y];
        let asked = (document.file_hash(), request.page, corner);
        self.asked.lock().unwrap().push(asked);
        let way = (request.drawn.tilt, request.drawn.images);
        self.ways.lock().unwrap().push(way);
        if self.refuses.load(Ordering::SeqCst) {
            return Err(DrawError::Refused {
                code: "pdf.malformed",
                message: "a broken page".to_string(),
            });
        }
        let start = crate::hang_tests::start();
        loop {
            {
                // Whether it may land is asked before whether it is stopped: a call stopped before
                // `most` was raised takes no place of the ones let through.
                let mut landed = self.landed.lock().unwrap();
                let lands = landed.len() < self.most.load(Ordering::SeqCst);
                if super::canceled(&request.cancel) {
                    self.canceled.fetch_add(1, Ordering::SeqCst);
                    return Err(DrawError::Canceled);
                }
                if lands {
                    landed.push(asked);
                    break;
                }
            }
            start.check("a held call goes");
            std::thread::sleep(Duration::from_millis(1));
        }
        EngineRender.plates(document, request)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        let start = crate::hang_tests::start();
        while self.composites_held.load(Ordering::SeqCst) {
            start.check("a held picture goes");
            std::thread::sleep(Duration::from_millis(1));
        }
        EngineRender.composite(document, tile, shown)
    }

    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        EngineRender.tints(document, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        EngineRender.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        EngineRender.to_lab(color)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        EngineRender.size(document, page)
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        EngineRender.raster(document, page, ppi)
    }

    fn boxes(&self, document: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        EngineRender.boxes(document, page)
    }

    fn comment_area(
        &self,
        document: &Document,
        page: usize,
        cancel: &Cancel,
    ) -> Result<CommentArea, DrawError> {
        EngineRender.comment_area(document, page, cancel)
    }
}

/// A window that shows a whole page, and its scale.
const LARGE: ([f64; 2], f64) = ([800.0, 620.0], 3.0);
/// The page compared, in points.
const PAGE: [f32; 2] = [200.0, 150.0];
/// The bounds of the plates of a page, of the marks of a pair and of all.
const WIDE: [u64; 3] = [1 << 26, 1 << 24, 1 << 25];

/// Two pages of fine lines in the four process inks, `more` drawn over each.
fn lined(more: &str) -> Vec<u8> {
    lined_on(PAGE, more)
}

fn lined_on(size: [f32; 2], more: &str) -> Vec<u8> {
    let page = lined_page(size, more);
    pages_pdf(size[0], size[1], &[page.clone(), page])
}

fn lined_page([width, height]: [f32; 2], more: &str) -> (String, Vec<u8>) {
    let mut content = String::from("0.4 w ");
    for (ink, slant) in ["1 0 0 0", "0 1 0 0", "0 0 1 0", "0 0 0 1"].iter().zip(1..) {
        content += &format!("{ink} K ");
        for at in (0..width as i32).step_by(2) {
            content += &format!("{at} 0 m {} {height} l S ", at + 7 * slant);
        }
    }
    content += more;
    ("<< >>".to_string(), content.into_bytes())
}

/// Two linked files drawn by the engine, their tab Differences shown.
struct Pages {
    bench: Bench,
    engine: Arc<Counted>,
    folder: Folder,
    a: WindowId,
    b: WindowId,
    tab: WindowId,
}

impl Pages {
    fn new(name: &str, bounds: [u64; 3], most: usize) -> Pages {
        let files = [lined(""), lined("0 0 0 1 k 50 50 40 30 re f")];
        Pages::of(name, &files, ([150.0, 100.0], 1.5), bounds, most)
    }

    /// Of these two files, in a window of `area` at `scale`.
    fn of(
        name: &str,
        files: &[Vec<u8>; 2],
        (area, scale): ([f64; 2], f64),
        bounds: [u64; 3],
        most: usize,
    ) -> Pages {
        let folder = Folder::new(name);
        let engine = Arc::new(Counted {
            asked: Mutex::default(),
            landed: Mutex::default(),
            canceled: AtomicUsize::new(0),
            most: AtomicUsize::new(most),
            refuses: AtomicBool::new(false),
            calls: AtomicUsize::new(0),
            ways: Mutex::default(),
            composites_held: AtomicBool::new(false),
        });
        let mut bench = Bench::new(engine.clone(), 2);
        bench.session.set_rest(Duration::ZERO);
        bench.session.set_differences_blocks(256, bounds);
        let a = bench.window;
        bench.session.set_area(a, area[0], area[1], 1.0);
        let b = bench.session.open_tab(a);
        for (tab, name, file) in [(a, "a.pdf", &files[0]), (b, "b.pdf", &files[1])] {
            let path = folder.file(name, file);
            bench.run_in(tab, "file.open", json!({ "path": path }));
        }
        bench.session.settle(&bench.jobs);
        bench.run_in(a, "view.link", json!({ "window": b.0 }));
        bench.session.turn(b);
        bench.run_in(b, "view.zoom.set", json!({ "scale": scale }));
        bench.run_in(b, DIFFERENCES, json!({}));
        let tab = bench.session.shown_tab(a).expect("a tab");
        Pages {
            bench,
            engine,
            folder,
            a,
            b,
            tab,
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&Pages) -> bool) {
        let start = crate::hang_tests::start();
        loop {
            self.bench.session.refreshed();
            self.bench.session.poll(&self.bench.jobs);
            if done(self) {
                return;
            }
            start.check(what);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Polls a while: nothing more of the comparison is asked.
    fn asks_nothing(&mut self) {
        let asked = self.engine.asked();
        for _ in 0..30 {
            self.bench.session.refreshed();
            self.bench.session.poll(&self.bench.jobs);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(self.engine.asked(), asked);
        assert!(!self.bench.session.differences_flying());
    }

    fn held(&self) -> Vec<(usize, u32, Option<u32>)> {
        self.bench.session.differences_held()
    }

    fn whole(&self, page: usize) -> bool {
        self.held().contains(&(page, 300, Some(100)))
    }

    /// The pair of pages is whole and the picture stands.
    fn still(&mut self) {
        let done = |of: &Pages| (of.held().last()).is_some_and(|(_, _, far)| *far == Some(100));
        self.until("still", |of| {
            done(of) && !of.bench.session.differences_waited() && !of.bench.session.busy()
        });
        self.bench.session.settle(&self.bench.jobs);
    }

    /// The color `tab` shows at a place of its page, in points from its top left corner as shown.
    fn color(&self, tab: WindowId, at: [f64; 2]) -> [u8; 3] {
        let image = self.bench.session.view(tab).and_then(crate::View::shown);
        let image = image.expect("a picture");
        let [x, y] = at.map(|at| (at * f64::from(image.ppi) / 72.0) as u32);
        let (x, y) = (x - image.region.x, y - image.region.y);
        let from = (y * image.region.width + x) as usize * 4;
        [0, 1, 2].map(|part| image.rgba[from + part])
    }

    fn view(&self, tab: WindowId) -> &crate::View {
        self.bench.session.view(tab).expect("a view")
    }

    fn picture(&self, tab: WindowId) -> Arc<ViewImage> {
        self.view(tab).shown().expect("a picture").clone()
    }

    fn turn_to(&mut self, tab: WindowId, degrees: f64) {
        let to = json!({ "degrees": degrees });
        self.bench.run_in(tab, "view.turn.to", to);
    }

    /// Whether marks of the comparison are in the picture of `tab`.
    fn marked(&self, tab: WindowId) -> bool {
        let image = self.bench.session.view(tab).and_then(crate::View::shown);
        let image = image.expect("a picture");
        let (pixels, _) = image.rgba.as_chunks::<4>();
        (pixels.iter()).any(|[r, g, b, _]| [RED, BLUE].contains(&[*r, *g, *b]))
    }

    /// The places the picture of the tab marks, in points from the page's top left corner.
    fn marks(&self) -> Vec<[f64; 2]> {
        self.marks_in(self.tab)
    }

    fn marks_in(&self, tab: WindowId) -> Vec<[f64; 2]> {
        let image = self.picture(tab);
        let (pixels, _) = image.rgba.as_chunks::<4>();
        let marked = (pixels.iter().enumerate())
            .filter(|(_, [r, g, b, _])| [RED, BLUE].contains(&[*r, *g, *b]));
        let (wide, step) = (image.region.width as usize, 72.0 / f64::from(image.ppi));
        let place = |from: u32, at: usize| (f64::from(from) + at as f64 + 0.5) * step;
        (marked.map(|(at, _)| {
            [
                place(image.region.x, at % wide),
                place(image.region.y, at / wide),
            ]
        }))
        .collect()
    }

    /// The two files aligned by A and B at these places of each upright page, clicked last in the second.
    fn set_points(&mut self, first: [[f64; 2]; 2], second: [[f64; 2]; 2], error: f64) {
        (self.bench).run_in(self.a, "view.link.points.clear", json!({}));
        for (one, other) in first.into_iter().zip(second) {
            for (tab, at) in [(self.a, one), (self.b, other)] {
                // The command has the page as it is shown, from the crop box's corner.
                let view = self.view(tab);
                let (page, at) = (view.page(), view.tilt().turn(at));
                let point = json!({ "page": page, "at": at, "error": error });
                self.bench.run_in(tab, "view.link.point", point);
            }
        }
    }

    /// [`Pages::set_points`], and the comparison by them.
    fn align(&mut self, first: [[f64; 2]; 2], second: [[f64; 2]; 2], error: f64) {
        self.set_points(first, second, error);
        self.still();
    }

    fn says(&self, tab: WindowId) -> Option<String> {
        let status = self.bench.session.differences_status(tab)?;
        Some(status.words(None, &self.bench.session.language()))
    }

    /// Whether the section warns of the pages' place.
    fn warns(&self) -> bool {
        let unsure = Content::Warning(Text::Key(TextKey::message("differences-unsure")));
        self.section().contains(&unsure)
    }

    /// The resolution the section says the pages were compared at.
    fn coarse(&self) -> Option<String> {
        self.section().into_iter().find_map(|row| match row {
            Content::Note(Text::Message { key, args })
                if key == TextKey::message("differences-ppi") =>
            {
                args.into_iter().next().map(|(_, ppi)| ppi)
            }
            _ => None,
        })
    }

    fn section(&self) -> Vec<Content> {
        let panel = self.bench.registrar.find_panel("view.differences");
        let of = crate::PanelView::new(&self.bench.session, self.tab);
        let Content::List(rows) = panel.expect("the section").content(&of) else {
            panic!("a list");
        };
        rows
    }

    /// The second file moved by `points` of its page alone, and linked again.
    fn move_second(&mut self, points: f64, scale: f64) {
        let tab = self.tab;
        self.bench
            .run_in(self.b, "view.link.alone", json!({ "on": true }));
        self.bench.session.pan(tab, -points * scale, 0.0);
        self.bench
            .run_in(self.b, "view.link.alone", json!({ "on": false }));
        self.still();
    }

    /// The setting Comparison Resolution.
    fn choose(&mut self, ppi: &str) {
        self.bench
            .run_in(self.tab, "differences.ppi", json!({ "ppi": ppi }));
    }

    /// As many blocks let through as `more`, the next one held. A poll first: it stops the held call of a page
    /// just left, which would take the place of one of them.
    fn let_through(&mut self, more: usize) {
        self.bench.session.refreshed();
        self.bench.session.poll(&self.bench.jobs);
        let most = self.engine.landed() + more;
        self.engine.most.store(most, Ordering::SeqCst);
        self.until("the next call is held", |of| {
            of.engine.landed() == most
                && of.engine.asked() > most + of.engine.canceled.load(Ordering::SeqCst)
        });
    }
}

/// the search stands in nobody's way, goes on from what has landed, and is done once.
#[test]
fn the_search_gives_way_and_goes_on() {
    let mut of = Pages::new("differences-search", WIDE, 0);
    of.let_through(3);

    // A pan: let go, and nothing asked before the rest, whatever the picture asks.
    of.bench.session.set_rest(Duration::from_secs(100));
    of.bench.session.pan(of.tab, -20.0, -10.0);
    of.bench.session.poll(&of.bench.jobs);
    assert!(!of.bench.session.differences_flying());
    of.until("the calls end", |of| {
        let canceled = of.engine.canceled.load(Ordering::SeqCst);
        of.engine.asked() == of.engine.landed() + canceled
    });
    of.asks_nothing();
    // The rest over since the last poll.
    let (session, jobs) = (&mut of.bench.session, &of.bench.jobs);
    super::a_rest_unseen_wakes(session, jobs, crate::Session::differences_flying);
    of.bench.session.set_rest(Duration::ZERO);
    of.engine.most.store(usize::MAX, Ordering::SeqCst);
    of.until("page 1 whole", |of| of.whole(1));

    // The tab left in the middle of page 2 and shown again.
    of.engine.most.store(0, Ordering::SeqCst);
    of.bench.run_in(of.tab, "view.page.next", json!({}));
    of.let_through(2);
    of.bench.session.turn(of.b);
    of.until("let go", |of| !of.bench.session.differences_flying());
    of.engine.most.store(usize::MAX, Ordering::SeqCst);
    of.asks_nothing();
    assert!(!of.whole(2));
    of.bench.session.turn(of.tab);
    of.until("page 2 whole", |of| of.whole(2));

    // Each block once, and none again on the way back.
    let landed = of.engine.landed.lock().unwrap().clone();
    let each: HashSet<&Asked> = landed.iter().collect();
    // 834 by 625 pixels in blocks of 256, on two pages of two files.
    assert_eq!((landed.len(), each.len()), (4 * 3 * 4, 4 * 3 * 4));
    of.bench.run_in(of.tab, "view.page.previous", json!({}));
    of.asks_nothing();
    assert_eq!(of.held().len(), 2);
}

/// The zones of a job are the sixteen nearest that neither landed nor fly, one set whatever the order, all of them
/// where they are fewer. Defects: a zone taken twice is work done twice, which no result shows; the end of a search
/// panics.
#[test]
fn the_nearest_zones_go_first() {
    use super::super::differences::nearest;
    let far = |zone: usize| (zone as u64 * 37 % 100) / 10;
    let landed: Vec<bool> = (0..100).map(|zone| zone % 7 == 0).collect();
    let flown: Vec<usize> = (0..100).filter(|zone| zone % 5 == 1).collect();
    let taken = |landed: &[bool]| {
        let mut zones = nearest(landed, flown.iter(), far);
        zones.sort_unstable();
        zones
    };
    let mut all: Vec<usize> = (0..100)
        .filter(|zone| !landed[*zone] && !flown.contains(zone))
        .collect();
    all.sort_by_key(|zone| (far(*zone), *zone));
    assert_eq!(far(all[15]), far(all[16]), "equal at the sixteenth place");
    for left in [all.len(), 16, 5, 0] {
        let mut landed = landed.clone();
        for zone in &all[left..] {
            landed[*zone] = true;
        }
        let mut expected = all[..left.min(16)].to_vec();
        expected.sort_unstable();
        assert_eq!(taken(&landed), expected, "{left} left");
    }
}

/// over a bound the pair begins again at the next lower resolution, and fails under the least.
#[test]
fn a_page_over_the_bound_is_compared_at_a_lower_resolution() {
    let bound = Kept::most((417, 313), 4).expect("counted");
    let mut of = Pages::new("differences-bound", [bound, WIDE[1], WIDE[2]], usize::MAX);
    of.until("whole", |of| of.held() == [(1, 150, Some(100))]);

    let mut of = Pages::new("differences-least", [1000, WIDE[1], WIDE[2]], usize::MAX);
    of.until("failed", |of| of.held() == [(1, 72, None)]);
    of.asks_nothing();
}

/// Pages turned in the middle of their search: the plates of those not shown are together within the bound, the
/// longest unseen goes first, and the page searched keeps what has landed. Defects: each was held to the bound alone;
/// a chosen resolution, whose marks have more room, gives that room to the plates too.
#[test]
fn pages_left_in_the_middle_are_bounded_together() {
    let all: u64 = 3 << 19;
    let page = lined_page(PAGE, "");
    let file = pages_pdf(PAGE[0], PAGE[1], &vec![page; 5]);
    let window = ([150.0, 100.0], 1.5);
    let bounds = [WIDE[0], WIDE[1], all];
    let files = [file.clone(), file];
    for chosen in [false, true] {
        let mut of = Pages::of("differences-left", &files, window, bounds, 0);
        if chosen {
            of.bench.session.set_machine_memory(Some(1 << 30));
            of.choose("300");
        }
        of.let_through(2);
        let of_one = of.bench.session.differences_bytes();
        assert!(
            (all / 4..all / 2).contains(&of_one),
            "{of_one} bytes a page"
        );
        for _ in 1..5 {
            of.bench.run_in(of.tab, "view.page.next", json!({}));
            of.let_through(2);
        }
        let held = of.held();
        let pages: Vec<usize> = held.iter().map(|(page, ..)| *page).collect();
        assert!(pages.ends_with(&[4, 5]) && !pages.contains(&1), "{held:?}");
        assert!(held.iter().all(|(.., far)| far.is_some_and(|far| far > 0)));
    }
}

/// a look at a file in the middle of a search costs the calls in flight and no more, however much the pair
/// holds; under memory's pressure, or with the tab closed, what it holds goes. Defects: a large pair begins at 0 %
/// after each look; the plates stay for a tab that is no more.
#[test]
fn a_look_at_a_file_keeps_the_search() {
    let mut of = Pages::new("differences-look", [WIDE[0], WIDE[1], 1000], 0);
    of.let_through(2);
    assert!(of.bench.session.differences_bytes() > 1000);
    let look = |of: &mut Pages| {
        of.bench.session.turn(of.b);
        of.until("let go", |of| !of.bench.session.differences_flying());
        of.asks_nothing();
    };
    let held = of.held();
    look(&mut of);
    assert_eq!(of.held(), held);
    of.engine.most.store(usize::MAX, Ordering::SeqCst);
    of.bench.session.turn(of.tab);
    of.until("page 1 whole", |of| of.whole(1));
    let landed = of.engine.landed.lock().unwrap().clone();
    let each: HashSet<&Asked> = landed.iter().collect();
    assert_eq!((landed.len(), each.len()), (4 * 3 * 2, 4 * 3 * 2));

    // Page 2, in the middle each time.
    of.engine.most.store(0, Ordering::SeqCst);
    of.bench.run_in(of.tab, "view.page.next", json!({}));
    of.let_through(2);
    of.bench.session.on_pressure(Pressure::Warning);
    let page_2 = |of: &Pages| of.held().iter().any(|(page, ..)| *page == 2);
    assert!(page_2(&of), "shown, it waits");
    look(&mut of);
    assert!(!page_2(&of), "{:?}", of.held());

    of.bench.session.on_pressure(Pressure::Normal);
    of.bench.session.turn(of.tab);
    of.let_through(2);
    look(&mut of);
    assert!(page_2(&of));
    assert!(of.bench.session.close_window(of.tab));
    of.asks_nothing();
    assert!(!page_2(&of), "{:?}", of.held());
}

/// which pairs of pages let their plates go, over 128 for those not shown and over 400 for all. Defects: a
/// pair lets its own go at every poll, and its search never ends; a second window takes a second quarter of the
/// memory; a page left keeps its plates beside the next one, whose search a person stopped.
#[test]
fn the_plates_that_go() {
    use super::super::differences::{Held, plates_go};
    let [hidden, shown, searched] = [(false, false), (true, false), (true, true)].map(|flags| {
        move |plates: u64| Held {
            plates,
            shown: flags.0,
            searched: flags.1,
        }
    });
    let gone = |pairs: &[Held], shows: bool| plates_go(pairs, shows, true, [128, 400]);
    let none: [usize; 0] = [];
    let two_left = [hidden(70), hidden(70), searched(200)];
    assert_eq!(gone(&two_left, true), [0], "the longest unseen");
    let left_and_shown = [hidden(100), shown(150), searched(200)];
    assert_eq!(gone(&left_and_shown, true), [0], "not shown first");
    let two_shown = [shown(250), searched(200)];
    assert_eq!(gone(&two_shown, true), [0], "the one not searched");
    for alone in [searched(500), shown(500)] {
        assert_eq!(gone(&[alone], true), none, "the spared one alone");
    }
    assert_eq!(gone(&[hidden(500)], false), none, "a look at a file");
    assert_eq!(gone(&[hidden(200)], true), [0], "another pair is shown");
}

/// the section tells the resolution where it is under 300 ppi or under the one asked for. Defect: it is
/// silent on 600 that ran at 300.
#[test]
fn the_resolution_told() {
    use super::super::differences::coarse;
    let place = |ppi: u32| {
        let places = [1200, 600, 300, 150, 72];
        places.iter().position(|at| *at == ppi).expect("a place")
    };
    // Auto asks for 300.
    for (asked, ran, told) in [
        (300, 300, None),
        (300, 150, Some(150)),
        (150, 150, Some(150)),
        (600, 600, None),
        (600, 300, Some(300)),
        (1200, 600, Some(600)),
        (300, 287, Some(287)),
        (300, 328, None),
    ] {
        assert_eq!(coarse(place(asked), ran), told, "{asked}, {ran}");
    }
}

/// a chosen resolution has a quarter of the memory for both pages together and 1/64 for the marks, and its
/// plates count beside the engine's stores. Defects: it is bound as Auto is; each page alone has the quarter; dense
/// marks send it back; the tiles take their half of the memory beside the plates; the marks of a page left go.
#[test]
fn a_chosen_resolution_takes_more_memory() {
    // All blocks of both pages but the last one, which is small.
    let blocks = 4 * 3 * 2;
    let mut of = Pages::new("differences-chosen-size", WIDE, 0);
    of.let_through(blocks - 1);
    let plates = of.bench.session.differences_bytes();
    let beside = |of: &mut Pages| {
        let held = of.bench.session.engine_held();
        of.choose("150");
        assert_eq!(of.bench.session.differences_bytes(), 0);
        held - of.bench.session.engine_held()
    };
    assert_eq!(beside(&mut of), 0, "under Auto");
    of.choose("300");
    of.let_through(2);
    let some = of.bench.session.differences_bytes();
    assert!(some > 0);
    assert_eq!(beside(&mut of), some, "300 chosen");
    // Of a whole pair the marks alone are held: those at 150, and those at 300 beside them.
    of.engine.most.store(usize::MAX, Ordering::SeqCst);
    let [coarse, all] = ["150", "300"].map(|ppi| {
        of.choose(ppi);
        of.still();
        of.bench.session.differences_bytes()
    });
    let fine = all - coarse;
    assert!(coarse < fine, "{coarse} and {fine} bytes of marks");
    let few = [WIDE[0], coarse, WIDE[2]];

    let both = 4 * (plates + plates / 8);
    let one = 4 * (plates * 3 / 4);
    let rows = [
        ("auto", both, WIDE, 150),
        ("300", both, WIDE, 300),
        ("300", one, WIDE, 150),
        ("auto", 64 << 30, few, 150),
        ("300", 64 << 30, few, 300),
    ];
    for (ppi, memory, bounds, ran) in rows {
        let mut of = Pages::new("differences-chosen", bounds, usize::MAX);
        of.bench.session.set_machine_memory(Some(memory));
        of.choose(ppi);
        of.still();
        assert_eq!(of.held(), [(1, ran, Some(100))], "{ppi}, {memory}");
        let told = (ran == 150).then_some("150");
        assert_eq!(of.coarse().as_deref(), told, "{ppi}, {memory}");
    }

    // A page left keeps its marks over Auto's bound of all pairs.
    let (first, second) = ((1, 300, Some(100)), (2, 300, Some(100)));
    for (ppi, kept) in [("auto", vec![second]), ("300", vec![first, second])] {
        let bounds = [WIDE[0], WIDE[1], 1];
        let mut of = Pages::new("differences-chosen-left", bounds, usize::MAX);
        of.bench.session.set_machine_memory(Some(64 << 30));
        of.choose(ppi);
        of.still();
        of.bench.run_in(of.tab, "view.page.next", json!({}));
        of.still();
        assert_eq!(of.held(), kept, "{ppi}");
    }
}

/// another resolution compares anew, and the way back finds what was found; Auto and 300 are one. A pair that
/// Auto lowered is compared anew where a person chooses 300. Defects: the marks of the old resolution stand for the
/// new; Auto to 300 searches for nothing; the lowered pair is kept, and the choice does nothing.
#[test]
fn another_resolution_is_searched_anew() {
    let mut of = Pages::new("differences-anew", WIDE, usize::MAX);
    of.still();
    assert!(of.whole(1) && of.marked(of.tab));
    of.engine.most.store(0, Ordering::SeqCst);
    of.choose("600");
    of.until("no marks", |of| !of.marked(of.tab));
    assert!(!of.held().contains(&(1, 600, Some(100))));
    of.engine.most.store(usize::MAX, Ordering::SeqCst);
    of.still();
    assert!(of.held().contains(&(1, 600, Some(100))) && of.marked(of.tab));
    for back in ["auto", "300"] {
        of.choose(back);
        assert_eq!(of.says(of.tab), None, "{back}: whole at once");
        of.asks_nothing();
        assert!(of.whole(1), "{back}");
    }

    let bound = Kept::most((417, 313), 4).expect("counted");
    let bounds = [bound, WIDE[1], WIDE[2]];
    let mut of = Pages::new("differences-lowered", bounds, usize::MAX);
    of.bench.session.set_machine_memory(Some(64 << 30));
    of.until("lowered", |of| of.held() == [(1, 150, Some(100))]);
    of.choose("300");
    of.until("whole", |of| of.held() == [(1, 300, Some(100))]);
}

/// at a chosen resolution the pair whose plates are over Auto's bound begins again one lower as the memory's
/// pressure rises. Defect: it waits for ever for the memory it holds itself.
#[test]
fn a_choice_gives_way_to_pressure() {
    let most: u64 = 1 << 18;
    let mut of = Pages::new("differences-pressed", [most, WIDE[1], WIDE[2]], 0);
    of.bench.session.set_machine_memory(Some(64 << 30));
    of.choose("300");
    while of.bench.session.differences_bytes() <= 2 * most {
        of.let_through(1);
    }
    of.bench.session.on_pressure(Pressure::Warning);
    assert_eq!(of.held(), [(1, 150, Some(0))]);
    assert_eq!(of.bench.session.differences_bytes(), 0);
    of.engine.most.store(usize::MAX, Ordering::SeqCst);
    of.asks_nothing();
    of.bench.session.on_pressure(Pressure::Normal);
    of.until("whole", |of| of.held() == [(1, 150, Some(100))]);
}

/// Q237: the section tells the resolution of a pair of pages compared at less than 300 ppi, once it is whole, and
/// of no other: page 1 is full of lines and goes to 150, page 2 has a rectangle and stays.
#[test]
fn the_section_tells_a_lower_resolution() {
    let (_, dense) = lined_page(PAGE, "");
    let page = |content: &[u8]| ("<< >>".to_string(), content.to_vec());
    let pages = [page(&dense), page(b"0 0 0 1 k 40 40 30 30 re f")];
    let file = pages_pdf(PAGE[0], PAGE[1], &pages);
    let bound = Kept::most((417, 313), 4).expect("counted");
    let files = [file.clone(), file];
    let window = ([150.0, 100.0], 1.5);
    let bounds = [bound, WIDE[1], WIDE[2]];
    let mut of = Pages::of("differences-coarse", &files, window, bounds, usize::MAX);
    let told = |of: &Pages, page: usize, ppi: u32, says: Option<&str>| {
        let whole = of.held().contains(&(page, ppi, Some(100)));
        let says = says.filter(|_| whole);
        assert_eq!(of.coarse().as_deref(), says, "{:?}", of.held());
        whole
    };
    of.until("page 1", |of| told(of, 1, 150, Some("150")));
    of.bench.run_in(of.tab, "view.page.next", json!({}));
    of.until("page 2", |of| told(of, 2, 300, None));
    of.bench.run_in(of.tab, "view.page.previous", json!({}));
    of.until("page 1 again", |of| of.coarse().as_deref() == Some("150"));
}

/// The bound of the plates goes by the machine: a sixteenth of its memory, and 1 GiB at most. A page whose plates
/// take more than that sixteenth is compared at a lower resolution.
#[test]
fn a_large_page_is_compared_as_finely_as_the_memory_lets() {
    const GIB: u64 = 1 << 30;
    // The worst case of the page at 150 ppi; at 300 it takes about four times that.
    let fits = Kept::most((417, 313), 4).expect("counted");
    // Plenty of memory: 300 ppi. One block, the other tests of this page draw it whole.
    let mut of = Pages::new("differences-memory", WIDE, 0);
    of.bench.session.set_machine_memory(Some(64 * GIB));
    of.let_through(1);
    assert_eq!(of.held()[0].1, 300);
    // A sixteenth holds the worst case at 150 ppi: the plates prove too large for 300 as they land.
    let mut of = Pages::new("differences-memory-less", WIDE, usize::MAX);
    of.bench.session.set_machine_memory(Some(16 * fits));
    of.until("whole", |of| matches!(of.held()[..], [(1, _, Some(100))]));
    assert_eq!(of.held()[0].1, 150);
    // The program's own bounds, with nothing drawn.
    of.bench.session.differing = Search::new();
    for (memory, most) in [(64 * GIB, GIB), (2 * GIB, GIB / 8)] {
        of.bench.session.set_machine_memory(Some(memory));
        assert_eq!(of.bench.session.differences_plates_most(), most);
    }
}

/// a block refused ends the pair until the file is another; under memory's pressure the pair not
/// shown goes and the search stops.
#[test]
fn a_refused_page_is_not_asked_again() {
    let mut of = Pages::new("differences-refused", WIDE, 0);
    of.engine.refuses.store(true, Ordering::SeqCst);
    of.until("failed", |of| of.held() == [(1, 300, None)]);
    of.asks_nothing();
    of.engine.refuses.store(false, Ordering::SeqCst);
    of.engine.most.store(usize::MAX, Ordering::SeqCst);
    of.folder
        .file("b.pdf", &lined("0 0 0 1 k 20 20 40 30 re f"));
    of.bench.session.reload_file(of.b, &of.bench.jobs);
    of.until("whole", |of| of.whole(1));

    of.engine.most.store(0, Ordering::SeqCst);
    of.bench.run_in(of.tab, "view.page.next", json!({}));
    of.let_through(2);
    of.bench.session.on_pressure(Pressure::Warning);
    assert!(!of.bench.session.differences_flying());
    let held = of.held();
    assert!(
        matches!(held[..], [(2, 300, Some(far))] if far > 0),
        "{held:?}"
    );
    of.engine.most.store(usize::MAX, Ordering::SeqCst);
    of.asks_nothing();
}

/// A page over the bounds at every resolution is called too large, and is not asked again; one with
/// more marks than their bound is not called so.
#[test]
fn a_page_too_large_to_compare_is_told() {
    let page = || ("<< >>".to_string(), b"0 0 0 1 k 40 10 30 30 re f".to_vec());
    let long = pages_pdf(70_000.0, 50.0, &[page()]);
    let files = [long.clone(), long];
    let view = ([150.0, 100.0], 1.0);
    let mut of = Pages::of("differences-long", &files, view, WIDE, usize::MAX);
    of.until("too large", |of| of.held() == [(1, 72, None)]);
    assert_eq!(of.says(of.tab).as_deref(), Some("status-differences-large"));
    of.asks_nothing();

    let bounds = [WIDE[0], 1, WIDE[2]];
    let mut of = Pages::new("differences-many-marks", bounds, usize::MAX);
    of.until("failed", |of| of.held() == [(1, 72, None)]);
    let failed = Some("status-differences-failed");
    assert_eq!(of.says(of.tab).as_deref(), failed);
}

/// Two files whose information failed, on a page the engine refuses: nothing is listed. The status
/// line says that it could not be compared. Defect: two empty lists end the pair as one without
/// differences.
#[test]
fn a_refused_page_with_no_ink_listed_is_not_one_without_differences() {
    let files = [lined(""), lined("")];
    // At 72 ppi, where the page's picture is refused too.
    let view = ([150.0, 100.0], 1.0);
    let mut of = Pages::of("differences-unlisted", &files, view, WIDE, usize::MAX);
    of.still();
    for window in [of.a, of.b] {
        let id = of
            .bench
            .session
            .view(window)
            .and_then(crate::View::document);
        let failed = super::InfoState::Failed(crate::Error::new("info.read"));
        of.bench
            .session
            .info
            .insert(id.expect("a document"), failed);
    }
    of.engine.refuses.store(true, Ordering::SeqCst);
    of.bench.run_in(of.tab, "view.page.next", json!({}));
    for window in [of.a, of.b, of.tab] {
        of.bench.session.refresh_inks(window);
    }
    of.until("page 2", |of| {
        of.held()
            .last()
            .is_some_and(|last| last.0 == 2 && last.2.is_none_or(|far| far == 100))
    });
    for window in [of.a, of.tab] {
        let view = of.bench.session.view(window).expect("a view");
        assert!(view.inks.every().is_empty(), "nothing listed");
    }
    assert_eq!(
        of.says(of.tab).as_deref(),
        Some("status-differences-failed")
    );
}

/// a point of the second page goes to one point of the first by the link's stand and by the
/// placement made of it, whatever the turn and the crop boxes' corners.
#[test]
fn the_place_set_by_hand_is_the_links() {
    let (first, second, size) = ([3.0, 5.0], [7.0, 2.0], [200.0, 150.0]);
    let at: [f64; 2] = [31.0, 47.0];
    let quarters = (0..4).map(|quarters| Orientation::UPRIGHT.turned(quarters));
    let plain = [1.0, 0.8].map(|artwork| quarters.clone().map(move |turn| (turn, artwork)));
    let mirrored = (Orientation::UPRIGHT.mirror().turned(1), 0.8);
    for (orientation, artwork) in plain.into_iter().flatten().chain([mirrored]) {
        let stand = Stand {
            turn: orientation,
            shift: [11.0, -13.0],
            size: artwork,
            ..Stand::SAME
        };
        let told = orientation.way([at[0] - second[0], at[1] - second[1]]);
        let by_link = [0, 1].map(|axis| artwork * told[axis] + stand.shift[axis] + first[axis]);
        let place = placement(&stand.laid().on_pages(first, second), size);
        // A mirrored page is compared as its mirror image.
        let [x, y] = match orientation.mirrored() {
            true => [size[0] - at[0], at[1]],
            false => at,
        };
        let turned = match place.turn {
            Turn::None => [x, y],
            Turn::Right => [size[1] - y, x],
            Turn::Half => [size[0] - x, size[1] - y],
            Turn::Left => [y, size[0] - x],
        };
        let by_place = [0, 1].map(|axis| place.ratio * turned[axis] + place.shift[axis]);
        let apart = (by_place[0] - by_link[0]).hypot(by_place[1] - by_link[1]);
        assert!(apart < 1e-9, "{orientation:?}, {artwork}: {by_place:?}");
    }
}

/// A4, points.
const SHEET: [f64; 2] = [595.276, 841.89];
/// How far off a caught point can be, and a free click: a pixel at 400 % on a display of 110 ppi.
const CAUGHT: f64 = 0.02;
const FREE: f64 = 72.0 / (4.0 * 110.0);

/// The points of two sheets of A4, 200 mm apart in the first, down the left edge from its top, the
/// artwork of the second `artwork` times as large and `right` of its place.
fn edge(artwork: f64, right: f64, error: f64) -> Points<u32> {
    let point = |at: [f64; 2]| Point { at, error };
    let far = 200.0 * MM;
    let a = [[right, 0.0], [0.0, 0.0]].map(point);
    let b = [[right, far], [0.0, far * artwork]].map(point);
    let mut points = Points::first([0, 1], [0, 0], a, &Stand::SAME, [Tilt::NONE; 2]);
    points.b = Some(b);
    let now = Now {
        tilts: [Tilt::NONE; 2],
        turns: [true; 2],
        second: Which::Other,
    };
    assert!(points.reckon(&Stand::SAME, now));
    points
}

/// the resolutions two pages with artwork of two sizes are compared at: the nearest to the one
/// asked for at which the pixels of both lie on each other and the place is good to one of them, by all
/// that is off together; the next one is a lower one.
#[test]
fn artwork_of_another_size_finds_its_resolution() {
    let asked = |ppi: u32, points: &Points<u32>| {
        let from = [1200, 600, 300, 150, 72].iter().position(|of| *of == ppi);
        let from = from.expect("a resolution");
        fitting(from, &points.stand.laid(), SHEET, Some(&points.open()))
    };
    let first = |points: &Points<u32>| asked(300, points).map(|all| all[0]);
    let plain = edge(1.025, 0.0, CAUGHT);
    assert_eq!(first(&plain), Ok([287, 280]));
    let between_pixels = edge(1.025, 10.5 * 72.0 / 287.0, CAUGHT);
    assert_eq!(first(&between_pixels), Ok([328, 320]));
    assert_eq!(first(&edge(1.025, 0.0, FREE)), Err(Unfit::Points));
    assert_eq!(first(&edge(1.001, 0.0, CAUGHT)), Err(Unfit::Size));

    let all = asked(300, &plain).expect("some");
    assert!(all.is_sorted_by(|one, next| one[0] > next[0]), "{all:?}");
    let chosen = asked(150, &plain).expect("some");
    assert!(chosen[0][0] <= 180, "{chosen:?}");
    assert_eq!(all[1..], chosen, "after a refusal as if asked for lower");
}

/// The word of [`drawn`], of the first page, from its bottom left corner: left, bottom, width, height.
const WORD: [f64; 4] = [4.0, 60.0, 10.0, 8.0];

/// A page of `size` with the artwork of [`words`] moved by `artwork` and the word by `word`, where there
/// is one; then all made `larger`.
fn drawn(size: [f32; 2], larger: f64, artwork: [f64; 2], word: Option<f64>) -> Vec<u8> {
    let [x, y] = artwork;
    let mut content = format!("{larger} 0 0 {larger} 0 0 cm q {} Q ", scattered([x, y]));
    if let Some(right) = word {
        let [left, bottom, wide, high] = WORD;
        content += &format!("{} {bottom} {wide} {high} re f ", left + right);
    }
    pages_pdf(
        size[0],
        size[1],
        &[("<< >>".to_string(), content.into_bytes())],
    )
}

/// points on a word that was moved otherwise than the artwork show that word unchanged and the
/// artwork marked, as the person sees the two; free clicks on the artwork are put right by the
/// picture; and with the points taken away all is as before the first.
#[test]
fn the_marks_go_by_the_points() {
    let files = [
        drawn(PAGE, 1.0, [0.0, 0.0], Some(0.0)),
        drawn(PAGE, 1.0, [MM, 0.0], Some(2.0 * MM)),
    ];
    let mut of = Pages::of("differences-points", &files, LARGE, WIDE, usize::MAX);
    of.still();
    let before = of.marks();
    let [left, bottom, wide, high] = WORD;
    // From the top of the page, y down.
    let top = f64::from(PAGE[1]) - bottom - high;
    let corners = [[left, top], [left + wide, top + high]];
    of.align(corners, corners.map(|[x, y]| [x + 2.0 * MM, y]), CAUGHT);
    assert!(!of.marks().is_empty() && !of.warns());
    assert!(
        of.marks()
            .iter()
            .all(|at| at[0] > left + wide + 2.0 * MM + 1.0)
    );

    let places = [[30.0, 20.0], [150.0, 130.0]];
    let pixel = 1.0 / LARGE.1;
    of.align(places, places.map(|[x, y]| [x + MM + pixel, y]), pixel);
    assert!(!of.marks().is_empty() && !of.warns());
    assert!(
        of.marks()
            .iter()
            .all(|at| at[0] < left + wide + 2.0 * MM + 1.0)
    );

    of.bench.run_in(of.a, "view.link.points.clear", json!({}));
    of.still();
    assert_eq!(of.marks(), before);
}

/// of artwork a quarter larger with a word more the word alone is marked, where its points are
/// caught; the sheets have no whole number of pixels, and the engine stands a page on the last row.
/// Moved by hand after that, it is compared with a warning. With free clicks nothing is compared, and
/// both lines say why.
#[test]
fn artwork_of_another_size_is_compared() {
    // A quarter of a pixel higher in the second: with the rows of the two not reckoned with it would be
    // one and a quarter off.
    let up = 0.25 * 72.0 / 300.0;
    // The first is shown by its media box, 1600 pixels wider on the left than its crop box: what the
    // clicks leave open is told from the place of the points on the page shown.
    let wider = 1600.0 * 72.0 / 300.0;
    let boxes = format!("/MediaBox [-{wider} 0 200 150.15] /CropBox [0 0 200 150.15]");
    let first = scattered([0.0, 0.0]).into_bytes();
    let files = [
        boxed_pages_pdf(&[(boxes, "<< >>".to_string(), first)]),
        drawn([250.0, 187.63], 1.25, [0.0, up], Some(0.0)),
    ];
    let mut of = Pages::of("differences-size", &files, LARGE, WIDE, usize::MAX);
    of.still();
    (of.bench).run_in(of.a, "view.media", json!({ "shown": true }));
    of.still();
    let places = [[10.0, 10.15], [190.0, 140.15]];
    let second = places.map(|[x, y]| [x * 1.25, 187.63 - 1.25 * (150.15 - y + up)]);
    of.align(places, second, CAUGHT);
    assert_eq!(of.held().last(), Some(&(1, 300, Some(100))));
    let [left, bottom, wide, high] = WORD.map(|side| side * 1.25);
    let inside = |at: &[f64; 2]| {
        let up = 187.63 - at[1];
        (left - 1.0..left + wide + 1.0).contains(&at[0])
            && (bottom - 1.0..bottom + high + 1.0).contains(&up)
    };
    let marks = of.marks();
    assert!(!marks.is_empty());
    let off: Vec<_> = marks.iter().filter(|at| !inside(at)).collect();
    assert!(
        off.is_empty(),
        "{} of {}: {:?}",
        off.len(),
        marks.len(),
        off[0]
    );
    assert_eq!((of.says(of.tab), of.warns()), (None, false));

    // Moved by hand, the points are gone: how far off the place is nobody knows, and the section warns.
    let scale = 4.0 * LARGE.1;
    (of.bench).run_in(of.tab, "view.zoom.set", json!({ "scale": scale }));
    of.move_second(8.0 / scale, scale);
    assert_eq!((of.says(of.tab), of.warns()), (None, true));

    of.set_points(places, second, 1.0 / LARGE.1);
    of.asks_nothing();
    let line = "differences-unmarked-points";
    assert_eq!(of.says(of.tab).as_deref(), Some(line));
    let told = Content::Warning(Text::Key(TextKey::message(line)));
    assert!(of.section().contains(&told));
    // The picture without the marks is drawn apart from the comparison.
    of.until("the marks go", |of| of.marks().is_empty());
}

/// the second file is a mirror image, its page no whole number of tiles wide, with a word more:
/// that word alone is marked and where it is, by two points and, mirrored by hand with no point, by the
/// picture. Artwork a degree askew is not compared, and the lines tell the angle.
#[test]
fn a_mirrored_file_is_compared() {
    let over = |content: &str| {
        let content = format!("-1 0 0 1 {} 0 cm {content}", PAGE[0]);
        pages_pdf(
            PAGE[0],
            PAGE[1],
            &[("<< >>".to_string(), content.into_bytes())],
        )
    };
    let [left, bottom, wide, high] = WORD;
    let more = format!(
        "q {} Q 0 0 0 1 k {left} {bottom} {wide} {high} re f",
        scattered([0.0; 2])
    );
    let files = [drawn(PAGE, 1.0, [0.0; 2], None), over(&more)];
    let mut of = Pages::of("differences-mirrored", &files, LARGE, WIDE, usize::MAX);
    of.still();
    let [width, height] = PAGE.map(f64::from);
    let mirrored = |[x, y]: [f64; 2]| [width - x, y];
    let on_the_word = |of: &Pages, what: &str| {
        let marks = of.marks();
        // The word as the page has it, from the top left corner.
        let (x, y) = (width - left - wide, height - bottom - high);
        let inside = |at: &&[f64; 2]| {
            (x - 0.5..x + wide + 0.5).contains(&at[0]) && (y - 0.5..y + high + 0.5).contains(&at[1])
        };
        let off: Vec<_> = marks.iter().filter(|at| !inside(at)).collect();
        assert!(
            off.is_empty(),
            "{what}: {} of {}, {:?}",
            off.len(),
            marks.len(),
            off[0]
        );
        // A pixel of the picture is a third of a point wide.
        let due = (wide * LARGE.1) * (high * LARGE.1);
        assert!(
            marks.len() as f64 > 0.9 * due,
            "{what}: {} of {due}",
            marks.len()
        );
        assert_eq!((of.says(of.tab), of.warns()), (None, false), "{what}");
    };
    let places = [[20.0, 20.0], [180.0, 100.0]];
    of.align(places, places.map(mirrored), CAUGHT);
    on_the_word(&of, "by points");

    of.bench.run_in(of.a, "view.link.points.clear", json!({}));
    of.bench.run_in(of.b, "view.link.mirror", json!({}));
    of.still();
    on_the_word(&of, "by the picture");

    let [[x, y], [to_x, to_y]] = places;
    let (sin, cos) = 1.0_f64.to_radians().sin_cos();
    let (along, down) = (to_x - x, to_y - y);
    let askew = [x + along * cos - down * sin, y + along * sin + down * cos];
    // A file that repeats its page is not turned: the angle is left over, and told.
    of.bench.run_in(of.b, "repeat.on", json!({ "on": true }));
    of.set_points(places, [[x, y], askew].map(mirrored), CAUGHT);
    of.asks_nothing();
    let line = Text::Message {
        key: TextKey::message("differences-unmarked-turned"),
        args: vec![("a", "1".to_string())],
    };
    assert_eq!(
        of.bench.session.differences_status(of.tab),
        Some(line.clone())
    );
    assert!(of.section().contains(&Content::Warning(line)));
}

/// The marks of what the first file alone has, and the second.
const RED: [u8; 3] = [0xff, 0x3b, 0x30];
const BLUE: [u8; 3] = [0x1f, 0x6b, 0xff];

/// On a page of 200 by 150 points as shown, from its top left corner: the places of the words.
const BLACK: [f64; 2] = [35.0, 40.0];
const YELLOW: [f64; 2] = [85.0, 40.0];
const SPOT: [f64; 2] = [135.0, 40.0];
const OWN: [f64; 2] = [175.0, 40.0];
const SAME: [f64; 2] = [35.0, 20.0];
/// In a spot ink both have, which is not of one number in the two.
const SHARED: [f64; 2] = [135.0, 20.0];
/// Where the second file's page has its corner: its sheet is larger, and turned.
const CORNER: [f64; 2] = [30.0, 30.0];

/// The first has a word in Black, Yellow under a black one and a word in a spot ink of its own, the
/// second one in another; both have the words at [`SAME`] and [`SHARED`]. The second lies turned on its sheet, its
/// trim box alone is as large as the first's page.
fn two_files() -> [Vec<u8>; 2] {
    let word = |[x, y]: [f64; 2]| format!("{} {} 30 12 re f ", x - 15.0, 150.0 - y - 6.0);
    let lines: String = (10..190).step_by(7).fold(String::new(), |lines, at| {
        lines
            + &format!(
                "1 0 0 0 K 0.4 w {at} {} m {} 5 l S ",
                40 + at % 31,
                at + at % 13
            )
    });
    let same = lines + "0 0 0 1 k " + &word(SAME);
    let spot = |name: &str, at: [f64; 2]| format!("/{name} cs 1 scn {}", word(at));
    let first = format!(
        "{same}{}0 0 1 1 k {}{}{}",
        word(BLACK),
        word(YELLOW),
        spot("Moss", OWN),
        spot("Pine", SHARED)
    );
    let second = format!(
        "0 1 -1 0 180 30 cm {same}{}{}{}",
        word(YELLOW),
        spot("Pine", SHARED),
        spot("Rust", SPOT)
    );
    let spaces = format!(
        "<< /ColorSpace << /Moss {} /Pine {} /Rust {} >> >>",
        separation("Moss", [0.6, 0.0, 0.6, 0.0]),
        separation("Pine", [0.8, 0.0, 0.6, 0.4]),
        separation("Rust", [0.0, 0.6, 0.6, 0.2])
    );
    let trimmed = "/MediaBox [0 0 190 240] /TrimBox [30 30 180 230] /Rotate 90";
    [("/MediaBox [0 0 200 150]", first), (trimmed, second)].map(|(boxes, content)| {
        boxed_pages_pdf(&[(boxes.to_string(), spaces.clone(), content.into_bytes())])
    })
}

/// A place of the first page on the second one.
fn there([x, y]: [f64; 2]) -> [f64; 2] {
    [x + CORNER[0], y + CORNER[1]]
}

/// the marks lie where the files differ, on the second one's page however it is turned and
/// trimmed, by the inks of one name, the rest faded; with the inks that do not differ there are none,
/// and nothing is read anew.
#[test]
fn the_marks_are_where_the_files_differ() {
    let mut of = Pages::of(
        "differences-marks",
        &two_files(),
        ([480.0, 380.0], 2.0),
        WIDE,
        usize::MAX,
    );
    of.still();
    let tab = of.tab;
    for (at, mark) in [(BLACK, RED), (YELLOW, RED), (OWN, RED), (SPOT, BLUE)] {
        assert_eq!(of.color(tab, there(at)), mark, "{at:?}");
    }
    let same = of.color(tab, there(SAME));
    assert!(
        same[0] == same[2] && (200..250).contains(&same[0]),
        "{same:?}"
    );
    assert!(![RED, BLUE].contains(&of.color(tab, there(SHARED))));
    let beside = [SAME[0] + 60.0, SAME[1]];
    assert_eq!(of.color(tab, there(beside)), [255; 3], "beside them");
    assert_eq!((of.says(tab), of.warns()), (None, false));

    let calls = of.engine.calls.load(Ordering::SeqCst);
    of.bench.run_in(tab, "ink.alone", json!({ "ink": "Cyan" }));
    of.still();
    assert!(!of.marked(tab));
    assert_eq!(of.says(tab).as_deref(), Some("status-differences-none"));
    assert_eq!(of.engine.calls.load(Ordering::SeqCst), calls);
}

/// Words all over a page of 200 by 150 points, no two places of it alike, moved by `by`.
fn scattered([right, up]: [f64; 2]) -> String {
    let mut content = format!("0 0 0 1 k 1 0 0 1 {right} {up} cm ");
    let mut seed: u32 = 7;
    let mut next = |most: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % most
    };
    for _ in 0..120 {
        let (x, y, wide, high) = (20 + next(145), 5 + next(135), 2 + next(9), 1 + next(4));
        content += &format!("{x} {y} {wide} {high} re f ");
    }
    content
}

/// A page of them, `right` of where they are in the other file.
fn words(right: f64) -> Vec<u8> {
    let content = scattered([right, 0.0]).into_bytes();
    pages_pdf(PAGE[0], PAGE[1], &[("<< >>".to_string(), content)])
}

/// artwork that stands elsewhere on a page of the same size is marked; the place of the second
/// page set by hand is the one compared by, and the section tells where that place is not the
/// picture's.
#[test]
fn a_place_set_by_hand_is_compared_by() {
    const SCALE: f64 = 3.0;
    let mm = |mm: f64| mm / 25.4 * 72.0;
    // 60 pixels at 300 ppi.
    let right = 60.0 / 300.0 * 72.0;
    let files = [words(0.0), words(right)];
    let window = ([150.0, 100.0], SCALE);
    let mut of = Pages::of("differences-hand", &files, window, WIDE, usize::MAX);
    of.still();
    let picture = |of: &Pages| {
        let view = of.bench.session.view(of.tab);
        view.and_then(crate::View::shown)
            .expect("a picture")
            .clone()
    };
    assert!(of.marked(of.tab), "it has moved on the sheet");

    // Now at `at`, in points of the second page to the left of the first.
    let far = -mm(20.0);
    of.move_second(far, SCALE);
    let off: Arc<ViewImage> = picture(&of);
    assert!(of.marked(of.tab) && of.warns());
    of.move_second(right + mm(0.4) - far, SCALE);
    assert!(!of.marked(of.tab) && !of.warns(), "set right");
    assert_ne!(*off, *picture(&of));
    assert_eq!(of.says(of.tab).as_deref(), Some("status-differences-none"));
    of.move_second(mm(0.6), SCALE);
    assert!(!of.marked(of.tab) && of.warns(), "1 mm off");

    // Pages of two sizes with next to nothing on them: the place is a guess, though it is the trims'.
    let blank = |wide: f32| {
        let dot = b"0 0 0 1 k 40 40 3 3 re f".to_vec();
        pages_pdf(wide, PAGE[1], &[("<< >>".to_string(), dot)])
    };
    let files = [blank(PAGE[0]), blank(PAGE[0] + 4.0)];
    let mut of = Pages::of("differences-blank", &files, window, WIDE, usize::MAX);
    of.still();
    assert!(of.warns(), "a guess");
}

/// with the switch each file has the marks on its own sheet, but where a check of its own marks;
/// that check is off on the tab.
#[test]
fn the_files_have_the_marks_too() {
    let mut of = Pages::of(
        "differences-files",
        &two_files(),
        ([480.0, 380.0], 2.0),
        WIDE,
        usize::MAX,
    );
    (of.bench.registrar)
        .give_points(&mut of.bench.session)
        .expect("View's points hold");
    of.still();
    let (a, b, tab) = (of.a, of.b, of.tab);
    let shown = |of: &mut Pages, window: WindowId| {
        of.bench.session.turn(window);
        of.still();
        let place = |at| if window == a { at } else { there(at) };
        [BLACK, SPOT].map(|at| of.color(window, place(at)))
    };
    let plain = shown(&mut of, a);
    assert!(!of.marked(a));
    assert_eq!(of.says(a), None);
    of.bench.run_in(a, "differences.on.files", json!({}));
    assert_eq!(shown(&mut of, a), [RED, BLUE]);
    assert_eq!(shown(&mut of, b), [RED, BLUE]);

    let check = |on: bool| json!({ "id": COVERAGE, "on": on });
    of.bench.run_in(b, "check.pick", check(true));
    of.still();
    assert!(!of.marked(b));
    let on = |of: &Pages, window| (of.bench.session.check(window)).map(|check| check.spec().id);
    assert_eq!(shown(&mut of, tab), [RED, BLUE]);
    assert_eq!(on(&of, tab), None);
    shown(&mut of, b);
    assert_eq!(on(&of, b), Some(COVERAGE));
    assert!(!of.marked(b));
    of.bench.run_in(b, "check.pick", check(false));

    of.bench
        .run_in(tab, "differences.on.files", json!({ "on": false }));
    assert_eq!(shown(&mut of, a), plain);
}

/// with the slider dragged, the picture on its way is finished, then the last value's is made.
#[test]
fn the_slider_waits_for_the_picture() {
    let mut of = Pages::new("differences-slider", WIDE, usize::MAX);
    of.still();
    let picture = |of: &Pages| {
        let view = of.bench.session.view(of.tab);
        view.and_then(crate::View::shown)
            .expect("a picture")
            .clone()
    };
    let mut seen: Vec<Arc<ViewImage>> = vec![picture(&of)];
    of.engine.composites_held.store(true, Ordering::SeqCst);
    for step in 0..10 {
        let percent = json!({ "percent": 80 - 5 * step });
        of.bench.run_in(of.tab, "differences.fading", percent);
        of.bench.session.poll(&of.bench.jobs);
    }
    of.engine.composites_held.store(false, Ordering::SeqCst);
    while of.bench.session.busy() {
        of.bench.session.poll(&of.bench.jobs);
        let now = picture(&of);
        if seen.last().is_none_or(|last| !Arc::ptr_eq(last, &now)) {
            seen.push(now);
        }
    }
    let at = |of: &mut Pages, percent: u32| {
        of.bench
            .run_in(of.tab, "differences.fading", json!({ "percent": percent }));
        of.still();
        picture(of)
    };
    assert_eq!(seen.len(), 3, "the first value's and the last one's");
    assert_eq!(*seen[1], *at(&mut of, 80));
    assert_eq!(*seen[2], *at(&mut of, 35));
}

/// beside a linked file at an angle an upright one is drawn
/// without the smoothing its image asks for, as the same page without the key; the meter's number stays,
/// and so does a page with no such image; the two pages compared are read alike.
#[test]
fn an_image_beside_a_file_at_an_angle_is_not_smoothed() {
    let files = [filtered_pdf(), filtered_pdf()];
    let window = ([400.0, 400.0], 3.0);
    let mut of = Pages::of("differences-filter", &files, window, WIDE, usize::MAX);
    let (a, b) = (of.a, of.b);
    of.bench.session.close_window(of.tab);
    of.bench.session.turn(a);
    let settle = |of: &mut Pages| {
        of.until("settled", |of| !of.bench.session.busy());
        of.bench.session.settle(&of.bench.jobs);
    };
    let page = |of: &mut Pages, page: usize| {
        of.bench.run_in(a, "view.page.go", json!({ "page": page }));
        settle(of);
        of.picture(a)
    };
    let [left, top, right, bottom] = FILTERED_IMAGE.map(f64::from);
    let side = f64::from(FILTERED_SIDE);
    let area = json!({
        "page": 1, "left": left - 5.0, "bottom": side - bottom - 3.0, "right": right - 2.0,
        "top": side - top + 4.0,
    });
    let measured = |of: &mut Pages| {
        of.bench.run_in(a, "meter.clear", json!({}));
        of.bench.run_in(a, "meter.area", area.clone());
        settle(of);
        of.view(a).meter().readings[0].clone()
    };
    let plain = page(&mut of, 2);
    let smooth = page(&mut of, 1);
    assert_eq!(smooth.region, plain.region);
    assert!(smooth.rgba != plain.rgba, "the key tells");
    let number = measured(&mut of);

    of.turn_to(b, 0.3);
    settle(&mut of);
    assert!(of.picture(a).rgba == plain.rgba, "a hard edge");
    assert!(of.bench.session.images_unsmoothed(a));
    assert_eq!(of.view(a).tilt(), Tilt::NONE);
    assert_eq!(measured(&mut of), number);

    of.turn_to(b, 0.0);
    page(&mut of, 2);
    let calls = of.engine.calls.load(Ordering::SeqCst);
    of.turn_to(b, 0.3);
    settle(&mut of);
    assert_eq!(of.engine.calls.load(Ordering::SeqCst), calls);
    assert!(!of.bench.session.images_unsmoothed(a));

    page(&mut of, 1);
    assert!(of.picture(a).rgba == plain.rgba, "the page come to");
    of.bench.run_in(a, "view.unlink", json!({}));
    settle(&mut of);
    assert!(of.picture(a).rgba == smooth.rgba, "smooth again");
    assert!(!of.bench.session.images_unsmoothed(a));

    of.turn_to(b, 0.0);
    of.turn_to(a, 0.3);
    of.bench.run_in(a, "view.link", json!({ "window": b.0 }));
    of.engine.ways.lock().unwrap().clear();
    of.bench.run_in(b, DIFFERENCES, json!({}));
    of.tab = of.bench.session.shown_tab(a).expect("a tab");
    of.still();
    let asked: HashSet<_> = of.engine.ways.lock().unwrap().iter().copied().collect();
    let leans = Tilt::of(300).expect("an angle");
    let alike = [(leans, ImageFilter::Off), (Tilt::NONE, ImageFilter::Off)];
    assert_eq!(asked, HashSet::from(alike));
}

/// an image slanted in its file, which the angle brings upright,
/// is smoothed by the engine where the file stands by itself, and is not in a link.
#[test]
fn an_image_brought_upright_beside_another_is_not_smoothed() {
    let image = |key: &str| {
        let samples = "00CC4D03".repeat(4);
        format!("q 20 0 0 20 90 65 cm BI /W 4 /H 4 /CS /G /BPC 8 /F /AHx{key} ID {samples}> EI Q")
    };
    // Alike but for the key.
    let contents = [image(" /I true"), image("")];
    let files = [0.0, 0.3].map(|degrees| askew_pages(&contents, degrees));
    let window = ([400.0, 400.0], 3.0);
    let mut of = Pages::of("differences-upright", &files, window, WIDE, usize::MAX);
    let (a, b) = (of.a, of.b);
    of.bench.session.close_window(of.tab);
    of.bench.session.turn(b);
    of.turn_to(b, 0.3);
    let pages = |of: &mut Pages| {
        [2, 1].map(|page| {
            of.bench.run_in(b, "view.page.go", json!({ "page": page }));
            of.until("settled", |of| !of.bench.session.busy());
            of.bench.session.settle(&of.bench.jobs);
            of.picture(b)
        })
    };
    let [plain, filtered] = pages(&mut of);
    assert!(filtered.rgba == plain.rgba, "linked");
    assert!([a, b].map(|tab| of.bench.session.images_unsmoothed(tab)) == [true; 2]);
    of.bench.run_in(b, "view.unlink", json!({}));
    let [plain, filtered] = pages(&mut of);
    assert!(filtered.rgba != plain.rgba, "by itself");
}


const GONE: [f64; 4] = [140.0, 92.0, 16.0, 5.0];

/// The middle of [`PAGE`].
const CENTER: [f64; 2] = [100.0, 75.0];

/// `degrees` counterclockwise about the middle of the page, from its top left corner.
fn askew([x, y]: [f64; 2], degrees: f64) -> [f64; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let [x, y] = [x - CENTER[0], y - CENTER[1]];
    [CENTER[0] + x * cos + y * sin, CENTER[1] + y * cos - x * sin]
}

/// A page with `content` turned in the file, as [`askew`].
fn askew_page(content: &str, degrees: f64) -> Vec<u8> {
    askew_pages(&[content.to_string()], degrees)
}

fn askew_pages(contents: &[String], degrees: f64) -> Vec<u8> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let [x, y] = CENTER;
    let turned = format!(
        "1 0 0 1 {x} {y} cm {cos:.9} {sin:.9} {:.9} {cos:.9} 0 0 cm 1 0 0 1 {} {} cm",
        -sin, -x, -y
    );
    let page = |content| {
        (
            "<< >>".to_string(),
            format!("{turned} {content}").into_bytes(),
        )
    };
    let pages: Vec<_> = contents.iter().map(page).collect();
    pages_pdf(PAGE[0], PAGE[1], &pages)
}

/// Rows of words, and the word [`GONE`] where it `stands`.
fn rows(stands: bool) -> String {
    let mut content = "0 0 0 1 k ".to_string();
    for (row, bottom) in (0..13).map(|row| (row, 12 + 10 * row)) {
        let mut left = 15;
        for word in 0.. {
            let wide = 5 + (row * 5 + word * 7) % 13;
            if left + wide > 185 {
                break;
            }
            // Its place is left free.
            if row != 8 || left + wide < 136 || left > 160 {
                content += &format!("{left} {bottom} {wide} 5 re f ");
            }
            left += wide + 4;
        }
    }
    if stands {
        let [left, bottom, wide, high] = GONE;
        content += &format!("{left} {bottom} {wide} {high} re f ");
    }
    content
}

/// of artwork askew in the second file, the first at an
/// angle by hand, the word gone is marked and no edge, at its place on each of the two pages; and the
/// tab stands at the angle of its file at once.
#[test]
fn files_at_an_angle_are_compared() {
    const ASKEW: f64 = 0.3;
    let files = [
        askew_page(&rows(true), 0.0),
        askew_page(&rows(false), ASKEW),
    ];
    // 360 ppi.
    let window = ([1100.0, 900.0], 5.0);
    let mut of = Pages::of("differences-askew", &files, window, WIDE, usize::MAX);
    let (a, b, tab) = (of.a, of.b, of.tab);
    of.turn_to(a, 5.0);
    of.still();
    let places = [[15.0, 13.0], [180.0, 138.0]];
    of.set_points(places, places.map(|at| askew(at, ASKEW)), CAUGHT);
    let tilts = [a, b, tab].map(|tab| of.view(tab).tilt());
    assert_eq!(tilts[0].degrees(), 5.0);
    assert!((tilts[1].degrees() - tilts[0].degrees()).abs() > 0.29);
    assert_eq!(tilts[2], tilts[1], "before a poll");
    assert_eq!(of.view(tab).page_size(), of.view(b).page_size());
    of.still();
    assert!(!of.warns());
    of.bench.run_in(a, "differences.on.files", json!({}));
    let [left, bottom, wide, high] = GONE;
    let top = f64::from(PAGE[1]) - bottom - high;
    for (window, degrees, side) in [(tab, ASKEW, 1), (a, 0.0, 0)] {
        of.bench.session.turn(window);
        of.still();
        let marks = of.marks_in(window);
        // The comparison's own map of the sheet leads to the same place as the view's, from the bottom.
        let map = of.bench.session.differences_maps()[side];
        let upright = |at: &[f64; 2]| of.view(window).upright_point(*at).expect("a page");
        for at in &marks {
            let ([x, y], [left, down]) = (crate::view::apply(map, *at), upright(at));
            let off = (x - left).hypot(f64::from(PAGE[1]) - y - down);
            assert!(off < 1e-6, "{degrees}: {off}");
        }
        // As the artwork of the first file has it.
        let marks: Vec<_> = marks
            .iter()
            .map(|at| askew(upright(at), -degrees))
            .collect();
        // A pixel of the comparison; one the slanted edge cuts reaches past it by its diagonal, and the
        // picture's own by a part of that.
        let pixel = 72.0 / 300.0;
        for side in [0, 1] {
            let (from, long) = [(left, wide), (top, high)][side];
            let along = || marks.iter().map(|at| at[side]);
            let (least, most) = (
                along().fold(f64::MAX, f64::min),
                along().fold(f64::MIN, f64::max),
            );
            let near = |edge: f64, due: f64| (edge - due).abs() < 2.0 * pixel;
            assert!(
                near(least, from) && near(most, from + long),
                "{degrees}, {side}: {least} to {most}, {from} to {}",
                from + long
            );
            let middle = along().sum::<f64>() / marks.len() as f64;
            assert!(
                (middle - from - long / 2.0).abs() < pixel,
                "{degrees}, {side}: {middle}"
            );
        }
        let due = wide * high * 25.0;
        assert!(marks.len() as f64 > 0.9 * due, "{} of {due}", marks.len());
    }
}





#[test]
#[ignore = "a measure"]
fn one_artwork_held_against_itself() {
    let mut hairlines = "0 0 0 1 K 0.25 w ".to_string();
    for at in 0..8 {
        let at = 12 * at + 16;
        hairlines += &format!("{at} 17 m {} 129 l S 15 {at} m 185 {at} l S ", at + 60);
    }
    let mut image =
        "q 160 0 0 120 20 15 cm BI /W 32 /H 24 /CS /G /BPC 8 /F /AHx /I true ID ".to_string();
    for sample in 0..768 {
        image += &format!("{:02X}", sample * 37 % 256);
    }
    image += "> EI Q ";
    let contents = [
        ("words", rows(true)),
        ("hairlines", hairlines),
        ("image", image),
    ];
    let contents = contents.iter().flat_map(|of| [(1.0, of), (4.0, of)]);
    for (scale, (name, content)) in contents {
        // Short of the half, where no pixel is the nearer one.
        let half = 0.49 / scale;
        let moved = format!("1 0 0 1 {half} {half} cm {content}");
        let cases: [(&str, Vec<u8>, f64, f64); 2] = [
            ("turned", askew_page(content, 0.3), 0.3, 0.0),
            ("half a pixel", askew_page(&moved, 0.0), 0.0, half),
        ];
        for (what, second, degrees, by) in cases {
            let files = [askew_page(content, 0.0), second];
            let window = ([1000.0, 800.0], scale);
            let mut of = Pages::of("differences-itself", &files, window, WIDE, usize::MAX);
            let places = [[15.0, 13.0], [180.0, 138.0]];
            let others = places.map(|at| {
                let [x, y] = askew(at, degrees);
                [x + by, y - by]
            });
            of.set_points(places, others, CAUGHT);
            let (a, b) = (of.a, of.b);
            of.bench.session.close_window(of.tab);
            let [one, other] = [a, b].map(|tab| {
                of.bench.session.turn(tab);
                of.until("drawn", |of| !of.bench.session.busy());
                of.bench.session.settle(&of.bench.jobs);
                of.picture(tab)
            });
            assert_eq!(one.ppi, other.ppi);
            let step = 72.0 / f64::from(one.ppi);
            let (mut most, mut at, mut sum, mut count, mut far) = (0, [0.0; 2], 0, 0_u32, 0);
            // How far the pixel taken lies from the place, in its own sides, at the middle of the page.
            let under = of
                .view(a)
                .area_point(CENTER)
                .and_then(|at| of.view(b).page_point(at));
            let off = under.expect("a page").map(|at| (at / step).fract() - 0.5);
            for (index, pixel) in one.rgba.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (
                    index as u32 % one.region.width,
                    index as u32 / one.region.width,
                );
                let place =
                    [x + one.region.x, y + one.region.y].map(|at| (f64::from(at) + 0.5) * step);
                if !(5.0..195.0).contains(&place[0]) || !(5.0..145.0).contains(&place[1]) {
                    continue;
                }
                let on = of.view(a).area_point(place).expect("a page");
                let under = of.view(b).page_point(on).expect("a page");
                let [x, y] = under.map(|at| (at / step) as u32);
                let (x, y) = (x - other.region.x, y - other.region.y);
                let beside = other.rgba.as_chunks::<4>().0[(y * other.region.width + x) as usize];
                let apart = (0..3).map(|part| pixel[part].abs_diff(beside[part])).max();
                let apart = u32::from(apart.expect("three"));
                if apart > most {
                    (most, at) = (apart, place);
                }
                (sum, count, far) = (sum + apart, count + 1, far + u32::from(apart > 64));
            }
            let part = |of: u32| f64::from(of) / f64::from(count);
            println!(
                "{name}, {} %, {what}, {} ppi, {:?}, {off:.2?}: {most} of 255 at most, at {at:?}; {:.2} on average; \
                 {:.2} % of the pixels over 64",
                scale * 100.0,
                one.ppi,
                of.view(b).tilt(),
                part(sum),
                100.0 * part(far)
            );
        }
    }
}
