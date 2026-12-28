//! Highlight Break: `testing::breaks_pdf()` through the engine, and
//! the samples' way through the stub of `session_tests.rs`, whose plates do not change with k.
//! An image as the file holds its samples: `testing::filtered_pdf()`
//! through the engine, and the filter of each call through the stub.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_document::testing::{
    BREAKS_FADE, BREAKS_SIDE, BREAKS_SQUARES, BREAKS_TRIANGLE, FILTERED_IMAGE, FILTERED_SIDE,
    breaks_pdf, breaks_square, filtered_hidden_pdf, filtered_pdf, inks_pdf, layers_pdf,
    layers_pdf_unordered,
};
use ifpdf_view_drawing::{
    Composite, DrawError, EngineRender, ImageFilter, PlatesRequest, Region, Render, ShownInks,
    Tile, ViewImage,
};
use serde_json::json;

use super::inks::{opened, points};
use super::layers::on_layer;
use super::over::{ALL, colors, every_picture, mark_by, marked, pick, section, shown, state};
use super::{A4, Bench, Folder, Kind, Stub, a4_ground, asked_ks, bench_in_flight};
use crate::info::InfoState;
use crate::inks::DisplayColor;
use crate::{BREAK, COVERAGE, FLEXO, METER};

/// The marking's color and the share of the artwork left around it, at first.
pub(super) const RED: [u8; 3] = [220, 0, 0];
const SHARE: f64 = 0.25;

/// Polls until nothing runs, on the guard alone: that is what `Wait::polled` fails at.
pub(super) fn settle(bench: &mut Bench) {
    let start = crate::hang_tests::start();
    loop {
        bench.session.poll(&bench.jobs);
        if !bench.session.busy() {
            return;
        }
        start.check("the jobs end");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The raster's pixel under a place of the page, mm from its top left.
fn pixel(image: &ViewImage, at: [f32; 2]) -> [u32; 2] {
    at.map(|mm| (f64::from(mm) / 25.4 * f64::from(image.ppi)).floor() as u32)
}

/// The colors of `image` over a place of the page in mm.
pub(super) fn over_mm(image: &ViewImage, [left, top, right, bottom]: [f32; 4]) -> Vec<[u8; 3]> {
    let ([x, y], [x1, y1]) = (pixel(image, [left, top]), pixel(image, [right, bottom]));
    let (width, height) = (x1 - x + 1, y1 - y + 1);
    colors(
        image,
        Region {
            x,
            y,
            width,
            height,
        },
    )
}

/// The color at the center of each square.
fn centers(image: &ViewImage) -> [[u8; 3]; 9] {
    std::array::from_fn(|index| {
        let [left, top, right, bottom] = breaks_square(index);
        let (x, y) = ((left + right) / 2.0, (top + bottom) / 2.0);
        over_mm(image, [x, y, x, y])[0]
    })
}

/// the page through the file, the engine, the kinds and the composite. Each example's
/// square is marked or pale; no edge of light artwork is marked; of the fade only the strip at its
/// end; an ink hidden takes its marks with it; off, the picture as before.
#[test]
fn the_weak_places_of_a_page() {
    let folder = Folder::new("133-t-b2");
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    bench.run("view.smoothing.set", json!({ "mode": "4x4" }));
    points(&mut bench);
    bench.session.set_area(bench.window, 400.0, 400.0, 1.0);
    bench.open(&folder.file("breaks.pdf", &breaks_pdf()));
    settle(&mut bench);
    bench.run("ink.kind", json!({ "ink": "Die cut", "kind": "technical" }));
    settle(&mut bench);
    let before = shown(&bench);
    assert_eq!(before.k(), 4, "smoothed 4 × 4");

    bench.run("check.pick", pick(BREAK, true));
    settle(&mut bench);
    let image = shown(&bench);
    let pale = |c: u8| 255 - (f64::from(255 - c) * SHARE).floor() as u8;
    for (index, (found, was)) in centers(&image)
        .into_iter()
        .zip(centers(&before))
        .enumerate()
    {
        let (paints, weak) = BREAKS_SQUARES[index];
        let want = if weak { RED } else { was.map(pale) };
        assert_eq!(found, want, "{paints:?}");
    }

    let [xs, ys] = [0, 1].map(|axis| BREAKS_TRIANGLE.map(|corner| corner[axis]));
    let least = |of: [f32; 3]| of.into_iter().fold(f32::MAX, f32::min);
    let most = |of: [f32; 3]| of.into_iter().fold(f32::MIN, f32::max);
    let triangle = over_mm(&image, [least(xs), least(ys), most(xs), most(ys)]);
    assert!(triangle.iter().any(|c| *c != [255; 3]), "the triangle");
    let edges = triangle.iter().filter(|c| **c == RED).count();
    assert_eq!(edges, 0, "marked at the triangle's edges");

    // The fade's middle row: Cyan falls from 60 % by 1 % a millimeter. The strip starts where the
    // tint passes sample 5, the dot's, and ends where it passes sample 1.
    let [left, top, _, bottom] = BREAKS_FADE;
    let middle = (top + bottom) / 2.0;
    let row = over_mm(&image, [0.0, middle, BREAKS_SIDE - 1.0, middle]);
    let columns: Vec<usize> = (0..row.len()).filter(|x| row[*x] == RED).collect();
    let (first, last) = (columns[0], columns[columns.len() - 1]);
    assert_eq!(columns.len(), last - first + 1, "one run: {columns:?}");
    let passes = |sample: f64| {
        let percent = sample * 256.0 / 65535.0 * 100.0;
        (f64::from(left) + 60.0 - percent) / 25.4 * f64::from(image.ppi)
    };
    let ends = [
        (first as f64, passes(5.0)),
        (last as f64 + 1.0, passes(1.0)),
    ];
    for (at, want) in ends {
        assert!((at - want).abs() <= 2.0, "the strip {columns:?}: {want}");
    }

    let hidden = |on: bool| json!({ "ink": "Cyan", "on": on });
    bench.run("ink.visible", hidden(false));
    settle(&mut bench);
    let others = centers(&shown(&bench)).map(|c| c == RED);
    let want = [false, false, true, true, false, false, true, false, false];
    assert_eq!(others, want, "Cyan hidden: Magenta's and the spot's");
    bench.run("ink.visible", hidden(true));
    settle(&mut bench);
    assert!(*shown(&bench) == *image, "Cyan shown again");

    bench.run("check.pick", pick(BREAK, false));
    settle(&mut bench);
    let after = shown(&bench);
    assert!(*after == *before && after.k() == 4, "off: as before");
}

/// A tool that goes by samples, picked on a smoothed page: an action of kind `tool`, whose
/// `screen` and `sharp` wait for a picture of its own pass, though the smoothed one is colored anew
/// after the command; Smooth Edges switched meanwhile draws nothing: no `view` line, ended at once.
#[test]
fn a_tool_by_samples_is_no_smoothing() {
    let folder = Folder::new("log-tool-kind");
    let stub = gated();
    let mut bench = opened(&stub, &folder);
    bench.session.set_rough(false);
    bench.run("view.smoothing.set", json!({ "mode": "4x4" }));
    bench.drain(&stub);
    points(&mut bench);
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    bench.session.tile_cache().trim();
    // The events of a command's last action.
    let told = |bench: &Bench, command: &str| {
        let events = bench.session.timing().events();
        let last = (events.iter().rev())
            .find(|e| e.name == "action" && e.text("command") == Some(command))
            .and_then(|e| e.int("a"))
            .expect("the action");
        let of = events.into_iter().filter(|e| e.int("a") == Some(last));
        of.collect::<Vec<_>>()
    };
    let reached = |events: &[Arc<crate::timing::Event>], name: &str| {
        let mut milestones = events.iter().filter(|e| e.name == "milestone");
        milestones
            .find(|e| e.text("name") == Some(name))
            .map(|e| e.int("k"))
    };

    bench.run("check.pick", pick(BREAK, true));
    bench.poll_until(|_| bench_in_flight(&stub));
    for _ in 0..50 {
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(2));
    }
    let picked = told(&bench, "check.pick");
    let view = picked.iter().find(|e| e.name == "view").expect("its view");
    assert_eq!(view.text("kind"), Some("tool"));
    for name in ["screen", "sharp"] {
        assert_eq!(reached(&picked, name), None, "{name} of the picture before");
    }

    bench.run("view.smoothing.set", json!({ "mode": "2x2" }));
    let switched = told(&bench, "view.smoothing.set");
    let names: Vec<_> = switched.iter().map(|e| e.name).collect();
    assert_eq!(names, ["action", "action.end"]);
    assert_eq!(switched[1].text("outcome"), Some("done"));

    bench.drain(&stub);
    let picked = told(&bench, "check.pick");
    for name in ["screen", "sharp"] {
        assert_eq!(reached(&picked, name), Some(Some(1)), "{name} by samples");
    }
}

/// The state of the window with the tool on and its view checked at 2 %, or not checked yet.
fn says(checked: bool) -> (Option<&'static str>, Option<String>) {
    let status = match checked {
        true => "Highlight break under 2 %",
        false => "Highlight break: not checked yet",
    };
    (Some(BREAK), Some(status.to_string()))
}

/// The note of the tool's first line, at the view's ppi when checked.
fn note(bench: &Bench, checked: bool) -> String {
    if !checked {
        return "This view is not checked yet.".to_string();
    }
    format!(
        "Checked at view resolution, {} ppi, without edge smoothing. With the whole sheet in \
         view a thin strip may be missed: zoom in to be sure. A tint under 0.4 %, or below the \
         minimum dot by less than 0.4 %, may not be marked.",
        bench.view().ppi()
    )
}

/// The stub of the ink tests whose plates calls wait for their gates.
pub(super) fn gated() -> Arc<Stub> {
    Stub::known(Stub {
        numbered: false,
        ..Arc::into_inner(Stub::new(A4, true)).unwrap()
    })
}

/// while the tool is on no plates above k 1 are asked: from memory, else by one k 1 pass,
/// over a pan, a zoom and another file; Smooth Edges pressed meanwhile starts nothing and acts
/// once the tool is off; Total ink coverage in its place has the sharp tiles back.
#[test]
fn the_tool_reads_k_1_alone() {
    let folder = Folder::new("133-t-b3");
    let stub = gated();
    let mut bench = opened(&stub, &folder);
    bench.session.set_rough(false);
    bench.run("view.smoothing.set", json!({ "mode": "4x4" }));
    bench.drain(&stub);
    points(&mut bench);
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    let sharp = shown(&bench);
    assert_eq!(sharp.k(), 4);
    let calls = stub.calls();
    for (on, k) in [(true, 1), (false, 4)] {
        mark_by(&mut bench, &stub, BREAK, on);
        let asked = asked_ks(&stub, calls);
        assert_eq!((shown(&bench).k(), asked), (k, vec![]), "on: {on}");
    }
    assert!(*shown(&bench) == *sharp, "off: the picture before");

    bench.session.tile_cache().trim();
    mark_by(&mut bench, &stub, BREAK, true);
    assert_eq!(asked_ks(&stub, calls), [1], "one pass");
    bench.run("view.pan", json!({ "dx": -300.0, "dy": -700.0 }));
    bench.poll_until(|_| bench_in_flight(&stub));
    let pan = stub.calls();
    bench.run("view.smoothing.set", json!({ "mode": "2x2" }));
    bench.session.poll(&bench.jobs);
    let started = (stub.calls(), stub.canceled(pan - 1));
    assert_eq!(started, (pan, false), "Smooth Edges: the call goes on");
    assert_eq!(bench.view().smoothing().ceiling(), 2, "it is set");
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 3.0 }));
    bench.drain(&stub);
    bench.open(&folder.file("other.pdf", &layers_pdf()));
    bench.drain(&stub);
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    bench.drain(&stub);
    let asked = asked_ks(&stub, calls);
    assert!(asked.len() > 4, "each draws: {asked:?}");
    assert!(asked.iter().all(|k| *k == 1), "only k 1: {asked:?}");
    assert_eq!(state(&bench, bench.window), says(true));

    let calls = stub.calls();
    mark_by(&mut bench, &stub, BREAK, false);
    let k = shown(&bench).k();
    assert_eq!((k, asked_ks(&stub, calls)), (2, vec![2]), "off: as set");

    let plain = shown(&bench);
    mark_by(&mut bench, &stub, BREAK, true);
    assert_eq!(shown(&bench).k(), 1);
    let calls = stub.calls();
    mark_by(&mut bench, &stub, COVERAGE, true);
    let image = shown(&bench);
    assert_eq!((image.k(), stub.calls()), (2, calls), "the sharp tiles");
    assert!(image.rgba == marked(&plain, 300, &ALL), "by the limit");
}

/// the status part and the note say "not checked yet" until the picture shown is of the
/// present layers and carries the tool's marks over the whole visible region: not under another
/// tool's marks, not off the drawn cells, not over the former layers; a canceled trial shows such
/// a picture too; a Stop Drawing leaves what they say.
#[test]
fn not_checked_until_its_picture_is_there() {
    let folder = Folder::new("133-t-b3-wait");
    let stub = gated();
    let mut bench = Bench::new(stub.clone(), 2);
    points(&mut bench);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&folder.file("layers.pdf", &layers_pdf()));
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    // One ink alone: the list holds inks of the stub's tiles the file has not, and would change
    // the marking as tiles come and go.
    bench.run("ink.alone", json!({ "ink": "Cyan" }));
    mark_by(&mut bench, &stub, COVERAGE, true);
    let covered = shown(&bench);

    let tells = |bench: &Bench, checked: bool, at: &str| {
        assert_eq!(state(bench, w), says(checked), "{at}");
        let tip = format!("(i) {}", note(bench, checked));
        assert!(section(bench, w).contains(&tip), "{at}: {tip}");
    };
    // Polls until a plates call of the window is held.
    let held = |bench: &mut Bench| {
        bench.poll_until(|_| bench_in_flight(&stub));
        assert!(!bench.session.stops(w, Kind::Plates).is_empty());
    };
    bench.session.tile_cache().trim();
    bench.run("check.pick", pick(BREAK, true));
    held(&mut bench);
    tells(&bench, false, "picked");
    bench.run("view.draw.stop", json!({}));
    assert!(
        Arc::ptr_eq(&shown(&bench), &covered),
        "Total ink coverage's"
    );
    tells(&bench, false, "stopped over another tool's marks");

    bench.run("view.pan", json!({ "dy": -10.0 }));
    bench.drain(&stub);
    tells(&bench, true, "drawn");
    bench.run("view.draw.stop", json!({}));
    tells(&bench, true, "stopped on a finished view");

    bench.run("view.pan", json!({ "dy": -2500.0 }));
    held(&mut bench);
    tells(&bench, false, "panned off the drawn cells");
    bench.drain(&stub);
    tells(&bench, true, "drawn there");

    // A color is tried while the last of the view's composites are made; Cancel shows them.
    mark_by(&mut bench, &stub, BREAK, false);
    bench.run("check.pick", pick(BREAK, true));
    let some = |v: &crate::View| v.composing.is_some() && !v.composites.is_empty();
    bench.poll_until(|s| s.view(w).is_some_and(some));
    let made = bench.view().composites.len();
    bench.session.trial_start(w, "Cyan");
    let tried = DisplayColor::Rgb([0, 128, 0]);
    bench.session.trial_color(w, tried);
    bench.poll_until(|s| s.view(w).is_some_and(|v| v.composites.len() > made));
    tells(&bench, false, "composed, a color tried");
    bench.session.trial_end(w);
    tells(&bench, true, "the trial canceled");

    on_layer(&mut bench, "layer.visible", "Artwork", Some(false)).unwrap();
    held(&mut bench);
    tells(&bench, false, "over the former layers");
    bench.run("view.draw.stop", json!({}));
    tells(&bench, false, "stopped over the former layers");
}

/// every picture that comes holds k 1 tiles and is marked: the ground and the view's.
#[test]
fn every_picture_carries_the_weak_marks() {
    let least = 255 - (255.0 * SHARE).floor() as u8;
    let (seen, ppi) = every_picture("133-t-b3-every", BREAK, (RED, least));
    let ks: Vec<u8> = seen.iter().map(|picture| picture.k()).collect();
    assert!(ks.iter().all(|k| *k == 1), "{ks:?}");
    for (ppi, what) in [(a4_ground(), "the ground"), (ppi, "the view's")] {
        let is = |picture: &&Arc<ViewImage>| picture.ppi == ppi;
        let mut of = seen.iter().filter(is);
        assert!(
            of.any(|picture| colors(picture, picture.region).contains(&RED)),
            "{what} with its marks"
        );
    }
}

/// The pixels of `image` whose centers lie inside `rect`, points from the page's top left, by
/// `margin` pixels or more: their places in `image.rgba`.
fn inside(image: &ViewImage, rect: [f32; 4], margin: f64) -> Vec<usize> {
    let [left, top, right, bottom] = rect.map(|pt| f64::from(pt) / 72.0 * f64::from(image.ppi));
    let Region { x, y, width, .. } = image.region;
    (0..image.rgba.len() / 4)
        .filter(|index| {
            let (column, row) = (
                (index % width as usize) as u32,
                (index / width as usize) as u32,
            );
            let (cx, cy) = (f64::from(x + column) + 0.5, f64::from(y + row) + 0.5);
            cx > left + margin && cx < right - margin && cy > top + margin && cy < bottom - margin
        })
        .collect()
}

/// The color of pixel `index` of `image`.
fn at(image: &ViewImage, index: usize) -> [u8; 3] {
    let pixel = &image.rgba[index * 4..index * 4 + 3];
    [pixel[0], pixel[1], pixel[2]]
}

/// The column of Cyan 3 of `filtered_pdf()`'s image: its last quarter.
fn weak_column() -> [f32; 4] {
    let [left, top, right, bottom] = FILTERED_IMAGE;
    [left + (right - left) * 0.75, top, right, bottom]
}

/// red fills the column of Cyan 3 to a pixel at its edges, and nothing else; how many
/// pixels a pixel or more inside it.
fn marks_the_weak_column(image: &ViewImage, at_: &str) -> usize {
    let column = weak_column();
    let within = inside(image, column, 1.0);
    for index in &within {
        assert_eq!(at(image, *index), RED, "{at_}: inside the column");
    }
    let near: std::collections::HashSet<usize> = inside(image, column, -1.0).into_iter().collect();
    let outside = (0..image.rgba.len() / 4).filter(|index| !near.contains(index));
    for index in outside {
        assert_ne!(at(image, index), RED, "{at_}: outside the column");
    }
    within.len()
}

/// `testing::filtered_pdf()` through the census, the engine's option and the
/// composite, Smooth Edges off. With no tool its two pages differ; with Highlight Break on page 1
/// is drawn as page 2, which has no key, and only the column of Cyan 3 is marked; Simulate Flexo
/// loses its ink exactly where the marks are; off, page 1 as at first.
#[test]
fn an_image_is_marked_by_its_samples() {
    let folder = Folder::new("154-t-n3");
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    bench.run("view.smoothing.set", json!({ "mode": "off" }));
    points(&mut bench);
    let w = bench.window;
    bench.session.set_area(w, 400.0, 400.0, 1.0);
    bench.open(&folder.file("filtered.pdf", &filtered_pdf()));
    settle(&mut bench);
    let page = |bench: &mut Bench, page: usize| {
        bench.run("view.page.go", json!({ "page": page }));
        settle(bench);
        shown(bench)
    };
    let first = shown(&bench);
    let plain = page(&mut bench, 2);
    assert_eq!(first.region, plain.region);
    assert!(
        first.rgba != plain.rgba,
        "no tool: the filter draws page 1 apart"
    );
    page(&mut bench, 1);

    bench.run("check.pick", pick(BREAK, true));
    settle(&mut bench);
    let events = bench.session.timing().events();
    let picked = (events.iter().rev())
        .find(|e| e.name == "action" && e.text("command") == Some("check.pick"))
        .and_then(|e| e.int("a"))
        .expect("the action");
    let view = (events.iter())
        .find(|e| e.name == "view" && e.int("a") == Some(picked))
        .expect("its view line");
    assert_eq!(view.text("kind"), Some("tool"), "a new filter");

    let marked = shown(&bench);
    for zoom in ["Fit", "4"] {
        if zoom == "4" {
            bench.run("view.zoom.set", json!({ "scale": 4.0 }));
            settle(&mut bench);
        }
        let one = shown(&bench);
        let two = page(&mut bench, 2);
        page(&mut bench, 1);
        assert_eq!(one.region, two.region, "{zoom}");
        assert!(one.rgba == two.rgba, "{zoom}: page 1 as page 2");
        assert!(
            marks_the_weak_column(&one, zoom) > 0,
            "{zoom}: the column is seen"
        );
    }
    bench.run("view.zoom.fit", json!({}));
    settle(&mut bench);
    assert!(*shown(&bench) == *marked, "Fit again");

    bench.run("check.pick", pick(FLEXO, true));
    settle(&mut bench);
    let printed = shown(&bench);
    let two = page(&mut bench, 2);
    page(&mut bench, 1);
    assert!(printed.rgba == two.rgba, "Simulate Flexo: page 1 as page 2");
    for index in inside(&marked, FILTERED_IMAGE, 0.0) {
        let lost = at(&printed, index) == [255; 3] && at(&plain, index) != [255; 3];
        assert_eq!(at(&marked, index) == RED, lost, "pixel {index}");
    }

    bench.run("check.pick", pick(FLEXO, false));
    settle(&mut bench);
    assert!(*shown(&bench) == *first, "off: page 1 as at first");
}





struct Filtering {
    stub: Arc<Stub>,
    filtered: [u8; 32],
    latch: (Mutex<bool>, Condvar),
    fails: AtomicBool,
    asked: Mutex<Vec<(ImageFilter, u8, u32)>>,
}

impl Filtering {
    /// Holds the census, or lets it in.
    fn hold(&self, held: bool) {
        *self.latch.0.lock().unwrap() = !held;
        self.latch.1.notify_all();
    }

    fn held(&self) -> bool {
        !*self.latch.0.lock().unwrap()
    }

    /// The calls from `from` (from 0).
    fn asked(&self, from: usize) -> Vec<(ImageFilter, u8, u32)> {
        self.asked.lock().unwrap()[from..].to_vec()
    }

    fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

impl Render for Filtering {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        let images = request.drawn.images;
        (self.asked.lock().unwrap()).push((images, request.max_k, request.ppi));
        let mut tiles = self.stub.plates(document, request)?;
        if document.hash() == self.filtered {
            let weak = request.page == 1 && images == ImageFilter::Document;
            for plate in tiles.iter_mut().flat_map(|tile| tile.plates.iter_mut()) {
                let value = if weak && plate.name == "Cyan" { 3 } else { 0 };
                plate.samples = vec![value; plate.samples.len()].into();
            }
        }
        Ok(tiles)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite, DrawError> {
        self.stub.composite(document, tile, shown)
    }

    fn swatch(&self, document: &Document, equivalent: [u16; 4]) -> Result<[u8; 3], DrawError> {
        self.stub.swatch(document, equivalent)
    }

    fn from_lab(&self, document: &Document, lab: [f32; 3]) -> Result<[u8; 3], DrawError> {
        self.stub.from_lab(document, lab)
    }

    fn to_lab(&self, document: &Document, rgb: [u8; 3]) -> Result<[f32; 3], DrawError> {
        self.stub.to_lab(document, rgb)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        self.stub.size(document, page)
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.stub.raster(document, page, ppi)
    }

    fn info(&self, document: &Document, cancel: &Cancel) -> ifpdf_view_document::FileInfo {
        let mut open = self.latch.0.lock().unwrap();
        while !*open {
            open = self.latch.1.wait(open).unwrap();
        }
        drop(open);
        assert!(!self.fails.load(Ordering::SeqCst), "the census fails");
        document.info(cancel)
    }
}

/// Polls, every gate of the stub opened, until no job of the window runs and the census is in
/// or held; after every poll no picture of the window, the ground's too, holds the marks' color.
fn unmarked(bench: &mut Bench, render: &Filtering, at_: &str) {
    let start = crate::hang_tests::start();
    loop {
        render.stub.open_all();
        bench.session.poll(&bench.jobs);
        let view = bench.view();
        let ground = view.ground.image.iter().cloned();
        for picture in bench
            .session
            .pictures(bench.window)
            .into_iter()
            .chain(ground)
        {
            let red =
                (picture.rgba.as_chunks::<4>().0.iter()).any(|[r, g, b, _]| [*r, *g, *b] == RED);
            assert!(!red, "{at_}: a marked picture at {} ppi", picture.ppi);
        }
        // The guard alone: the end is idleness but for the census held, and `Wait::polled` fails at it.
        let census = bench.session.info_job.is_none() || render.held();
        if bench.session.running.is_empty() && census {
            return;
        }
        start.check(format_args!("{at_}: the jobs end"));
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// no picture with a false mark on the way, and no page drawn twice. On page
/// 1 of `filtered_pdf()`, whose samples under the filter are all weak: before the census the
/// tool waits with the file's filter; once in, every call is without it, the ground's and the
/// Ink Meter's too, until the tool is off. On page 2 the filter stays. `inks_pdf()` opened with
/// the tool on: its census let in under the first call changes nothing drawn. A layer switched on
/// `layers_pdf()`, with no such image, changes nothing of the filter; on `filtered_hidden_pdf()`
/// the filter goes once the image's layer is on. A failed gathering draws without it.
#[test]
fn no_picture_with_a_false_mark() {
    let folder = Folder::new("154-t-n4");
    let filtered = filtered_pdf();
    let render = Arc::new(Filtering {
        stub: gated(),
        filtered: Document::open(filtered.clone()).unwrap().hash(),
        latch: (Mutex::new(false), Condvar::new()),
        fails: AtomicBool::new(false),
        asked: Mutex::new(Vec::new()),
    });
    let mut bench = Bench::new(render.clone(), 3);
    points(&mut bench);
    let w = bench.window;
    bench.run("view.smoothing.set", json!({ "mode": "2x2" }));
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&folder.file("filtered.pdf", &filtered));
    unmarked(&mut bench, &render, "opened");
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.run("check.pick", pick(BREAK, true));
    unmarked(&mut bench, &render, "picked before the census");
    assert_eq!(state(&bench, w), says(false));
    let asked = render.asked(0);
    let filters = |asked: &[(ImageFilter, u8, u32)]| -> Vec<ImageFilter> {
        asked.iter().map(|(images, ..)| *images).collect()
    };
    let only = |asked: &[(ImageFilter, u8, u32)], filter: ImageFilter| {
        !asked.is_empty() && filters(asked).iter().all(|images| *images == filter)
    };
    assert!(only(&asked, ImageFilter::Document), "{asked:?}");

    let from = render.count();
    render.hold(false);
    unmarked(&mut bench, &render, "the census in");
    let asked = render.asked(from);
    assert!(only(&asked, ImageFilter::Off), "{asked:?}");
    assert!(asked.iter().all(|(_, k, _)| *k == 1), "{asked:?}");
    let ground = a4_ground();
    assert!(
        asked.iter().any(|(.., ppi)| *ppi == ground),
        "the ground's: {asked:?}"
    );
    assert_eq!(state(&bench, w), says(true));

    let from = render.count();
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    unmarked(&mut bench, &render, "the pan");
    bench.run("tool.pick", json!({ "id": METER }));
    let (x, y) = (FILTERED_SIDE / 2.0, FILTERED_SIDE / 2.0);
    bench.run("meter.point", json!({ "page": 1, "x": x, "y": y }));
    unmarked(&mut bench, &render, "the meter");
    let asked = render.asked(from);
    assert!(only(&asked, ImageFilter::Off), "{asked:?}");

    bench.run("check.pick", pick(BREAK, false));
    let from = render.count();
    bench.run("view.pan", json!({ "dy": -1500.0 }));
    unmarked(&mut bench, &render, "off");
    assert!(only(&render.asked(from), ImageFilter::Document));

    bench.run("check.pick", pick(BREAK, true));
    let from = render.count();
    bench.run("view.page.go", json!({ "page": 2 }));
    bench.drain(&render.stub);
    assert!(only(&render.asked(from), ImageFilter::Document), "page 2");

    render.hold(true);
    let stub = &render.stub;
    let calls = stub.calls();
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    bench.poll_until(|_| bench_in_flight(stub));
    render.hold(false);
    let ready = |s: &crate::Session| {
        let id = s.view(w).and_then(|view| view.document);
        id.and_then(|id| s.file_info(id))
            .is_some_and(|info| matches!(info, InfoState::Ready(_)))
    };
    bench.poll_until(ready);
    bench.drain(stub);
    assert_eq!(stub.calls() - calls, 1, "one call over the opening");
    assert_eq!((stub.max_k(calls), stub.canceled(calls)), (1, false));
    assert!(
        colors(&shown(&bench), shown(&bench).region).contains(&RED),
        "marked"
    );

    let from = render.count();
    bench.open(&folder.file("layers.pdf", &layers_pdf()));
    bench.poll_until(ready);
    bench.drain(stub);
    assert!(only(&render.asked(from), ImageFilter::Document), "layers");
    let from = render.count();
    on_layer(&mut bench, "layer.visible", "Artwork", Some(false)).unwrap();
    bench.drain(stub);
    let asked = render.asked(from);
    assert!(
        only(&asked, ImageFilter::Document),
        "a layer switched, no image to filter on any: {asked:?}"
    );

    let from = render.count();
    bench.open(&folder.file("hidden.pdf", &filtered_hidden_pdf()));
    bench.poll_until(ready);
    bench.drain(stub);
    let asked = render.asked(from);
    assert!(
        only(&asked, ImageFilter::Document),
        "the image is hidden: {asked:?}"
    );
    let from = render.count();
    on_layer(&mut bench, "layer.visible", "Off", Some(true)).unwrap();
    bench.drain(stub);
    let asked = render.asked(from);
    assert!(
        only(&asked, ImageFilter::Off),
        "its layer switched on: {asked:?}"
    );

    render.fails.store(true, Ordering::SeqCst);
    bench.open(&folder.file("unordered.pdf", &layers_pdf_unordered()));
    bench.poll_until(|s| {
        let id = s.view(w).and_then(|view| view.document);
        id.and_then(|id| s.file_info(id))
            .is_some_and(|info| matches!(info, InfoState::Failed(_)))
    });
    bench.drain(stub);
    let from = render.count();
    bench.run("view.page.go", json!({ "page": 2 }));
    bench.drain(stub);
    let asked = render.asked(from);
    assert!(
        only(&asked, ImageFilter::Off),
        "a failed gathering: {asked:?}"
    );
}
