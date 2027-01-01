//! The objects of a page that an extension leaves out,
//! on made pages drawn by the engine.

use std::path::PathBuf;

use ifpdf_view_document::testing::{boxed_pages_pdf, layers_heavy_pdf, omissions_pdf};
use ifpdf_view_drawing::testing::{overlap_page, paint_names};
use ifpdf_view_drawing::{PaintNames, PaintsOut, ShownInks, TileCache, TileStore};
use ifpdf_view_extension::Native;

use super::*;
use crate::PagePoint;

pub(super) fn left_out(document: u64, page: usize, paints: Option<Native>) -> wire::Effect {
    wire::Effect::LeftOut {
        document,
        page,
        paints,
    }
}

/// Two pages alike: a square of Cyan and one of "Spot", both at (50, 50). A strip at the right is
/// cut off by the crop box. `mark` tells one file from another.
fn overlap_pdf(mark: &str) -> Vec<u8> {
    let (resources, mut content) = overlap_page();
    content.extend_from_slice(format!("\n%{mark}").as_bytes());
    let boxes = "/MediaBox [0 0 100 100] /CropBox [0 0 90 100]".to_string();
    boxed_pages_pdf(&[
        (boxes.clone(), resources.clone(), content.clone()),
        (boxes, resources, content),
    ])
}

/// A window of two extensions, with the pages of [`overlap_pdf`].
struct Hidden {
    bench: Bench,
    render: Arc<Engine>,
    desks: [(&'static str, Arc<Mutex<Desk>>); 2],
    path: PathBuf,
    folder: Folder,
}

impl Hidden {
    fn new(name: &str) -> Hidden {
        Hidden::of(name, &overlap_pdf("one"))
    }

    fn of(name: &str, pdf: &[u8]) -> Hidden {
        let folder = Folder::new(name);
        let render = Engine::holding(Held::Nothing);
        let mut bench = window_of(&render);
        let desks = ["one", "two"].map(|id| (id, hand(&mut bench, Origin::BuiltIn, id)));
        points(&mut bench);
        let path = folder.file("sheet.pdf", pdf);
        bench.open(&path);
        bench.session.settle(&bench.jobs);
        render.drawn.lock().unwrap().clear();
        Hidden {
            bench,
            render,
            desks,
            path,
            folder,
        }
    }

    fn document(&self) -> u64 {
        self.bench.view().document().expect("a document").0
    }

    /// A set for each paint of `page`.
    fn paints(&self, page: usize) -> Vec<PaintNames> {
        let id = self.bench.view().document().expect("a document");
        let names = paint_names(&self.bench.session.documents[&id].document, page);
        (names.into_iter())
            .map(|name| [name].into_iter().collect())
            .collect()
    }

    /// The squares of page 1: that of Cyan, that of the spot ink.
    fn squares(&self) -> [PaintNames; 2] {
        self.paints(1).try_into().expect("two paints")
    }

    /// The extension `by` runs its command, which gives `effect`.
    fn runs(&mut self, by: &str, effect: wire::Effect) -> Result<Value, crate::Error> {
        let (_, desk) = self
            .desks
            .iter()
            .find(|(id, _)| *id == by)
            .expect("one of two");
        desk.lock().unwrap().on_open = Some(effect);
        let ran = self.bench.try_run(&format!("{by}.give"), json!({}));
        self.bench.session.settle(&self.bench.jobs);
        ran
    }

    /// `by` gives `names` for the page shown, or none; the value given.
    fn gives(&mut self, by: &str, names: Option<&PaintNames>) -> Option<Native> {
        let value = names.map(|names| Native::new(names.clone()));
        let effect = left_out(self.document(), self.bench.view().page(), value.clone());
        self.runs(by, effect).expect("it is taken");
        value
    }

    /// What was asked of the engine since the last look, a call like the one before it once.
    fn asked(&self) -> Vec<(usize, PaintsOut)> {
        let asked = std::mem::take(&mut *self.render.drawn.lock().unwrap());
        let mut asked: Vec<_> = (asked.into_iter())
            .map(|(page, drawn)| (page, drawn.paints_out))
            .collect();
        asked.dedup();
        asked
    }

    /// The inks at the middle of the overlap of the page shown, as the Inkspector reads them: whether
    /// Cyan is there, and the spot ink, which is listed in any case.
    fn read(&self) -> (bool, bool) {
        let view = self.bench.view();
        let point = PagePoint {
            page: view.page(),
            x: 50.0,
            y: 50.0,
        };
        let crate::Live::Ready(reading) = self.bench.session.meter_at(self.bench.window, point)
        else {
            panic!("the picture is there");
        };
        let laid = |ink: &str| *reading.sums.get(ink).expect("it is listed") > 0;
        (laid("Cyan"), laid("Spot"))
    }

    /// What `by` is told of its set of `page`.
    fn told(&self, by: &str, page: usize) -> Option<Native> {
        let query = wire::Query::LeftOut {
            window: self.bench.window.0,
            page,
        };
        match self.bench.session.answer_to(by, query) {
            wire::Answer::LeftOut(told) => told,
            other => panic!("{other:?}"),
        }
    }
}

const WHOLE: (bool, bool) = (true, true);

/// Check 4: each page of a window has a set of its own, of the extension that gave it last; what the
/// engine is asked for, what the page shows, and what the query answers, event by event.
#[test]
fn a_page_is_drawn_without_what_an_extension_leaves_out() {
    let mut at = Hidden::new("paints-out-events");
    let [cyan, spot] = at.squares();
    let set = |names: &PaintNames| PaintsOut::new(1, names.clone());
    assert_eq!(at.read(), WHOLE);

    let given = at.gives("one", Some(&spot));
    let asked = std::mem::take(&mut *at.render.drawn.lock().unwrap());
    assert!(!asked.is_empty());
    for (page, drawn) in asked {
        assert_eq!((page, &drawn.paints_out), (1, &set(&spot)));
        // No copy for a tile.
        let names = drawn.paints_out.names().names();
        assert_eq!(names.as_ptr(), spot.names().as_ptr());
    }
    assert_eq!((at.read(), at.told("one", 1)), ((true, false), given));

    // The same names collected anew.
    let again: PaintNames = spot.names().iter().rev().cloned().collect();
    let given = at.gives("one", Some(&again));
    assert_eq!(at.asked(), []);
    assert_eq!(
        (at.read(), at.told("one", 1)),
        ((true, false), given.clone())
    );

    at.bench.run("view.page.next", json!({}));
    at.bench.session.settle(&at.bench.jobs);
    assert_eq!(
        (at.asked(), at.read()),
        (vec![(2, PaintsOut::default())], WHOLE)
    );
    at.bench.run("view.page.previous", json!({}));
    at.bench.session.settle(&at.bench.jobs);
    assert_eq!(at.asked(), []);
    assert_eq!((at.read(), at.told("one", 1)), ((true, false), given));

    // A page not shown. A picture begun anew has its tiles in memory and asks the engine for nothing,
    // so its generation is looked at too.
    let of_two = at.paints(2).pop().map(Native::new);
    let picture = at.bench.view().picture_generation;
    let effect = left_out(at.document(), 2, of_two.clone());
    at.runs("one", effect).expect("it is taken");
    assert_eq!((at.asked(), at.read()), (vec![], (true, false)));
    assert_eq!(at.bench.view().picture_generation, picture);

    at.gives("one", None);
    assert_eq!(
        (at.asked(), at.read(), at.told("one", 1)),
        (vec![], WHOLE, None)
    );
    assert_eq!(at.told("one", 2), of_two, "the other page keeps its own");

    at.gives("one", Some(&spot));
    let given = at.gives("two", Some(&cyan));
    assert_eq!(at.asked(), [(1, set(&cyan))]);
    at.gives("one", None);
    assert_eq!((at.asked(), at.read()), (vec![], (false, true)));
    assert_eq!((at.told("one", 1), at.told("two", 1)), (None, given));

    let off = json!({ "id": "two", "on": false });
    at.bench.run("app.extension", off);
    at.bench.session.settle(&at.bench.jobs);
    assert_eq!(
        (at.asked(), at.read(), at.told("two", 1)),
        (vec![], WHOLE, None)
    );

    let value = Some(Native::new(spot.clone()));
    let other = left_out(at.document() + 1, 1, value);
    at.runs("one", other).expect("it is dropped without a word");
    assert_eq!(
        (at.asked(), at.read(), at.told("one", 1)),
        (vec![], WHOLE, None)
    );

    at.gives("one", Some(&spot));
    assert_eq!(at.asked(), []);
    at.bench.run("view.media", json!({ "shown": true }));
    at.bench.session.settle(&at.bench.jobs);
    assert_eq!(at.asked(), [(1, PaintsOut::default())]);
    assert_eq!((at.read(), at.told("one", 1)), (WHOLE, None));

    at.gives("one", Some(&spot));
    at.asked();
    std::fs::write(&at.path, overlap_pdf("other")).expect("the file changes");
    at.bench.run("file.reload", json!({}));
    at.bench.session.settle(&at.bench.jobs);
    assert_eq!(at.asked(), [(1, PaintsOut::default())]);
    assert_eq!((at.read(), at.told("one", 1)), (WHOLE, None));
}

/// Check 5: a set goes with an extension that is stopped, whatever else it has; and one of a page the
/// document has not, or in a value that is no set of names, stops it.
#[test]
fn a_set_goes_with_the_extension_that_is_stopped() {
    let mut at = Hidden::new("paints-out-stopped");
    let [_, spot] = at.squares();
    at.gives("one", Some(&spot));
    assert_eq!(at.read(), (true, false));
    at.desks[0].1.lock().unwrap().panics = true;
    (at.bench.try_run("one.give", json!({}))).expect_err("the guest breaks");
    at.bench.session.settle(&at.bench.jobs);
    assert_eq!(at.read(), WHOLE);

    let names = Native::new(spot);
    for (page, value) in [(3, names), (1, Native::new(1_u8))] {
        let mut at = Hidden::new("paints-out-refused");
        let effect = left_out(at.document(), page, Some(value));
        let error = at.runs("one", effect).expect_err("it is stopped");
        assert_eq!(
            (error.code, at.read()),
            ("extension.stopped", WHOLE),
            "page {page}"
        );
    }
}

/// Check 6: what is read of the picture has lost the ink of the object hidden; what is of the file,
/// and what is drawn of another page, is asked for as before.
#[test]
fn the_readings_follow_the_picture_and_the_file_stays() {
    let mut at = Hidden::new("paints-out-readings");
    let [_, spot] = at.squares();
    let window = at.bench.window;
    at.bench.session.set_thumbnail_calls(2);
    at.bench.run("coverage.measured", json!({ "on": true }));
    at.bench.run("check.pick", pick(crate::COVERAGE, true));
    let drawer = json!({ "id": PAGES, "open": true });
    at.bench.run("window.drawer", drawer);
    let near = Near {
        pages: 1..=2,
        cells: 1..=2,
        scale: 1.0,
    };
    at.bench.session.set_near(window, near);
    at.bench.poll_until(|session| {
        small(session, window).len() == 2 && !session.check_cells(window).is_empty()
    });
    at.bench.session.settle(&at.bench.jobs);

    let point = json!({ "page": 1, "x": 50.0, "y": 50.0 });
    let area = json!({ "page": 1, "left": 46.0, "bottom": 46.0, "right": 54.0, "top": 54.0 });
    let read = |at: &mut Hidden, id: &str, place: &Value| {
        at.bench.run(id, place.clone());
        at.bench.session.settle(&at.bench.jobs);
        let readings = &at.bench.view().meter().readings;
        let sums = &readings.first().expect("it is read").sums;
        (sums["Cyan"] > 0, sums["Spot"] > 0)
    };
    // The total ink coverage of the page at the measurement resolution.
    let most = |at: &Hidden| {
        let cells = at.bench.session.check_cells(window);
        *cells.iter().max().expect("the page is checked")
    };
    let layers = |at: &Hidden| match (at.bench.session)
        .answer_to("one", wire::Query::Layers { window: window.0 })
    {
        wire::Answer::Layers(Some(layers)) => layers.key,
        other => panic!("{other:?}"),
    };
    let stands = |at: &Hidden| at.bench.session.bridge(at.bench.view()).is_some();
    assert_eq!(read(&mut at, "meter.point", &point), WHOLE);
    assert_eq!(read(&mut at, "meter.area", &area), WHOLE);
    let (whole, key, pages) = (most(&at), layers(&at), small(&at.bench.session, window));

    at.gives("one", Some(&spot));
    at.bench
        .poll_until(|session| !session.check_cells(window).is_empty());
    assert_eq!(read(&mut at, "meter.point", &point), (true, false));
    assert_eq!(read(&mut at, "meter.area", &area), (true, false));
    assert_eq!(most(&at) * 2, whole, "two solid inks, then one");
    assert_eq!(layers(&at), key);
    // The picture an extension asks for, at a resolution of its own.
    at.asked();
    let of = crate::PictureOf {
        area: [40.0, 40.0, 60.0, 60.0],
        longest: 333,
        inks: ShownInks::default(),
    };
    let job = (at.bench.session.page_picture(window, of)).expect("the picture is asked");
    (at.bench.jobs.spawn(job).wait()).expect("it is drawn");
    assert_eq!(at.asked(), [(1, PaintsOut::new(1, spot.clone()))]);
    let now = small(&at.bench.session, window);
    assert_eq!(now.len(), 2);
    for ((page, image), (before, of_before)) in now.iter().zip(&pages) {
        assert!(page == before && Arc::ptr_eq(image, of_before), "{page}");
    }
    // The window's picture and the page in small stand for each other where neither is marked.
    at.bench.run("check.pick", pick(crate::COVERAGE, false));
    at.bench.session.settle(&at.bench.jobs);
    assert!(!stands(&at), "the page in small shows what is hidden");
    at.gives("one", None);
    assert!(stands(&at));
    at.gives("one", Some(&spot));

    // The levels ahead, which are kept on disk.
    let store = TileStore::open(&at.folder.0.join("tiles"), 1 << 30).expect("the store opens");
    let cache = TileCache::new(1 << 30, Some(store));
    at.bench.session.set_tile_cache(cache);
    at.bench.session.set_prepare(crate::Prepare::Rest);
    at.asked();
    let engine = Arc::clone(&at.render);
    let ahead = |_: &Session| {
        engine
            .drawn
            .lock()
            .unwrap()
            .iter()
            .any(|(page, _)| *page == 2)
    };
    at.bench.poll_until(ahead);
    let of_two: Vec<_> = (at.asked().into_iter())
        .filter(|(page, _)| *page == 2)
        .collect();
    assert_eq!(of_two, [(2, PaintsOut::default())]);
}

/// Check 7: Messages tells of the whole page as far as it was drawn, and calls no page clean while a
/// part of it is hidden.
#[test]
fn messages_tell_of_the_whole_page() {
    let mut at = Hidden::of("paints-out-messages", &omissions_pdf());
    let told = |at: &mut Hidden| {
        let page = json!({ "page": at.bench.view().page() });
        let list = at.bench.try_run("omitted.list", page).expect("a list");
        let mut lines = at.bench.panel(at.bench.window, crate::MESSAGES);
        lines.retain(|line| !line.starts_with("(i) "));
        // The file's own, whose layer is off until it is shown.
        let kept_off = lines[0] == "About This File";
        assert_eq!(kept_off, at.bench.session.layers_off(at.bench.window) > 0);
        if kept_off {
            let button = lines.iter().position(|line| line == "[Open Objects]");
            let own: Vec<_> = lines.drain(..=button.expect("the button")).collect();
            let of = "This layer does not print: Hidden (page 5).";
            assert!(own.iter().any(|line| line.starts_with(of)), "{own:?}");
        }
        (lines, list)
    };
    let go = |at: &mut Hidden, page: usize| {
        at.bench.run("view.page.go", json!({ "page": page }));
        at.bench.session.settle(&at.bench.jobs);
    };
    const UNKNOWN: [&str; 2] = [
        "Not Drawn | Not known",
        "Part of the page is hidden, so this list may not be complete.",
    ];
    go(&mut at, 2);
    at.bench.run("omitted.others", json!({}));
    at.bench.run("omitted.show", json!({ "page": 2, "at": 1 }));
    at.bench.session.settle(&at.bench.jobs);
    let before = told(&mut at);
    assert_eq!(before.0[0], "Not Drawn | 1 object");
    let image = at.paints(2);
    at.gives("one", image.first());
    assert_eq!(told(&mut at), before);

    at.bench
        .run("layer.visible", json!({ "layer": "18 0", "on": true }));
    at.bench.session.settle(&at.bench.jobs);
    let (lines, list) = told(&mut at);
    assert_eq!(
        (&list["known"], &list["objects"]),
        (&json!(false), &json!([]))
    );
    assert_eq!(lines[..2], UNKNOWN);
    at.gives("one", None);
    let (lines, list) = told(&mut at);
    assert_eq!(
        (&lines[0], &list["objects"]),
        (&before.0[0], &before.1["objects"])
    );

    go(&mut at, 6);
    let (lines, _) = told(&mut at);
    let clean = ["Not Drawn | None", "Everything the window shows is drawn."];
    assert_eq!(lines[..2], clean);
    let fill = at.paints(6);
    at.gives("one", fill.first());
    let (lines, _) = told(&mut at);
    assert_eq!(lines[..2], UNKNOWN);
}

/// The limit on time: the run of the command that gives a set of 20,000 names, another each time,
/// takes no longer than a frame of the display.
#[test]
#[ignore = "a timing, run in a release build"]
fn a_changed_set_is_taken_within_a_frame() {
    const NAMES: usize = 20_000;
    let mut at = Hidden::of("paints-out-timing", &layers_heavy_pdf());
    let id = at.bench.view().document().expect("a document");
    let names = paint_names(&at.bench.session.documents[&id].document, 1);
    assert!(names.len() >= NAMES, "{} names", names.len());
    let mut took: Vec<Duration> = (0..21)
        .map(|fewer| {
            let set: PaintNames = names[..NAMES - fewer].iter().cloned().collect();
            let effect = left_out(id.0, 1, Some(Native::new(set)));
            at.desks[0].1.lock().unwrap().on_open = Some(effect);
            let start = std::time::Instant::now();
            (at.bench.try_run("one.give", json!({}))).expect("it is taken");
            let took = start.elapsed();
            at.bench.session.settle(&at.bench.jobs);
            took
        })
        .collect();
    took.sort_unstable();
    println!("{:?}, from {:?} to {:?}", took[10], took[0], took[20]);
    assert!(took[10] <= Duration::from_millis(16), "{took:?}");
}
