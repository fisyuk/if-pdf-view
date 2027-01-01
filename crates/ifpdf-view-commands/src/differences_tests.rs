//! The tab Differences in the session.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ifpdf_host::Cancel;
use ifpdf_view_compare::{Kept, Turn};
use ifpdf_view_document::Document;
use ifpdf_view_document::testing::{boxed_pages_pdf, layers_pdf, pages_pdf, separation};
use ifpdf_view_drawing::{
    CommentArea, Composite, DrawError, EngineRender, OwnColor, PageBoxes, PlatesRequest, Render,
    ShownInks, Tile, ViewImage, WideColor,
};
use ifpdf_view_extension as wire;
use serde_json::json;

use super::{A4, Bench, Folder, Stub, pdf};
use crate::guest::Origin;
use crate::history::Spot;
use crate::link::Stand;
use crate::session::differences::Search;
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
        if ![300, 150, 72].contains(&request.ppi) {
            return EngineRender.plates(document, request);
        }
        let corner = [request.region.x, request.region.y];
        let asked = (document.file_hash(), request.page, corner);
        self.asked.lock().unwrap().push(asked);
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

    /// Whether marks of the comparison are in the picture of `tab`.
    fn marked(&self, tab: WindowId) -> bool {
        let image = self.bench.session.view(tab).and_then(crate::View::shown);
        let image = image.expect("a picture");
        let (pixels, _) = image.rgba.as_chunks::<4>();
        (pixels.iter()).any(|[r, g, b, _]| [RED, BLUE].contains(&[*r, *g, *b]))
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

    /// As many blocks let through as `more`, the next one held.
    fn let_through(&mut self, more: usize) {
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
/// longest unseen goes first, and the page searched keeps what has landed. Defect: each was held to the bound alone.
#[test]
fn pages_left_in_the_middle_are_bounded_together() {
    let all: u64 = 3 << 19;
    let page = lined_page(PAGE, "");
    let file = pages_pdf(PAGE[0], PAGE[1], &vec![page; 5]);
    let window = ([150.0, 100.0], 1.5);
    let bounds = [WIDE[0], WIDE[1], all];
    let files = [file.clone(), file];
    let mut of = Pages::of("differences-left", &files, window, bounds, 0);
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
    // The page searched is hidden too.
    of.bench.session.turn(of.b);
    of.asks_nothing();
    let bytes = of.bench.session.differences_bytes();
    assert!((of_one..=all).contains(&bytes), "{bytes} bytes");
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
    let mut orientation = Orientation::UPRIGHT;
    for _ in 0..4 {
        let stand = Stand {
            turn: orientation,
            shift: [11.0, -13.0],
            ..Stand::SAME
        };
        let told = orientation.way([at[0] - second[0], at[1] - second[1]]);
        let by_link = [0, 1].map(|axis| told[axis] + stand.shift[axis] + first[axis]);
        let place = super::super::differences::placement(&stand, first, second, size);
        let place = place.expect("no mirror");
        let [x, y] = at;
        let turned = match place.turn {
            Turn::None => [x, y],
            Turn::Right => [size[1] - y, x],
            Turn::Half => [size[0] - x, size[1] - y],
            Turn::Left => [y, size[0] - x],
        };
        let by_place = [0, 1].map(|axis| turned[axis] + place.shift[axis]);
        assert_eq!(by_place, by_link, "{:?}", place.turn);
        orientation = orientation.turned(1);
    }
    let mirrored = Stand {
        turn: Orientation::UPRIGHT.mirror(),
        ..Stand::SAME
    };
    assert_eq!(
        super::super::differences::placement(&mirrored, first, second, size),
        None
    );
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

/// Words all over a page of 200 by 150 points, no two places of it alike, `right` of where they are
/// in the other file.
fn words(right: f64) -> Vec<u8> {
    let mut content = format!("0 0 0 1 k 1 0 0 1 {right} 0 cm ");
    let mut seed: u32 = 7;
    let mut next = |most: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % most
    };
    for _ in 0..120 {
        let (x, y, wide, high) = (20 + next(145), 5 + next(135), 2 + next(9), 1 + next(4));
        content += &format!("{x} {y} {wide} {high} re f ");
    }
    pages_pdf(
        PAGE[0],
        PAGE[1],
        &[("<< >>".to_string(), content.into_bytes())],
    )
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
