//! The comments drawn over the page, on the engine.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_document::testing::{
    COMMENTED_CROP, ReviewForm, ReviewRow, commented_pdf, review as review_of,
};
use ifpdf_view_drawing::{
    CommentArea, Composite, DrawError, Drawn, EngineRender, Kept, MARGIN, OwnColor, PageBoxes,
    PlatesRequest, Region, Render, ShownInk, ShownInks, Tile, TileCache, TileStore, WideColor,
    tile_cells,
};
use serde_json::json;

use super::{Bench, Folder, entry_comes};
use crate::session::Session;
use crate::session::schedule::{compose_tile, plates_request};
use crate::{Around, View, WindowId};

/// Columns and rows of tiles.
type Cells = Vec<(u32, u32)>;
/// The inks of a pixel.
type Samples = Vec<(String, u8)>;

/// The places of the comments of [`commented_pdf`], page by page.
const PLACES: [[[f64; 4]; 2]; 2] = [
    [[90.0, 70.0, 150.0, 130.0], [160.0, 60.0, 220.0, 90.0]],
    [[38.0, 154.0, 164.0, 186.0], [100.0, 80.0, 180.0, 120.0]],
];
/// The text of page 2, whose edges the engine smooths a little otherwise on the page it composes for
/// a comment, drawn or not.
const LETTERS: [f64; 4] = [38.0, 150.0, 180.0, 190.0];

/// The engine: counts the calls of either page, holds one with comments and refuses them.
#[derive(Default)]
struct Watched {
    plain: AtomicUsize,
    areas: AtomicUsize,
    /// The cells of each call with comments, and whether it was canceled.
    drawn: Mutex<Vec<(u32, Cells)>>,
    canceled: AtomicUsize,
    /// Told as a call with comments begins, which then waits for its cancel or for `holds` to go.
    entered: Mutex<Option<Sender<()>>>,
    holds: AtomicBool,
    refuses: AtomicBool,
}

impl Watched {
    fn with_comments(&self) -> usize {
        self.drawn.lock().unwrap().len()
    }

    fn calls(&self) -> [usize; 3] {
        let of = |count: &AtomicUsize| count.load(Ordering::SeqCst);
        [of(&self.plain), self.with_comments(), of(&self.areas)]
    }

    /// The next calls with comments wait, each told on the channel.
    fn hold(&self) -> Receiver<()> {
        let (sender, entries) = channel();
        *self.entered.lock().unwrap() = Some(sender);
        self.holds.store(true, Ordering::SeqCst);
        entries
    }
}

impl Render for Watched {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        if !request.drawn.comments {
            self.plain.fetch_add(1, Ordering::SeqCst);
            return EngineRender.plates(document, request);
        }
        let raster = EngineRender.raster(document, request.page, request.ppi)?;
        let cells = tile_cells(request.region, raster)?;
        self.drawn.lock().unwrap().push((request.ppi, cells));
        if let Some(entered) = &*self.entered.lock().unwrap() {
            let _ = entered.send(());
        }
        let start = crate::hang_tests::start();
        while self.holds.load(Ordering::SeqCst) {
            if request.cancel.is_cancelled() {
                self.canceled.fetch_add(1, Ordering::SeqCst);
                return Err(DrawError::Canceled);
            }
            start.check("a held call goes");
            std::thread::sleep(Duration::from_millis(1));
        }
        if self.refuses.load(Ordering::SeqCst) {
            return Err(DrawError::Refused {
                code: "pdf.malformed",
                message: "a broken comment".to_string(),
            });
        }
        EngineRender.plates(document, request)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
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
        self.areas.fetch_add(1, Ordering::SeqCst);
        EngineRender.comment_area(document, page, cancel)
    }
}

/// A bench over `file`, its view of 800 by 600 points, nothing drawn ahead.
fn bench(folder: &Folder, file: &[u8]) -> (Bench, Arc<Watched>) {
    let watched = Arc::new(Watched::default());
    let mut bench = Bench::new(watched.clone(), 2);
    (bench.registrar)
        .give_points(&mut bench.session)
        .expect("View's points hold");
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    let path = folder.file("page.pdf", file);
    bench.open(&path);
    (bench, watched)
}

fn settled(folder: &Folder, file: &[u8]) -> (Bench, Arc<Watched>) {
    let (mut bench, watched) = bench(folder, file);
    bench.session.settle(&bench.jobs);
    (bench, watched)
}

/// The whole picture on the screen: its raster and its pixels.
fn picture(bench: &Bench) -> ((u32, u32), Vec<[u8; 4]>) {
    let image = bench.view().shown.as_ref().expect("a picture");
    let whole = (image.region.width, image.region.height);
    assert_eq!(whole, image.raster);
    (image.raster, image.rgba.as_chunks::<4>().0.to_vec())
}

/// The pixels a rectangle of the page's space takes, turned by `rotate`, `by` pixels wider: left,
/// top, right and bottom.
fn pixels(rect: [f64; 4], rotate: u16, ppi: u32, by: f64) -> [f64; 4] {
    let [left, bottom, _, top] = COMMENTED_CROP.map(f64::from);
    let [x0, y0, x1, y1] = rect;
    let shown = match rotate {
        0 => [x0 - left, top - y1, x1 - left, top - y0],
        _ => [y0 - bottom, x0 - left, y1 - bottom, x1 - left],
    };
    let [x0, y0, x1, y1] = shown.map(|side| side * f64::from(ppi) / 72.0);
    [x0 - by, y0 - by, x1 + by, y1 + by]
}

fn within([x0, y0, x1, y1]: [f64; 4], (x, y): (u32, u32)) -> bool {
    let (x, y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
    x0 <= x && x <= x1 && y0 <= y && y <= y1
}

/// The cells of a page's raster that `rects` touch.
fn touched(rects: &[[f64; 4]], raster: (u32, u32)) -> HashSet<(u32, u32)> {
    let mut cells = HashSet::new();
    for [x0, y0, x1, y1] in rects.iter().copied() {
        let (x, y) = (x0.max(0.0) as u32, y0.max(0.0) as u32);
        let region = Region {
            x,
            y,
            width: (x1.ceil() as u32).min(raster.0) - x,
            height: (y1.ceil() as u32).min(raster.1) - y,
        };
        cells.extend(tile_cells(region, raster).unwrap());
    }
    cells
}

/// The page as the view shows it, drawn by the engine alone, with comments or without: the samples of
/// its plates and its picture.
fn drawn(bench: &Bench, comments: bool) -> (Vec<Samples>, Vec<[u8; 4]>) {
    let view = bench.view();
    let open = &bench.session.documents[&view.document().unwrap()];
    let (ppi, page) = (view.ppi(), view.page());
    let raster = EngineRender.raster(&open.document, page, ppi).unwrap();
    let whole = Region {
        x: 0,
        y: 0,
        width: raster.0,
        height: raster.1,
    };
    let k = view.shown.as_ref().unwrap().k();
    let kept = Kept::new(&open.document, 1 << 28);
    let drawn = Drawn {
        comments,
        ..view.drawn()
    };
    let request = plates_request(page, ppi, whole, (k, k), &kept, drawn, Cancel::new());
    let tiles = EngineRender.plates(&open.document, &request).unwrap();
    let count = raster.0 as usize * raster.1 as usize;
    let (mut plates, mut pixels) = (vec![Vec::new(); count], vec![[0; 4]; count]);
    let mut shown = view.shown_inks();
    // An ink a comment brings is none of the document's: it is shown in its own color.
    for plate in tiles.iter().flat_map(|tile| &tile.plates) {
        if !shown.inks.iter().any(|ink| ink.name == plate.name) {
            shown.inks.push(ShownInk {
                name: plate.name.clone(),
                color: None,
                ..shown.inks[0].clone()
            });
        }
    }
    for tile in tiles {
        let made = compose_tile(&EngineRender, &open.document, &tile, (&shown, &shown));
        let made = made.unwrap_or_else(|_| panic!("the picture"));
        let Region { x, y, width, .. } = tile.region;
        for (at, pixel) in made.rgba.as_chunks::<4>().0.iter().enumerate() {
            let (dx, dy) = (at % width as usize, at / width as usize);
            let to = (y as usize + dy) * raster.0 as usize + x as usize + dx;
            pixels[to] = *pixel;
            let inks = tile
                .plates
                .iter()
                .map(|of| (of.name.clone(), of.samples[at]));
            plates[to] = inks.filter(|(_, sample)| *sample > 0).collect();
        }
    }
    (plates, pixels)
}

/// Whether the plates of a pixel are the same but for the engine's rounding.
fn same(a: &[(String, u8)], b: &[(String, u8)]) -> bool {
    let of = |plates: &[(String, u8)], name: &str| {
        let found = plates.iter().find(|(ink, _)| ink == name);
        found.map_or(0, |(_, sample)| *sample)
    };
    let mut names = a.iter().chain(b).map(|(name, _)| name);
    names.all(|name| of(a, name).abs_diff(of(b, name)) <= 2)
}

/// The picture has the second page's pixels at the comments and the artwork's elsewhere. Page 1's
/// boxes come to pixels through the page's matrix, page 2's comments make the engine compose the page
/// otherwise, so it tells no boxes. Defects: a cell left out, a wrong matrix, and artwork changed
/// beside a highlight.
#[test]
fn the_comments_lie_over_their_places_alone() {
    let folder = Folder::new("comments-over-the-page");
    for (page, rotate) in [(1, 0), (1, 90), (2, 0)] {
        let what = format!("page {page} at {rotate}");
        let of = |file: Vec<u8>| {
            let (mut bench, _) = settled(&folder, &file);
            bench.run("view.page.go", json!({ "page": page }));
            bench.session.settle(&bench.jobs);
            bench
        };
        let bare = of(commented_pdf(rotate, false));
        let mut bench = of(commented_pdf(rotate, true));
        let (raster, shown) = picture(&bench);
        let (same_raster, artwork) = picture(&bare);
        assert_eq!(raster, same_raster, "{what}");
        assert_eq!(
            bench.view().shown_inks(),
            bare.view().shown_inks(),
            "{what}"
        );
        let (without, plain) = drawn(&bench, false);
        let (with, commented) = drawn(&bench, true);
        let grown = |[x0, y0, x1, y1]: [f64; 4]| {
            // The rectangle without an appearance has half its line outside.
            let by = if page == 1 { 1.5 } else { MARGIN };
            [x0 - by, y0 - by, x1 + by, y1 + by]
        };
        let ppi = bench.view().ppi();
        let places = PLACES[page - 1].map(|rect| pixels(grown(rect), rotate, ppi, 2.0));
        let letters = pixels(LETTERS, rotate, ppi, 0.0);
        let mut changed = 0;
        for (at, pixel) in shown.iter().enumerate() {
            let place = (at as u32 % raster.0, at as u32 / raster.0);
            if places.iter().any(|rect| within(*rect, place)) {
                let equal = same(&without[at], &with[at]);
                changed += usize::from(!equal);
                let right = *pixel == commented[at] || (equal && *pixel == plain[at]);
                assert!(right, "{what}, {place:?}: {pixel:?} {:?}", commented[at]);
            } else {
                assert_eq!(*pixel, artwork[at], "{what}, {place:?}");
            }
        }
        assert!(changed > 1000, "{what}: {changed} pixels of comments");
        // The cells asked are those of the places, not the page's; the engine's own boxes may be
        // wider than what it draws.
        let asked = bench.view().comment_layers.cells(ppi);
        let of_places = touched(&places, raster);
        assert!(asked.is_superset(&of_places), "{what}: {asked:?}");
        assert!(page == 1 || asked == of_places, "{what}: {asked:?}");
        assert!(asked.len() < tile_cells(whole(raster), raster).unwrap().len());

        bench.run("comments.on.page", json!({ "shown": false }));
        bench.session.settle(&bench.jobs);
        let (_, off) = picture(&bench);
        for (at, pixel) in off.iter().enumerate() {
            let place = (at as u32 % raster.0, at as u32 / raster.0);
            assert_eq!(*pixel, plain[at], "{what}, off, {place:?}");
            if page == 1 || !within(letters, place) {
                assert_eq!(*pixel, artwork[at], "{what}, off, {place:?}");
            }
        }
    }
}

fn whole((width, height): (u32, u32)) -> Region {
    Region {
        x: 0,
        y: 0,
        width,
        height,
    }
}

/// The view's touched cells at its ppi, on page 1.
fn cells_of(view: &View) -> HashSet<(u32, u32)> {
    let raster = view.held.as_ref().unwrap().need.field.sheet;
    touched(
        &PLACES[0].map(|rect| pixels(rect, 0, view.ppi(), 2.0)),
        raster,
    )
}

/// The view's held cells that comments touch: each with whether its composite is the artwork's, and
/// whether it is kept across needs.
fn held_cells(session: &Session, window: WindowId) -> Vec<(bool, bool)> {
    let view = session.view(window).unwrap();
    let open = &session.documents[&view.document().unwrap()];
    let (cells, shown) = (cells_of(view), view.shown_inks());
    let tiles = &view.held.as_ref().unwrap().tiles;
    (tiles.iter())
        .filter(|tile| cells.contains(&(tile.key.column, tile.key.row)))
        .map(|tile| {
            let made = compose_tile(&EngineRender, &open.document, tile, (&shown, &shown));
            let made = made.unwrap_or_else(|_| panic!("the picture"));
            let composite = view.composites.get(&tile.key);
            let bare = composite.is_some_and(|composite| composite.rgba == made.rgba);
            (bare, view.composites_kept.contains(&tile.key))
        })
        .collect()
}



#[test]
fn a_page_without_comments_costs_nothing() {
    let folder = Folder::new("no-comments-no-cost");
    let file = commented_pdf(0, false);
    let review = [ReviewRow::new("Text", "n1", "Anna", "of the file")];
    folder.file("page.xfdf", &review_of(ReviewForm::Xfdf, &review, None));
    let of = |on: bool| {
        let watched = Arc::new(Watched::default());
        let mut bench = Bench::new(watched.clone(), 2);
        let points = bench.registrar.give_points(&mut bench.session);
        points.expect("View's points hold");
        bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
        bench.run("app.extension", json!({ "id": "view.comments", "on": on }));
        bench.open(&folder.file("page.pdf", &file));
        bench.session.settle(&bench.jobs);
        if on {
            let listed = bench.try_run("comments.list", json!({}));
            let listed = listed.expect("the comments are read");
            assert_eq!(listed["comments"][0]["file"], "page.xfdf");
        }
        // What a page has of comments is asked as it is reached.
        for page in [2, 1] {
            bench.run("view.page.go", json!({ "page": page }));
            bench.session.settle(&bench.jobs);
        }
        bench.run("view.zoom.set", json!({ "scale": 4.0 }));
        bench.session.settle(&bench.jobs);
        assert_eq!(bench.view().comment_layers.layers().count(), 0);
        let memory = bench.session.memory();
        (watched.calls(), memory.composites, memory.pictures)
    };
    let (calls, ..) = of(true);
    assert_eq!(calls[1..], [0, 0]);
    assert_eq!(of(true), of(false));
}

/// The comments come after the page's own picture, give way to a new need, and stand in stretched
/// until the cells' own are there; the switch asks no engine; a refused second page leaves the
/// artwork alone, and says so.
#[test]
fn the_comments_wait_for_the_page() {
    let folder = Folder::new("comments-after-the-page");
    let (mut bench, watched) = bench(&folder, &commented_pdf(0, true));
    let window = bench.window;
    let entries = watched.hold();
    entry_comes(&mut bench, &entries, "the comments are asked");
    assert!(Session::whole_held(bench.view()), "the page is shown first");
    let plain = watched.calls()[0];
    bench.run("view.zoom.set", json!({ "scale": 3.0 }));
    bench.poll_until(|_| watched.calls()[0] > plain);
    if bench.view().comment_layers.in_flight {
        watched.holds.store(false, Ordering::SeqCst);
        panic!("the comments go on beside a new need");
    }
    bench.poll_until(|_| watched.canceled.load(Ordering::SeqCst) == 1);
    watched.holds.store(false, Ordering::SeqCst);
    bench.session.settle(&bench.jobs);
    bench.run("view.zoom.fit", json!({}));
    bench.session.settle(&bench.jobs);
    let over = held_cells(&bench.session, window);
    assert!(!over.is_empty() && over.iter().all(|(bare, kept)| !bare && *kept));

    let calls = watched.calls();
    for shown in [false, true, false, true] {
        bench.run("comments.on.page", json!({ "shown": shown }));
        bench.session.settle(&bench.jobs);
        let cells = held_cells(&bench.session, window);
        assert!(cells.iter().all(|(bare, _)| *bare != shown), "{shown}");
    }
    assert_eq!(watched.calls(), calls, "the switch asks no engine");

    // The page's whole set stands in for the cells of the new ppi, whose layers are held.
    while entries.try_recv().is_ok() {}
    watched.holds.store(true, Ordering::SeqCst);
    bench.run("view.zoom.set", json!({ "scale": 5.0 }));
    entry_comes(&mut bench, &entries, "the comments are asked anew");
    let cells = held_cells(&bench.session, window);
    assert!(!cells.is_empty() && cells.iter().all(|(_, kept)| !kept));
    assert!(cells.iter().all(|(bare, _)| !bare), "no blink");

    let drawer = |bench: &Bench| bench.panel(window, "view.comments").join("\n");
    assert!(!drawer(&bench).contains("cannot be drawn"));
    watched.refuses.store(true, Ordering::SeqCst);
    watched.holds.store(false, Ordering::SeqCst);
    bench.session.settle(&bench.jobs);
    let calls = watched.calls();
    let cells = held_cells(&bench.session, window);
    assert!(cells.iter().all(|cell| *cell == (true, true)), "{cells:?}");
    let layers = bench.view().comment_layers.layers().count();
    assert_eq!(layers, 0, "the page can show none");
    let said = "The annotations of this page cannot be drawn: the data is damaged";
    assert!(drawer(&bench).contains(said), "{}", drawer(&bench));
    bench.run("view.zoom.fit", json!({}));
    bench.session.settle(&bench.jobs);
    let cells = held_cells(&bench.session, window);
    assert!(cells.iter().all(|(bare, _)| *bare), "the page has none");
    assert_eq!(watched.calls()[1..], calls[1..], "not asked again");
}

/// The layers of what the view shows are over the limit: each touched cell is asked once, and the
/// ring runs once the pass is over.
#[test]
fn a_limit_under_the_view_ends_the_pass() {
    let folder = Folder::new("comments-over-the-limit");
    let watched = Arc::new(Watched::default());
    let mut bench = Bench::new(watched.clone(), 2);
    let window = bench.window;
    (bench.registrar)
        .give_points(&mut bench.session)
        .expect("View's points hold");
    let store = TileStore::open(&folder.0.join("tiles"), 1 << 28).unwrap();
    (bench.session).set_tile_cache(TileCache::new(1 << 28, Some(store)));
    bench.session.set_rest(Duration::from_millis(20));
    bench.session.set_area(window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("page.pdf", &commented_pdf(0, true)));
    bench.session.settle(&bench.jobs);
    bench.session.set_around(Around::One);
    bench.session.set_comment_layer_bytes(1);
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    // A pass without end never comes to the ring.
    let most = bench.jobs.given() + 200;
    let jobs = |bench: &Bench| bench.jobs.given();
    let mut start = crate::hang_tests::start();
    loop {
        bench.session.poll(&bench.jobs);
        let (_, ring) = bench.session.around_readouts(window);
        if ring.is_some_and(|(calls, _)| calls > 0) || jobs(&bench) > most {
            break;
        }
        start.polled(&bench.session, "the ring runs");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(jobs(&bench) <= most, "the pass ends");
    let view = bench.view();
    let calls = watched.drawn.lock().unwrap();
    let asked: Vec<_> = (calls.iter())
        .flat_map(|(ppi, cells)| cells.iter().map(move |cell| (*ppi, *cell)))
        .collect();
    let once: HashSet<_> = asked.iter().copied().collect();
    assert_eq!(asked.len(), once.len(), "{asked:?}");
    let of_view = once.iter().filter(|(ppi, _)| *ppi == view.ppi());
    let of_view: HashSet<_> = of_view.map(|(_, cell)| *cell).collect();
    assert!(of_view.len() > 1);
    let held = view.comment_layers.cells(view.ppi());
    assert!(held.len() > 1 && of_view.is_superset(&held), "{held:?}");
}
