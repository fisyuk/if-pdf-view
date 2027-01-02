//! The pages in small as the session draws them.

use std::ops::RangeInclusive;

use ifpdf_view_drawing::{OwnColor, WideColor};

use super::*;
use crate::{Near, Pressure};

/// A document of `count` pages of the stub, Pages open, the window on `page`.
fn paged(stub: &Arc<Stub>, folder: &Folder, count: usize, page: usize) -> Bench {
    paged_by(stub.clone(), folder, count, page)
}

/// The same, drawn by `render`.
fn paged_by(render: Arc<dyn Render>, folder: &Folder, count: usize, page: usize) -> Bench {
    let mut bench = Bench::new(render, 3);
    crate::session::tests::inks::points(&mut bench);
    bench.session.set_rest(Duration::ZERO);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("pages.pdf", &pdf(&vec![[595, 842]; count])));
    let w = bench.window;
    bench.poll_until(|s| s.view(w).is_some_and(|v| v.document().is_some()));
    if page != 1 {
        bench.run("view.page.go", json!({ "page": page }));
    }
    drawer(&mut bench, true);
    let id = bench.view().document().expect("a document");
    let read = |s: &Session| matches!(s.file_info(id), Some(crate::InfoState::Ready(_)));
    bench.poll_until(read);
    bench
}

fn drawer(bench: &mut Bench, open: bool) {
    let settings = json!({ "id": crate::PAGES, "open": open });
    bench.run("window.drawer", settings);
}

fn near(bench: &mut Bench, pages: RangeInclusive<usize>, scale: f64) {
    let near = Near {
        cells: pages.clone(),
        pages,
        scale,
    };
    bench.session.set_near(bench.window, near);
}

/// The calls for other pages than the window's `own`: their places among all, and their pages.
fn small(stub: &Stub, own: usize) -> Vec<(usize, usize)> {
    let calls = (0..stub.calls()).map(|index| (index, stub.call(index).0));
    calls.filter(|(_, page)| *page != own).collect()
}

fn pages(stub: &Stub, own: usize) -> Vec<usize> {
    small(stub, own).into_iter().map(|(_, page)| page).collect()
}

/// The same, two asked at once in the order of their numbers: their two workers call as they come.
fn pages_by_two(stub: &Stub, own: usize, two: &[usize]) -> Vec<usize> {
    let mut pages = pages(stub, own);
    for at in two {
        pages[*at..at + 2].sort_unstable();
    }
    pages
}

/// Polls, the window's own calls let go, until `count` calls for other pages came.
fn until(bench: &mut Bench, stub: &Stub, count: usize) {
    let mut start = crate::hang_tests::start();
    while small(stub, 1).len() < count {
        for index in 0..stub.calls() {
            if stub.call(index).0 == 1 {
                stub.open(index);
            }
        }
        bench.session.poll(&bench.jobs);
        if small(stub, 1).len() >= count {
            break;
        }
        start.polled(&bench.session, "the pictures are asked");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Some more polls: what is not to come would.
fn polls(bench: &mut Bench) {
    for _ in 0..30 {
        polls_once(bench);
    }
}

fn polls_once(bench: &mut Bench) {
    bench.session.poll(&bench.jobs);
    std::thread::sleep(Duration::from_millis(1));
}

/// the page's own picture first; then those in view from the middle out, two at once.
#[test]
fn the_pages_in_view_after_the_page_itself() {
    let folder = Folder::new("thumbnails-order");
    let stub = Stub::new(A4, true);
    let mut bench = paged(&stub, &folder, 40, 1);
    bench.session.set_thumbnail_calls(2);
    near(&mut bench, 3..=8, 1.0);
    polls(&mut bench);
    assert!(stub.calls() > 0, "the page's own pass is held back");
    assert_eq!(pages(&stub, 1), [0; 0], "nothing beside it");

    until(&mut bench, &stub, 2);
    polls(&mut bench);
    for (ended, asked) in [(0, 3), (1, 4), (2, 5), (3, 6)] {
        assert_eq!(small(&stub, 1).len(), asked - 1, "two at once");
        let (index, _) = small(&stub, 1)[ended];
        stub.open(index);
        until(&mut bench, &stub, asked);
        polls(&mut bench);
        assert!(bench.session.thumbnailing.running() <= 2);
    }
    assert_eq!(pages_by_two(&stub, 1, &[0]), [5, 6, 4, 7, 3, 8]);
    for (index, page) in small(&stub, 1) {
        assert_eq!(stub.max_k(index), 4, "page {page}");
        let (plain, kept) = {
            let call = &stub.calls.lock().unwrap()[index];
            (call.plain, call.kept.clone().expect("a store"))
        };
        assert!(plain, "page {page}");
        // What a drawing leaves in the call's store does not come into the document's.
        let open = &bench.session.documents[&bench.view().document().unwrap()];
        let before = open.kept.stats();
        let request = PlatesRequest {
            page,
            ppi: 20,
            region: ifpdf_view_drawing::Field::page((166, 234)).whole(),
            max_k: 4,
            kept: Some(kept.clone()),
            cancel: Cancel::new(),
            drawn: ifpdf_view_drawing::Drawn::default(),
            spots: None,
            ceiling: 4,
            rough: false,
        };
        let own = kept.stats();
        (ifpdf_view_drawing::EngineRender.plates(&open.document, &request)).expect("drawn");
        assert_ne!(kept.stats(), own, "page {page}: the store was used");
        assert_eq!(open.kept.stats(), before, "page {page}: not the document's");
    }
    bench.drain(&stub);
    assert_eq!(small(&stub, 1).len(), 6, "each once");

    drawer(&mut bench, false);
    near(&mut bench, 20..=22, 1.0);
    polls(&mut bench);
    assert_eq!(small(&stub, 1).len(), 6, "nothing with the drawer closed");
}

/// a pan stops the pictures in flight; after the rest they are asked again.
#[test]
fn a_move_stops_them_until_the_rest() {
    let folder = Folder::new("thumbnails-move");
    let stub = Stub::new(A4, true);
    let mut bench = paged(&stub, &folder, 40, 1);
    bench.session.set_thumbnail_calls(2);
    bench.run("view.zoom.set", json!({ "scale": 4 }));
    near(&mut bench, 5..=6, 1.0);
    until(&mut bench, &stub, 2);
    let flying = small(&stub, 1);
    assert!(flying.iter().all(|(index, _)| !stub.canceled(*index)));

    bench.session.set_rest(Duration::from_secs(3600));
    bench.session.pan(bench.window, 0.0, -300.0);
    bench.session.poll(&bench.jobs);
    assert!(
        flying.iter().all(|(index, _)| stub.canceled(*index)),
        "both"
    );
    bench.drain(&stub);
    polls(&mut bench);
    assert_eq!(pages_by_two(&stub, 1, &[0]), [5, 6], "none before the rest");
    let id = bench.view().document().expect("a document");
    let refused = &bench.session.documents[&id].small.refused;
    assert!(refused.is_empty(), "stopped, not refused");

    // The rest over since the last poll.
    super::a_rest_unseen_wakes(&mut bench.session, &bench.jobs, |session| {
        session.thumbnailing.running() > 0
    });
    bench.session.set_rest(Duration::ZERO);
    until(&mut bench, &stub, 4);
    assert_eq!(pages_by_two(&stub, 1, &[0, 2]), [5, 6, 5, 6]);
}

/// a picture is drawn again when it is too narrow for its place, or over twice as wide,
/// unless it would be drawn at the same resolution.
#[test]
fn drawn_again_by_its_width() {
    let folder = Folder::new("thumbnails-width");
    let stub = Stub::new(A4, false);
    let mut bench = paged(&stub, &folder, 2, 2);
    let asked = |bench: &mut Bench, size: u32, scale: f64| {
        let before = small(&stub, 2).len();
        bench.run("view.thumbnails.size", json!({ "size": size }));
        near(bench, 1..=1, scale);
        polls(bench);
        bench.drain(&stub);
        small(&stub, 2).len() - before
    };
    assert_eq!(asked(&mut bench, 96, 1.0), 1, "100 wide for 96");
    assert_eq!(asked(&mut bench, 96, 2.0), 1, "for 192");
    assert_eq!(asked(&mut bench, 60, 2.0), 0, "199 for 120");
    assert_eq!(asked(&mut bench, 48, 2.0), 1, "199 for 96, over twice");
    assert_eq!(asked(&mut bench, 202, 2.0), 1, "for 404");

    let wide = Stub::new([40_000.0, 842.0], false);
    let mut bench = paged(&wide, &folder, 2, 2);
    for size in [96, 60, 48, 96] {
        bench.run("view.thumbnails.size", json!({ "size": size }));
        near(&mut bench, 1..=1, 1.0);
        polls(&mut bench);
        assert!(small(&wide, 2).len() <= 1, "at {size}");
        bench.drain(&wide);
    }
    assert_eq!(
        small(&wide, 2).len(),
        1,
        "over twice as wide at 1 ppi: once in all"
    );
}

/// a picture is the page as the file has it, whatever the window does to its own.
#[test]
fn the_file_not_the_view() {
    use crate::session::tests::inks::{Sourced, ready, sourced_bench};
    let folder = Folder::new("thumbnails-file");
    let stub = Stub::inks();
    let render = Arc::new(Sourced {
        stub: stub.clone(),
        gate: None,
        order: None,
        values: None,
    });
    let mut bench = sourced_bench(render, None, &folder);
    let w = bench.window;
    bench.poll_until(|s| ready(s, w));
    bench.session.set_rest(Duration::ZERO);
    drawer(&mut bench, true);
    near(&mut bench, 1..=1, 2.0);
    polls(&mut bench);
    bench.drain(&stub);
    let id = bench.view().document().expect("a document");
    let image = |bench: &Bench, page: usize| {
        let small = &bench.session.documents[&id].small;
        let picture = small.at_hand.get(&page).expect("a picture");
        Arc::clone(&picture.image)
    };
    let first = image(&bench, 1);
    let asked = |stub: &Stub| {
        (0..stub.calls())
            .filter(|i| stub.call(*i).1 == first.ppi)
            .count()
    };
    assert_eq!(asked(&stub), 1);
    bench.run("ink.visible", json!({ "ink": "Cyan", "on": false }));
    let red = json!({ "ink": "Magenta", "r": 255, "g": 0, "b": 0 });
    bench.run("ink.color.rgb", red);
    bench.run("ink.kind", json!({ "ink": "White", "kind": "normal" }));
    bench.run("view.turn.clockwise", json!({}));
    polls(&mut bench);
    bench.drain(&stub);
    assert_eq!(asked(&stub), 1, "not asked anew");
    assert!(Arc::ptr_eq(&first, &image(&bench, 1)));

    let from = stub.composites();
    near(&mut bench, 1..=2, 2.0);
    polls(&mut bench);
    bench.drain(&stub);
    let second = image(&bench, 2);
    {
        let composed = stub.composed.lock().unwrap();
        assert!(composed.len() > from);
        for call in &composed[from..] {
            for name in ["Cyan", "Magenta", "Yellow", "Black", "White"] {
                let ink = call.shown.inks.iter().find(|ink| ink.name == name);
                let shade = (name == "White").then_some([232; 3]);
                assert_eq!(ink.expect(name).color.map(WideColor::srgb), shade, "{name}");
            }
        }
    }
    // The stub's square of the fifth plate, White: the fourth is Black.
    let at = (56 * second.region.width + 28) as usize * 4;
    assert_eq!(
        second.rgba[at..at + 3],
        [232; 3],
        "White's shade, no ink beneath"
    );

    let stub = Stub::inks();
    let mut bench = crate::session::tests::inks::opened(&stub, &folder);
    crate::session::tests::inks::points(&mut bench);
    let layers = folder.file("layers.pdf", &ifpdf_view_document::testing::layers_pdf());
    bench.open(&layers);
    bench.session.set_rest(Duration::ZERO);
    let w = bench.window;
    bench.poll_until(|s| matches!(s.layers_of(w), Some(Ok(l)) if !l.items.is_empty()));
    let id = {
        let layers = bench.session.layers_of(w).unwrap().unwrap();
        let named = |name: &str| (layers.items.iter()).find(|l| l.name.as_deref() == Some(name));
        let [number, generation] = named("Artwork").expect("the layer").id;
        format!("{number} {generation}")
    };
    bench.run("layer.visible", json!({ "layer": id, "on": false }));
    bench.drain(&stub);
    let last = stub.calls.lock().unwrap().last().map(|call| call.plain);
    assert_eq!(last, Some(false), "the window without the layer");
    let from = stub.calls();
    drawer(&mut bench, true);
    near(&mut bench, 1..=1, 1.0);
    polls(&mut bench);
    bench.drain(&stub);
    let calls = stub.calls.lock().unwrap();
    assert!(calls.len() > from && calls[from..].iter().all(|call| call.plain));
}




#[test]
fn an_opacity_of_the_file_in_both_modes() {
    use crate::session::tests::inks::{Sourced, ready, sourced_bench};
    use ifpdf_view_document::{Applied, FileKind, testing::sourced_values};
    let folder = Folder::new("thumbnails-opacity");
    let stub = Stub::inks();
    let mut values = sourced_values();
    let white = values.inks.get_mut("White").expect("White");
    white.kind = Applied::Applied((FileKind::Opaque, 77));
    let render = Arc::new(Sourced {
        stub: stub.clone(),
        gate: None,
        order: None,
        values: Some(values),
    });
    let mut bench = sourced_bench(render, None, &folder);
    let w = bench.window;
    bench.poll_until(|s| ready(s, w));
    bench.session.set_rest(Duration::ZERO);
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    let id = bench.view().document().expect("a document");
    let pictures = |bench: &Bench| {
        let small = &bench.session.documents[&id].small;
        [1, 2].map(|page| Arc::clone(&small.at_hand.get(&page).expect("a picture").image))
    };
    // The stub's value of a pixel is by its place alone, so White's square stands at the same
    // pixels in both; within it, no edge.
    let square = |image: &ViewImage| {
        let region = image.region;
        let at = |x: u32, y: u32| ((y - region.y) * region.width + x - region.x) as usize * 4;
        let places = (52..68).flat_map(|y| (20..36).map(move |x| (x, y)));
        let pixels = places.map(|(x, y)| at(x, y));
        pixels.map(|at| image.rgba[at..at + 3].to_vec()).collect()
    };
    let as_on_the_page = |bench: &Bench| {
        let small: Vec<Vec<u8>> = square(&pictures(bench)[1]);
        let page = square(bench.view().shown().expect("the page"));
        assert!(small == page, "{:?}, the page {:?}", small[0], page[0]);
        small
    };

    drawer(&mut bench, true);
    near(&mut bench, 1..=2, 2.0);
    polls(&mut bench);
    bench.drain(&stub);
    let simulated = as_on_the_page(&bench);
    let mut last = pictures(&bench);
    let mut seen = vec![simulated.clone()];
    for mode in ["simple", "simulation"] {
        let from = stub.calls();
        bench.run("app.overlay", json!({ "mode": mode }));
        let still = pictures(&bench);
        assert!((still.iter().zip(&last)).all(|(a, b)| Arc::ptr_eq(a, b)));
        polls(&mut bench);
        bench.drain(&stub);
        polls(&mut bench);
        let mut asked: Vec<usize> = (from..stub.calls()).map(|i| stub.call(i).0).collect();
        asked.sort_unstable();
        assert_eq!(
            asked,
            [1, 2],
            "{mode}: each once, the page's own plates kept"
        );
        seen.push(as_on_the_page(&bench));
        last = pictures(&bench);
    }
    assert_eq!(seen[2], simulated, "there and back");
    // In Simple 30 % hides nothing; mixed as light the artwork is lighter, but not the White alone.
    let inks = bench.view().inks();
    let alone = (inks.shade_drawn("White", ifpdf_view_drawing::Overlay::Simulation)).expect("near");
    for (bare, mixed) in seen[1].iter().zip(&simulated) {
        for channel in 0..3 {
            assert!(bare[channel] < mixed[channel] && mixed[channel] < alone[channel]);
        }
    }
}

/// the pictures' bound; a refused page is asked once; under pressure those in view alone,
/// one at a time, with no store, and a page refused so is asked once more when it is over.
#[test]
fn what_is_kept_and_what_is_refused() {
    let folder = Folder::new("thumbnails-kept");
    let stub = Stub::new(A4, false);
    let mut bench = paged(&stub, &folder, 41, 41);
    near(&mut bench, 1..=2, 1.0);
    bench.drain(&stub);
    let id = bench.view().document().expect("a document");
    let kept = |bench: &Bench| {
        let small = &bench.session.documents[&id].small;
        let pages: Vec<usize> = small.at_hand.keys().copied().collect();
        (pages, small.bytes())
    };
    let most = kept(&bench).1 * 3;
    bench.session.thumbnailing.bytes = most;
    for first in (1..=37).step_by(4) {
        near(&mut bench, first..=first + 3, 1.0);
        polls(&mut bench);
        bench.drain(&stub);
        let (pages, bytes) = kept(&bench);
        assert!(bytes <= most, "{bytes} of {most}");
        assert!(
            (first..=first + 3).all(|page| pages.contains(&page)),
            "{first}: {pages:?}"
        );
    }
    let count = |page: usize| {
        pages(&stub, 41)
            .into_iter()
            .filter(|one| *one == page)
            .count()
    };
    assert_eq!(count(1), 1);
    near(&mut bench, 1..=2, 1.0);
    polls(&mut bench);
    bench.drain(&stub);
    assert_eq!(count(1), 2, "asked again on return");

    stub.mode.store(6, Ordering::SeqCst);
    near(&mut bench, 20..=20, 1.0);
    let before = count(20);
    polls(&mut bench);
    assert!(count(20) <= before + 1);
    bench.drain(&stub);
    stub.mode.store(0, Ordering::SeqCst);
    polls(&mut bench);
    assert_eq!(count(20), before + 1, "a refused page once");

    near(&mut bench, 1..=2, 1.0);
    polls(&mut bench);
    bench.drain(&stub);
    bench.session.on_pressure(Pressure::Warning);
    bench.session.poll(&bench.jobs);
    assert_eq!(kept(&bench).0, [1, 2], "those in view alone");
    let from = small(&stub, 41).len();
    near(&mut bench, 9..=12, 1.0);
    let mut start = crate::hang_tests::start();
    while kept(&bench).0 != [9, 10, 11, 12] {
        bench.session.poll(&bench.jobs);
        assert!(bench.session.thumbnailing.running() <= 1, "one at a time");
        if kept(&bench).0 == [9, 10, 11, 12] {
            break;
        }
        start.polled(&bench.session, "the pictures come");
    }
    for (index, page) in small(&stub, 41).into_iter().skip(from) {
        assert!(
            stub.calls.lock().unwrap()[index].kept.is_none(),
            "page {page}"
        );
    }

    stub.mode.store(6, Ordering::SeqCst);
    near(&mut bench, 30..=30, 1.0);
    let before = count(30);
    let turns = [
        (Pressure::Warning, 1, "once under pressure"),
        (Pressure::Critical, 1, "the pressure lasts"),
        (Pressure::Normal, 2, "once more without it"),
        (Pressure::Warning, 2, "no more after that"),
        (Pressure::Normal, 2, "nor then"),
    ];
    for (pressure, asked, what) in turns {
        bench.session.on_pressure(pressure);
        for _ in 0..3 {
            polls(&mut bench);
            bench.drain(&stub);
        }
        assert_eq!(count(30), before + asked, "{what}");
    }
}

/// A page of more than 4 MiB at 1 ppi stays white, its sides within theirs.
#[test]
fn a_page_too_large_in_small_is_not_drawn() {
    let folder = Folder::new("thumbnails-large");
    // 1024 pixels at 1 ppi, 4 MiB the square.
    let side = 1024.0 * 72.0;
    for (across, asked) in [(side, 1), (side + 72.0, 0)] {
        let stub = Stub::new([across, side], false);
        let mut bench = paged(&stub, &folder, 2, 2);
        near(&mut bench, 1..=1, 1.0);
        polls(&mut bench);
        bench.drain(&stub);
        assert_eq!(small(&stub, 2).len(), asked, "{across} pt across");
    }
}

/// More in view than the bound holds: as many as fit, those in flight counted, and the rest once
/// others have gone from view.
#[test]
fn no_more_in_view_than_the_bound() {
    let folder = Folder::new("thumbnails-bound");
    let stub = Stub::new(A4, false);
    let mut bench = paged(&stub, &folder, 40, 40);
    bench.session.set_thumbnail_calls(8);
    // An upright page and one across, as every two pages of the stub.
    near(&mut bench, 1..=2, 1.0);
    polls(&mut bench);
    bench.drain(&stub);
    let id = bench.view().document().expect("a document");
    let kept = |bench: &Bench| {
        let small = &bench.session.documents[&id].small;
        let pages: Vec<usize> = small.at_hand.keys().copied().collect();
        (pages, small.bytes())
    };
    let most = kept(&bench).1 * 2;
    bench.session.thumbnailing.bytes = most;
    for (pages, held) in [(11..=16, [12, 13, 14, 15]), (15..=18, [15, 16, 17, 18])] {
        near(&mut bench, pages, 1.0);
        for _ in 0..3 {
            polls(&mut bench);
            bench.drain(&stub);
            assert_eq!(kept(&bench), (held.to_vec(), most));
        }
    }
    assert_eq!(small(&stub, 40).len(), 2 + 4 + 3, "each once");
}

/// The pressure rises with two in flight: both are stopped, for they hold the store; then one at a
/// time, without it.
#[test]
fn pressure_stops_those_in_flight() {
    let folder = Folder::new("thumbnails-pressure");
    let stub = Stub::new(A4, true);
    let mut bench = paged(&stub, &folder, 40, 1);
    bench.session.set_thumbnail_calls(2);
    near(&mut bench, 5..=6, 1.0);
    until(&mut bench, &stub, 2);
    let flying = small(&stub, 1);
    assert!(flying.iter().all(|(index, _)| !stub.canceled(*index)));
    bench.session.on_pressure(Pressure::Warning);
    assert!(
        flying.iter().all(|(index, _)| stub.canceled(*index)),
        "both"
    );
    for (index, _) in flying {
        stub.open(index);
    }
    until(&mut bench, &stub, 3);
    polls(&mut bench);
    assert_eq!(small(&stub, 1).len(), 3, "one at a time");
    bench.drain(&stub);
    assert_eq!(pages_by_two(&stub, 1, &[0]), [5, 6, 5, 6]);
    for (index, page) in small(&stub, 1).into_iter().skip(2) {
        let kept = stub.calls.lock().unwrap()[index].kept.is_some();
        assert!(!kept, "page {page}");
    }
}

/// The stub of a very long document: it counts the pages after the first [`AT_ONCE`] whose size is
/// asked, on the thread that made it while the gate is shut, and on a job's, which waits there.
struct Long {
    stub: Arc<Stub>,
    maker: std::thread::ThreadId,
    open: (Mutex<bool>, std::sync::Condvar),
    /// Asked on the maker's thread before the gate opened, and by a job.
    asked: AtomicUsize,
    read: AtomicUsize,
}

impl Long {
    fn new() -> Arc<Long> {
        Arc::new(Long {
            stub: Stub::new(A4, false),
            maker: std::thread::current().id(),
            open: Default::default(),
            asked: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        })
    }

    fn open(&self) {
        *self.open.0.lock().unwrap() = true;
        self.open.1.notify_all();
    }
}

impl Render for Long {
    fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.stub.plates(d, r)
    }

    fn composite(
        &self,
        d: &Document,
        t: &Tile,
        s: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.stub.composite(d, t, s)
    }

    fn tints(&self, d: &Document, e: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.stub.tints(d, e)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        self.stub.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.stub.to_lab(color)
    }

    fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        if page > crate::session::thumbnails::AT_ONCE {
            let mut open = self.open.0.lock().unwrap();
            if std::thread::current().id() == self.maker {
                self.asked.fetch_add(usize::from(!*open), Ordering::SeqCst);
            } else {
                while !*open {
                    open = self.open.1.wait(open).unwrap();
                }
                self.read.fetch_add(1, Ordering::SeqCst);
            }
        }
        self.stub.size(d, page)
    }

    fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.stub.raster(d, page, ppi)
    }

    fn boxes(&self, d: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        self.stub.boxes(d, page)
    }
}

/// The pages at hand of the document in the window.
fn at_hand(bench: &Bench) -> Vec<(usize, Arc<ViewImage>)> {
    let id = bench.view().document().expect("a document");
    let small = &bench.session.documents[&id].small;
    let pictures = small.at_hand.iter();
    pictures
        .map(|(page, one)| (*page, Arc::clone(&one.image)))
        .collect()
}

/// Polls until the pages at hand are these.
fn come(bench: &mut Bench, stub: &Stub, pages: &[usize]) {
    let start = crate::hang_tests::start();
    while !at_hand(bench).iter().map(|(page, _)| page).eq(pages) {
        stub.open_all();
        bench.session.poll(&bench.jobs);
        start.check("the pictures come");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// the grid of a very long document stands, with a shape for every page, before a job has
/// read the shapes after the first ones; their pictures wait for it, those of the first pages do
/// not; the true shapes come once.
#[test]
fn a_long_document_s_drawer_stands_before_its_shapes() {
    let folder = Folder::new("thumbnails-long");
    let long = Long::new();
    let mut bench = paged_by(long.clone(), &folder, 5000, 1);
    let shapes = |bench: &Bench| {
        let shown = bench.session.thumbnails(bench.window);
        shown.expect("the content").shapes
    };
    let taken = shapes(&bench);
    assert_eq!(taken.0.len(), 5000);
    near(&mut bench, 2..=3, 1.0);
    come(&mut bench, &long.stub, &[2, 3]);
    near(&mut bench, 4500..=4500, 1.0);
    polls(&mut bench);
    assert_eq!(at_hand(&bench).len(), 2, "by a shape taken for granted");
    assert!(Arc::ptr_eq(&shapes(&bench), &taken));
    let asked = long.asked.load(Ordering::SeqCst);
    assert_eq!(asked, 0, "read on the interface thread");

    long.open();
    come(&mut bench, &long.stub, &[2, 3, 4500]);
    let true_ones = shapes(&bench);
    let sizes = (1..=5000).map(|page| long.stub.page_size(page));
    assert!(sizes.eq(true_ones.0.iter().copied()));
    polls(&mut bench);
    assert!(Arc::ptr_eq(&shapes(&bench), &true_ones), "once");
    assert_eq!(long.read.load(Ordering::SeqCst), 5000 - 4096);
}

/// the reading of the shapes of a document closed since ends at its next look at the stop.
#[test]
fn a_closed_document_reads_no_more_shapes() {
    let folder = Folder::new("thumbnails-long-closed");
    let long = Long::new();
    let mut bench = paged_by(long.clone(), &folder, 1, 1);
    bench.session.thumbnailing.chunk = 100;
    let first = bench.view().document();
    bench.open(&folder.file("long.pdf", &pdf(&vec![[595, 842]; 5000])));
    let w = bench.window;
    bench.poll_until(|s| s.view(w).is_some_and(|v| v.document() != first));
    polls(&mut bench);
    assert!(bench.session.busy(), "the reading");

    bench.open(&folder.file("short.pdf", &pdf(&[[595, 842]])));
    let long_one = bench.view().document();
    bench.poll_until(|s| s.view(w).is_some_and(|v| v.document() != long_one));
    long.open();
    bench.drain(&long.stub);
    let read = long.read.load(Ordering::SeqCst);
    assert!(read <= 100, "{read} pages read after the closing");
}

/// the pictures wait for the file information as long as the patience, no longer, and the
/// session wakes for its end; what the information says of the inks draws them again once where one
/// is not Normal, and only there.
#[test]
fn pictures_come_before_the_facts() {
    use crate::session::tests::inks::{Latch, Sourced, sourced_bench};
    use ifpdf_view_document::{FileValues, testing::sourced_values};
    let mut technical = sourced_values();
    technical.inks.retain(|name, _| name == "Die cut");
    assert_eq!(technical.inks.len(), 1);
    for (values, again) in [(FileValues::default(), 0), (technical, 2)] {
        let folder = Folder::new("thumbnails-early");
        let (stub, gate) = (Stub::inks(), Arc::new(Latch::default()));
        let render = Arc::new(Sourced {
            stub: stub.clone(),
            gate: Some(gate.clone()),
            order: None,
            values: Some(values),
        });
        let mut bench = sourced_bench(render, None, &folder);
        bench.session.set_rest(Duration::ZERO);
        let hour = Duration::from_secs(3600);
        bench.session.thumbnailing.patience = hour;
        drawer(&mut bench, true);
        near(&mut bench, 1..=2, 2.0);
        let rounds = |bench: &mut Bench| {
            for _ in 0..30 {
                stub.open_all();
                polls_once(bench);
            }
        };
        rounds(&mut bench);
        assert_eq!(at_hand(&bench).len(), 0, "before the end of the patience");
        let id = bench.view().document().expect("a document");
        let ends = bench.session.documents[&id].came + hour;
        let wake = bench.session.thumbnails_wake(std::time::Instant::now());
        assert_eq!(wake, Some(ends));
        // The patience over since the last poll.
        let over = std::time::Instant::now();
        bench.session.thumbnailing.patience = over - (ends - hour);
        assert_eq!(bench.session.wake_at(), Some(over));

        bench.session.thumbnailing.patience = Duration::ZERO;
        come(&mut bench, &stub, &[1, 2]);
        rounds(&mut bench);
        let early = at_hand(&bench);
        let small = |(page, ppi, ..): (usize, u32, _)| {
            (early.iter()).any(|(of, image)| (*of, image.ppi) == (page, ppi))
        };
        let asked = || (0..stub.calls()).filter(|i| small(stub.call(*i))).count();
        assert_eq!(asked(), 2, "each once");
        gate.open();
        bench.drain(&stub);
        rounds(&mut bench);
        assert_eq!(asked(), 2 + again, "after the facts");
        let same = |((_, a), (_, b)): (&(usize, _), &(usize, _))| Arc::ptr_eq(a, b);
        let kept = early
            .iter()
            .zip(&at_hand(&bench))
            .filter(|two| same(*two))
            .count();
        assert_eq!(kept, 2 - again);
    }
}

/// The window's stack but for the picture `image`, and whether that lies at its bottom.
fn under(bench: &Bench, image: &Arc<ViewImage>) -> (Vec<Arc<ViewImage>>, bool) {
    let stack = bench.session.pictures(bench.window);
    let lies = stack.first().is_some_and(|first| Arc::ptr_eq(first, image));
    let rest = (stack.into_iter())
        .filter(|picture| !Arc::ptr_eq(picture, image))
        .collect();
    (rest, lies)
}

/// from a turn to a page on its thumbnail lies in the window until the page's ground comes,
/// under the tiles that have come; it is no picture of the view's, asks for nothing and the log does
/// not count it, though it has the view's ppi and full k.
#[test]
fn a_page_turned_to_shows_its_thumbnail_first() {
    use crate::milestones::{Inputs, Milestones, Rule, Tracker};
    let folder = Folder::new("thumbnails-bridge");
    let mut asked = Vec::new();
    for with_drawer in [false, true] {
        let stub = Stub::new(A4, true);
        let mut bench = paged(&stub, &folder, 3, 1);
        let w = bench.window;
        if with_drawer {
            near(&mut bench, 1..=3, 2.0);
            come(&mut bench, &stub, &[1, 2, 3]);
        } else {
            drawer(&mut bench, false);
        }
        bench.run("view.zoom.set", json!({ "scale": 8 }));
        bench.drain(&stub);

        let from = stub.calls();
        bench.run("view.page.go", json!({ "page": 2 }));
        if !with_drawer {
            assert!(bench.session.pictures(w).is_empty(), "paper");
        }
        bench.poll_until(|_| stub.calls() > from);
        let small = at_hand(&bench);
        let image = small.get(1).map(|(_, image)| image);
        if let Some(image) = image {
            let (rest, lies) = under(&bench, image);
            assert!(lies && rest.is_empty(), "the thumbnail alone");
            assert!(bench.view().whole_page_image().is_none());
            assert!(bench.session.covered(w), "no paper");
        }
        stub.open(from);
        bench.poll_until(|s| s.pictures(w).iter().any(|one| one.ppi == 576));
        if let Some(image) = image {
            let (rest, lies) = under(&bench, image);
            assert!(lies && !rest.is_empty(), "under the tiles");
        }
        bench.drain(&stub);
        if let Some(image) = image {
            let ground = bench.view().ground.image.as_ref().expect("the ground");
            assert!(!Arc::ptr_eq(ground, image));
            assert!(under(&bench, ground).1, "the ground at the bottom");
            let (rest, _) = under(&bench, image);
            assert_eq!(rest.len(), bench.session.pictures(w).len(), "gone");
        }
        let mut calls: Vec<_> = (from..stub.calls())
            .map(|index| {
                let (page, ppi, region) = stub.call(index);
                let sides = (region.x, region.y, region.width, region.height);
                (page, ppi, sides, stub.max_k(index))
            })
            .collect();
        calls.sort_unstable();
        asked.push(calls);

        let Some((_, last)) = small.get(2) else {
            continue;
        };
        // A window smaller than the thumbnail, at the thumbnail's own ppi.
        bench.session.set_area(w, 100.0, 100.0, 1.0);
        let scale = f64::from(last.ppi) / 72.0;
        bench.session.set_zoom(w, Zoom::Scale(scale), None);
        bench.drain(&stub);
        let mut tracker = Tracker::new(&bench.session, w, Rule::Drawn);
        bench.run("view.page.go", json!({ "page": 3 }));
        assert_eq!((bench.view().ppi(), last.k()), (last.ppi, 4));
        let (rest, lies) = under(&bench, last);
        assert!(lies && rest.is_empty(), "the thumbnail alone");
        let field = ifpdf_view_drawing::Field::page(last.raster);
        let visible = bench.view().visible(&field, last.ppi);
        let inputs = Inputs {
            raster: last.raster,
            visible: visible.expect("a part of the page"),
            full_k: Some(4),
        };
        tracker.update(&bench.session, w, 1.0, Some(inputs));
        assert_eq!(tracker.milestones(), &Milestones::default());
        bench.drain(&stub);
    }
    assert!(!asked[0].is_empty());
    assert_eq!(asked[0], asked[1], "the same calls with the drawer");
}

/// a page turned to is paper where the window shows another state than its thumbnail has;
/// untouched, its thumbnail stands, whatever kinds the file gives its inks and before its information
/// comes too.
#[test]
fn no_thumbnail_of_another_state_stands_for_a_page() {
    use crate::session::tests::inks::{Latch, Sourced, ready, sourced_bench};
    let folder = Folder::new("thumbnails-state");
    // Both pages in small, begun before the file information where `held`, which waits then; the
    // drawer closed, so that none is drawn anew.
    let bench_of = |held: bool| {
        let (stub, gate) = (Stub::inks(), Arc::new(Latch::default()));
        let render = Arc::new(Sourced {
            stub: stub.clone(),
            gate: held.then(|| gate.clone()),
            order: None,
            values: None,
        });
        let mut bench = sourced_bench(render, None, &folder);
        let w = bench.window;
        bench.session.set_rest(Duration::ZERO);
        if held {
            bench.session.thumbnailing.patience = Duration::ZERO;
        } else {
            bench.poll_until(|s| ready(s, w));
        }
        drawer(&mut bench, true);
        near(&mut bench, 1..=2, 2.0);
        come(&mut bench, &stub, &[1, 2]);
        drawer(&mut bench, false);
        (bench, stub, gate)
    };
    let stands = |bench: &mut Bench| {
        bench.run("view.page.go", json!({ "page": 2 }));
        let (_, second) = at_hand(bench).remove(1);
        let (rest, lies) = under(bench, &second);
        assert!(rest.is_empty(), "no other picture");
        lies
    };
    type Change = fn(&mut Bench);
    let changes: [(&str, Change); 6] = [
        ("an ink hidden", |bench| {
            bench.run("ink.visible", json!({ "ink": "Cyan", "on": false }));
        }),
        ("the substrate", |bench| {
            let color = json!({ "r": 200, "g": 180, "b": 150 });
            bench.run("substrate.color.rgb", color);
        }),
        ("the back side", |bench| bench.run("view.back", json!({}))),
        ("the layers", |bench| {
            let view = bench.session.views.get_mut(&bench.window);
            view.expect("a view").layers.choice = ifpdf_view_drawing::LayerChoice::Absent;
        }),
        ("Wireframe", |bench| {
            bench.run("view.wireframe", json!({ "on": true }));
        }),
        ("a repeat", |bench| {
            bench.run("repeat.on", json!({ "on": true }));
        }),
    ];
    for (name, change) in changes {
        let (mut bench, stub, _) = bench_of(false);
        change(&mut bench);
        bench.drain(&stub);
        assert!(!stands(&mut bench), "{name}");
        bench.drain(&stub);
    }

    let (mut bench, stub, _) = bench_of(false);
    assert!(stands(&mut bench), "the file as it is, a spot not Normal");
    bench.drain(&stub);

    let (mut bench, _, gate) = bench_of(true);
    assert!(stands(&mut bench), "the information still to come");
    gate.open();
    let w = bench.window;
    bench.poll_until(|s| ready(s, w));

    let (mut bench, stub, gate) = bench_of(true);
    bench.run("ink.visible", json!({ "ink": "Cyan", "on": false }));
    assert!(!stands(&mut bench), "an ink hidden, no ink listed yet");
    gate.open();
    bench.drain(&stub);

    let (mut bench, stub, gate) = bench_of(true);
    gate.open();
    let w = bench.window;
    bench.poll_until(|s| ready(s, w));
    assert!(!stands(&mut bench), "begun before a spot was known");
    bench.drain(&stub);
}
