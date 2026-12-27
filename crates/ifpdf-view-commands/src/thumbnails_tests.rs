//! The pages in small as the session draws them.

use std::ops::RangeInclusive;

use super::*;
use crate::{Near, Pressure};

/// A document of `count` pages of the stub, Pages open, the window on `page`.
fn paged(stub: &Arc<Stub>, folder: &Folder, count: usize, page: usize) -> Bench {
    let mut bench = Bench::new(stub.clone(), 3);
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
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(1));
    }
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
                assert_eq!(ink.expect(name).color, shade, "{name}");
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
/// one at a time, with no store.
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
