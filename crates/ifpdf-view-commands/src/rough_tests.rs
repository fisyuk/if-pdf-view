//! The rough first picture on the stub engine, whose
//! rough plates miss the squares: what is asked rough and what follows it, what a view left
//! before the exact picture asks on return, what the disk gets, and what the tools read.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ifpdf_view_drawing::work::STRIPS;
use ifpdf_view_drawing::{
    Plate, ROUGH_K, Region, StoredLevel, TILE_CACHE_BYTES, TILE_SIDE, TileCache, TileStore,
    ViewImage, tile_cells,
};
use ifpdf_view_extension as wire;
use serde_json::json;

use super::inks::points;
use super::modes::points_with_shop;
use super::over::pick;
use super::{A4, Bench, Folder, Stub, to_corner};
use crate::milestones::{Inputs, Rule, Tracker};
use crate::view::contains;
use crate::{COVERAGE, FLEXO, Live, MISREGISTRATION, Origin};

/// The modes with the k of their exact picture.
const MODES: [(&str, u8); 2] = [("off", 1), ("2x2", 2)];

/// A view of the ink document's first page over a disk store, drawn, its calls held by gates; a
/// stopped call is canceled. `rough`: first pictures are asked rough.
fn bench(folder: &Folder, mode: &str, rough: bool) -> (Bench, Arc<Stub>, TileStore) {
    let stub = Stub::known(Stub {
        numbered: false,
        ..Arc::into_inner(Stub::new(A4, true)).unwrap()
    });
    stub.mode.store(5, Ordering::SeqCst);
    let mut bench = Bench::new(stub.clone(), 2);
    points_with_shop(&mut bench);
    let store = TileStore::open(&folder.0.join("tiles"), 1 << 30).expect("the store opens");
    let cache = TileCache::new(TILE_CACHE_BYTES, Some(store.clone()));
    // A second bench over the same folder is to find the tiles.
    bench.run("app.cache.free.disk", json!({ "on": false }));
    bench.session.set_tile_cache(cache);
    bench.session.set_ground(false);
    bench.session.set_rough(rough);
    bench.session.set_area(bench.window, 400.0, 300.0, 1.0);
    bench.run("view.smoothing.set", json!({ "mode": mode }));
    let pdf = ifpdf_view_document::testing::inks_pdf();
    bench.open(&folder.file("inks.pdf", &pdf));
    bench.drain(&stub);
    (bench, stub, store)
}

/// Zooms to `scale` at the page's top left corner, where the squares are.
fn zoom(bench: &mut Bench, scale: f64) {
    bench.run("view.zoom.set", json!({ "scale": scale }));
    to_corner(&mut bench.session, bench.window, [false, false]);
}

/// The calls from `from`: ppi, `max_k`, whether rough.
fn asked(stub: &Stub, from: usize) -> Vec<(u32, u8, bool)> {
    let of = |index| (stub.call(index).1, stub.max_k(index), stub.rough(index));
    (from..stub.calls()).map(of).collect()
}

/// Lets the rough calls from `from` go until the rough picture is shown and an exact call waits.
fn exact_waits(bench: &mut Bench, stub: &Stub, from: usize) {
    let window = bench.window;
    bench.poll_until(|session| {
        let calls = from..stub.calls();
        let (rough, exact): (Vec<_>, Vec<_>) = calls.partition(|index| stub.rough(*index));
        rough.into_iter().for_each(|index| stub.open(index));
        let shown = session.view(window).unwrap().shown_k();
        exact.iter().any(|index| stub.shut(*index)) && shown == ROUGH_K
    });
}

/// Whether the window's pictures take tiles of the quick pass under the held one.
fn layered(bench: &Bench) -> bool {
    let view = bench.view();
    let held = view.held.as_ref().expect("held");
    view.under(held).is_some()
}

/// The held tiles' k and plates by cell.
fn held(bench: &Bench) -> BTreeMap<(u32, u32), (u8, Vec<Plate>)> {
    let tiles = bench.view().held_tiles().iter();
    tiles
        .map(|tile| {
            let cell = (tile.key.column, tile.key.row);
            (cell, (tile.key.k, tile.plates.clone()))
        })
        .collect()
}

/// the first picture of a zoom and of a pan is asked rough, the exact one after it,
/// at k 1 too with smoothing Off, and what the window then holds and shows is what it holds with
/// no rough call. The rough picture counts for `first` and `screen`, the exact one for `sharp`.
#[test]
fn the_exact_picture_follows_the_rough_one() {
    for (mode, k) in MODES {
        let folders = ["rough", "plain"].map(|name| Folder::new(&format!("103-1-{mode}-{name}")));
        let (mut rough, stub, _) = bench(&folders[0], mode, true);
        let (mut plain, exact, _) = bench(&folders[1], mode, false);
        let window = rough.window;
        let steps: [fn(&mut Bench); 2] = [
            |bench| zoom(bench, 8.0),
            |bench| bench.run("view.pan", json!({ "dx": -900.0 })),
        ];
        for step in steps {
            let from = stub.calls();
            let mut tracker = Tracker::new(&rough.session, window, Rule::Drawn);
            let mut track = |bench: &Bench, now: f64| {
                let view = bench.view();
                let need = &view.held.as_ref().expect("held").need;
                let inputs = Inputs {
                    raster: need.field.raster,
                    visible: view.visible(&need.field, view.ppi()).expect("seen"),
                    full_k: Some(k),
                };
                tracker.update(&bench.session, window, now, Some(inputs));
                tracker.milestones().clone()
            };
            step(&mut rough);
            exact_waits(&mut rough, &stub, from);
            let reached = track(&rough, 1.0);
            assert_eq!(
                (
                    reached.first,
                    reached.screen,
                    reached.k_screen,
                    reached.sharp
                ),
                (Some(1.0), Some(1.0), Some(ROUGH_K), None),
                "{mode}: the rough picture"
            );
            rough.drain(&stub);
            let reached = track(&rough, 2.0);
            assert_eq!(
                (reached.sharp, reached.k_sharp),
                (Some(2.0), Some(k)),
                "{mode}"
            );
            step(&mut plain);
            plain.drain(&exact);

            let ppi = rough.view().ppi();
            let calls = asked(&stub, from);
            assert_eq!(calls[0], (ppi, 1, true), "{mode}: {calls:?}");
            let after: Vec<_> = calls.iter().skip_while(|call| call.2).collect();
            assert!(!after.is_empty(), "{mode}: {calls:?}");
            assert!(
                after.iter().all(|call| **call == (ppi, k, false)),
                "{mode}: {calls:?}"
            );
            assert_eq!(held(&rough), held(&plain), "{mode}: the same exact tiles");
            assert!(
                rough.view().shown() == plain.view().shown(),
                "{mode}: the same picture"
            );
            assert_eq!(rough.view().shown_k(), k, "{mode}");
        }
        assert!(
            asked(&exact, 0).iter().all(|call| !call.2),
            "{mode}: none asked rough"
        );
    }
}

/// With every cell of the page in view a call's window is the page, where a rough one leaves
/// nothing out: none is asked, and what goes by k 1 (smoothing Off, Simulate Flexo) is drawn once.
#[test]
fn a_whole_page_in_view_is_drawn_once() {
    for (mode, k) in MODES {
        let folder = Folder::new(&format!("103-21-{mode}"));
        let (mut bench, stub, _) = bench(&folder, mode, true);
        let from = stub.calls();
        bench.run("view.zoom.set", json!({ "scale": 0.3 }));
        bench.drain(&stub);
        let ppi = bench.view().ppi();
        let passes: Vec<_> = (1..=k).map(|k| (ppi, k, false)).collect();
        assert_eq!(asked(&stub, from), passes, "{mode}");
        SIMULATIONS[0].1(&mut bench);
        bench.drain(&stub);
        let from = stub.calls();
        bench.run("view.zoom.set", json!({ "scale": 0.25 }));
        bench.drain(&stub);
        let ppi = bench.view().ppi();
        assert_eq!(asked(&stub, from), [(ppi, 1, false)], "{mode}: with Flexo");
    }
}

/// A slow drag over the exact pass, its call shut: a step that uncovers a cell with no tile has a
/// rough picture of it while the exact call still waits, and drops that call once; a step over the
/// cells there drops nothing and asks nothing.
#[test]
fn a_drag_over_the_exact_pass_shows_new_cells_rough() {
    for (mode, k) in MODES {
        let folder = Folder::new(&format!("103-19-{mode}"));
        let (mut bench, stub, _) = bench(&folder, mode, true);
        let window = bench.window;
        let last_exact = |stub: &Stub| {
            let mut calls = (0..stub.calls()).rev();
            calls.find(|index| !stub.rough(*index)).expect("exact")
        };
        let from = stub.calls();
        zoom(&mut bench, 8.0);
        exact_waits(&mut bench, &stub, from);
        let mut uncovered = 0;
        for step in 0..20 {
            let at = format!("{mode}, step {step}");
            let (from, exact) = (stub.calls(), last_exact(&stub));
            let view = bench.view();
            let held = view.held.as_ref().expect("held");
            let tiles = held
                .tiles
                .iter()
                .chain(&view.under(held).expect("under").tiles);
            let there: HashSet<(u32, u32)> =
                tiles.map(|tile| (tile.key.column, tile.key.row)).collect();
            let mut tracker = Tracker::new(&bench.session, window, Rule::Pan);
            bench.run("view.pan", json!({ "dx": -32.0 }));
            let need = bench.view().held.as_ref().expect("held").need.clone();
            let visible = bench.view().visible(&need.field, need.ppi).expect("seen");
            if need
                .cells_of(visible)
                .iter()
                .all(|cell| there.contains(cell))
            {
                for _ in 0..5 {
                    bench.session.poll(&bench.jobs);
                }
                assert_eq!(stub.calls(), from, "{at}: nothing asked");
                assert!(!stub.canceled(exact), "{at}: the exact call goes on");
                continue;
            }
            uncovered += 1;
            exact_waits(&mut bench, &stub, from);
            assert!(stub.canceled(exact), "{at}: its call gives way");
            // Its worker is free again, as the engine's is after a cancel.
            stub.open(exact);
            let calls = asked(&stub, from);
            assert_eq!(
                calls.iter().filter(|call| !call.2).count(),
                1,
                "{at}: {calls:?}"
            );
            let inputs = Inputs {
                raster: need.field.raster,
                visible,
                full_k: Some(k),
            };
            tracker.update(&bench.session, window, 1.0, Some(inputs));
            let reached = tracker.milestones();
            assert_eq!(
                (reached.k_screen, reached.sharp),
                (Some(ROUGH_K), None),
                "{at}"
            );
        }
        assert_eq!(uncovered, 3, "{mode}: 640 pixels over cells of 256");
        bench.drain(&stub);
        assert_eq!(bench.view().shown_k(), k, "{mode}");
    }
}

/// a slow drag under a tool with marks, which goes by exact tiles alone, the sharp call
/// shut: a step that uncovers a cell with no tile has its k 1 picture while the sharp pass still
/// waits, and drops that pass once; a step over the cells there asks nothing. Defect: a coarse edge
/// without marks until the hand rests. With smoothing off nothing lies under the pass, and the same
/// drag leaves it be. Defect: a pass begun anew at every step.
#[test]
fn a_drag_under_marks_shows_new_cells_plain() {
    for (mode, k) in MODES {
        let folder = Folder::new(&format!("359-drag-{mode}"));
        let (mut bench, stub, _) = bench(&folder, mode, true);
        let window = bench.window;
        // One call for the screen's cells, and the margin costs more than its strips: `split_bench`.
        bench.session.set_area(window, 800.0, 600.0, 1.0);
        bench.session.set_call_rule(crate::CallRule::Measured);
        bench.run("check.pick", pick(COVERAGE, true));
        bench.drain(&stub);
        // Until the sharp call is asked, over a k 1 picture where it is above k 1: its index.
        let sharp_waits = |bench: &mut Bench, from: usize| {
            let (start, given) = (crate::hang_tests::start(), bench.jobs.given());
            loop {
                bench.session.poll(&bench.jobs);
                stub.open_composites();
                let calls = from..stub.calls();
                let (sharp, quick): (Vec<_>, Vec<_>) =
                    calls.partition(|index| stub.max_k(*index) == k);
                quick.into_iter().for_each(|index| stub.open(index));
                if let Some(&index) = sharp.last()
                    && (k == 1 || bench.view().shown_k() == 1)
                {
                    return index;
                }
                start.check("the sharp call comes");
                assert!(
                    bench.jobs.given() < given + 500,
                    "{mode}: asked without end"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let from = stub.calls();
        zoom(&mut bench, 8.0);
        let ppi = bench.view().ppi();
        for max_k in [1, k] {
            (bench.session).set_estimate(window, (1, max_k, ppi), 0.005, 0.020);
        }
        let mut sharp = sharp_waits(&mut bench, from);
        let mut uncovered = 0;
        for step in 0..12 {
            let at = format!("{mode}, step {step}");
            let from = stub.calls();
            let view = bench.view();
            let held = view.held.as_ref().expect("held");
            let under = view.under(held);
            let scoped = under.is_some_and(|under| under.scope.is_some());
            assert_eq!(
                scoped,
                k > 1,
                "{at}: a quick pass that ended with the screen"
            );
            let tiles = (held.tiles.iter()).chain(under.iter().flat_map(|under| &under.tiles));
            let need = held.need.clone();
            let mut there: HashSet<(u32, u32)> =
                tiles.map(|tile| (tile.key.column, tile.key.row)).collect();
            there.extend(tile_cells(stub.call(sharp).2, need.field.raster).unwrap());
            let mut tracker = Tracker::new(&bench.session, window, Rule::Pan);
            bench.run("view.pan", json!({ "dx": -32.0 }));
            let visible = bench.view().visible(&need.field, ppi).expect("seen");
            assert!(contains(need.region, visible), "{at}");
            let cells = need.cells_of(visible);
            let new: Vec<_> = (cells.iter())
                .filter(|cell| !there.contains(cell))
                .collect();
            for _ in 0..5 {
                bench.session.poll(&bench.jobs);
            }
            if k == 1 || new.is_empty() {
                assert_eq!(stub.calls(), from, "{at}: nothing asked");
                assert!(!stub.canceled(sharp), "{at}: the pass goes on");
                uncovered += usize::from(!new.is_empty());
                continue;
            }
            uncovered += 1;
            assert!(stub.canceled(sharp), "{at}: its call gives way");
            let next = sharp_waits(&mut bench, from);
            // Its worker is free again, as the engine's is after a cancel.
            stub.open(sharp);
            sharp = next;
            assert_eq!(
                asked(&stub, from),
                [(ppi, 1, false), (ppi, k, false)],
                "{at}"
            );
            let quick = tile_cells(stub.call(from).2, need.field.raster).unwrap();
            assert!(quick.iter().eq(new), "{at}: {quick:?}");
            let inputs = Inputs {
                raster: need.field.raster,
                visible,
                full_k: Some(k),
            };
            tracker.update(&bench.session, window, 1.0, Some(inputs));
            let reached = tracker.milestones();
            assert_eq!((reached.k_screen, reached.sharp), (Some(1), None), "{at}");
        }
        assert!(uncovered > 0, "{mode}: 384 pixels over cells of 256");
        bench.drain(&stub);
        let view = bench.view();
        assert_eq!(view.shown_k(), k, "{mode}");
        assert!(view.held.as_ref().expect("held").complete(), "{mode}");
        assert!(held(&bench).values().all(|(of, _)| *of == k), "{mode}");
    }
}

/// A pan over the exact pass whose rough call is refused or stopped asks nothing more by itself;
/// after the next move the rough call comes once more and the exact one once, and waits there.
#[test]
fn a_rough_call_refused_or_stopped_is_not_asked_without_end() {
    for (mode, k) in MODES {
        for refused in [true, false] {
            let at = format!("{mode}, refused {refused}");
            let folder = Folder::new(&format!("103-23-{mode}-{refused}"));
            let (mut bench, stub, _) = bench(&folder, mode, true);
            let window = bench.window;
            let quiet = |bench: &mut Bench, what: &str| {
                let calls = stub.calls();
                for _ in 0..10 {
                    bench.session.poll(&bench.jobs);
                    std::thread::sleep(Duration::from_millis(2));
                }
                assert_eq!(stub.calls(), calls, "{at}: {what}");
            };
            let from = stub.calls();
            zoom(&mut bench, 8.0);
            exact_waits(&mut bench, &stub, from);
            quiet(&mut bench, "the exact call waits");
            let from = stub.calls();
            bench.run("view.pan", json!({ "dx": -300.0 }));
            bench.poll_until(|_| (from..stub.calls()).any(|index| stub.rough(index)));
            if refused {
                stub.mode.store(6, Ordering::SeqCst);
                stub.open_all();
                bench.poll_until(|session| {
                    let state = session.view(window).unwrap().state();
                    matches!(state, crate::DrawState::Refused(_))
                });
            } else {
                bench.session.stop_drawing(window);
                stub.open_all();
            }
            quiet(&mut bench, "nothing after the rough call's end");
            stub.mode.store(5, Ordering::SeqCst);
            let from = stub.calls();
            bench.run("view.pan", json!({ "dx": -8.0 }));
            exact_waits(&mut bench, &stub, from);
            quiet(&mut bench, "the exact call waits after it");
            let ppi = bench.view().ppi();
            assert_eq!(
                asked(&stub, from),
                [(ppi, 1, true), (ppi, k, false)],
                "{at}"
            );
            bench.drain(&stub);
            assert_eq!(bench.view().shown_k(), k, "{at}");
        }
    }
}

/// the rough calls of a zoom and of a pan bring the cells the window shows and has not
/// yet, none of the margin; the exact pass brings that too.
#[test]
fn the_margin_is_never_asked_rough() {
    for (mode, k) in MODES {
        let folder = Folder::new(&format!("103-6-{mode}"));
        let (mut bench, stub, _) = bench(&folder, mode, true);
        let steps: [fn(&mut Bench); 2] = [
            |bench| zoom(bench, 8.0),
            |bench| bench.run("view.pan", json!({ "dx": -900.0 })),
        ];
        for step in steps {
            let from = stub.calls();
            step(&mut bench);
            exact_waits(&mut bench, &stub, from);
            let need = bench.view().held.as_ref().expect("held").need.clone();
            let raster = need.field.sheet;
            let cells = |rough: bool| -> HashSet<(u32, u32)> {
                (from..stub.calls())
                    .filter(|index| stub.rough(*index) == rough)
                    .flat_map(|index| tile_cells(stub.call(index).2, raster).unwrap_or_default())
                    .collect()
            };
            let shows: HashSet<(u32, u32)> = need.cells_of(need.visible).into_iter().collect();
            let rough = cells(true);
            assert!(!rough.is_empty(), "{mode}");
            assert!(
                rough.is_subset(&shows),
                "{mode}: rough {rough:?}, the window shows {shows:?}"
            );
            assert!(need.cells().len() > shows.len(), "{mode}: a margin");
            bench.drain(&stub);
            let held = held(&bench);
            assert!(
                need.cells().iter().all(|cell| held[cell].0 == k),
                "{mode}: the margin exact"
            );
        }
    }
}

/// a view left before its exact picture shows the rough one from memory on return
/// and asks the exact one; no rough tile reached the disk.
#[test]
fn a_view_left_early_asks_the_exact_picture_on_return() {
    for (mode, k) in MODES {
        let folder = Folder::new(&format!("103-2-{mode}"));
        let (mut bench, stub, store) = bench(&folder, mode, true);
        let from = stub.calls();
        zoom(&mut bench, 8.0);
        exact_waits(&mut bench, &stub, from);
        let ppi = bench.view().ppi();
        store.settle();
        let drawn = bench.view().drawn();
        let document = &bench.session.documents[&bench.view().document.unwrap()].document;
        let level = StoredLevel {
            hash: document.hash(),
            options: drawn.options(),
            page: 1,
            ppi,
        };
        assert!(
            store.cells_k1(&level).is_empty(),
            "{mode}: none at k 1 on disk"
        );

        zoom(&mut bench, 1.0);
        // The poll cancels the exact call before its gate opens.
        bench.session.poll(&bench.jobs);
        bench.drain(&stub);
        let from = stub.calls();
        zoom(&mut bench, 8.0);
        exact_waits(&mut bench, &stub, from);
        assert!(
            asked(&stub, from).iter().all(|call| !call.2),
            "{mode}: no rough call again"
        );
        bench.drain(&stub);
        assert!(
            held(&bench).values().all(|(of, _)| *of == k),
            "{mode}: exact at the end"
        );
        store.settle();
        assert_eq!(
            store.cells_k1(&level).is_empty(),
            k > 1,
            "{mode}: Off's k 1 tiles on disk"
        );
    }
}

/// what the disk holds exact is never asked rough: at the full k, nor at k 1 where the
/// smoothed picture is still to come; and the ring's calls at rest are exact.
#[test]
fn no_rough_call_where_the_exact_tiles_are_on_disk() {
    let folder = Folder::new("103-3");
    let (mut first, stub, store) = bench(&folder, "off", true);
    let from = stub.calls();
    first.session.set_around(crate::Around::One);
    zoom(&mut first, 8.0);
    first.drain(&stub);
    let calls = asked(&stub, from);
    let rough = calls.iter().take_while(|call| call.2).count();
    assert!(
        calls[rough..].iter().all(|call| !call.2),
        "the ring's calls: {calls:?}"
    );
    let region = first.view().held.as_ref().unwrap().need.region;
    let ring = |index: usize| super::super::schedule::meets(stub.call(index).2, region);
    assert!(
        (from + rough..stub.calls()).any(|index| !ring(index)),
        "a ring call"
    );
    store.settle();
    drop(first);
    for (mode, asks) in [("off", false), ("2x2", true)] {
        let (mut bench, stub, _) = bench(&folder, mode, true);
        let from = stub.calls();
        zoom(&mut bench, 8.0);
        bench.drain(&stub);
        let calls = asked(&stub, from);
        assert!(calls.iter().all(|call| !call.2), "{mode}: {calls:?}");
        assert_eq!(
            calls.iter().any(|call| call.1 == 2),
            asks,
            "{mode}: {calls:?}"
        );
    }
}

/// the page's first k 1 call goes whole, each rough call of a zoom after it may go
/// in strips, the calls above k 1 and the ring's never; none with the switch at 1. Defect: the
/// strips lost, or laid round another call: every picture stays right, only slow.
#[test]
fn the_first_picture_may_go_in_strips() {
    let folder = Folder::new("15-s4");
    let (mut bench, stub, _) = bench(&folder, "2x2", true);
    let window = bench.window;
    assert_eq!((stub.max_k(0), stub.strips(0)), (1, 1), "the page's first");
    bench.session.set_area(window, 1200.0, 1200.0, 1.0);
    bench.session.set_around(crate::Around::One);
    bench.drain(&stub);
    for (scale, most) in [(8.0, STRIPS), (6.0, 1)] {
        if most == 1 {
            bench.session.set_strips(most);
        }
        let from = stub.calls();
        zoom(&mut bench, scale);
        bench.drain(&stub);
        let region = bench.view().held.as_ref().expect("held").need.region;
        let (mut rough, mut sharp, mut ring) = (0, 0, 0);
        for index in from..stub.calls() {
            let (_, _, asked) = stub.call(index);
            let may = if stub.rough(index) { most } else { 1 };
            let at = format!("{scale}: {:?}, {asked:?}", (stub.max_k(index), may));
            assert_eq!(stub.strips(index), may, "{at}");
            rough += usize::from(stub.rough(index));
            sharp += usize::from(stub.max_k(index) > 1);
            ring += usize::from(!super::super::schedule::meets(asked, region));
        }
        let made = [rough, sharp, ring];
        assert!(made.iter().all(|calls| *calls > 0), "{scale}: {made:?}");
    }
}

/// the Inkspector waits over a rough picture and reads the exact one; Total Ink Coverage
/// picked over a rough picture marks no rough tile, asks none on the next zoom, and ends at the
/// picture it makes with no rough call.
#[test]
fn no_tool_reads_a_rough_tile() {
    for (mode, _) in MODES {
        let folders = ["rough", "plain"].map(|name| Folder::new(&format!("103-4-{mode}-{name}")));
        let (mut rough, stub, _) = bench(&folders[0], mode, true);
        let (mut plain, exact, _) = bench(&folders[1], mode, false);
        let rough_window = rough.window;
        // The rough picture alone: the exact one waits for the window's rest.
        rough.session.set_rest(Duration::from_secs(3600));
        zoom(&mut rough, 8.0);
        rough.poll_until(|session| {
            stub.open_all();
            session.view(rough_window).unwrap().shown_k() == ROUGH_K
        });
        assert!(held(&rough).values().all(|(k, _)| *k == ROUGH_K), "{mode}");
        let point = rough.view().from_shown([4.0, 4.0]).expect("on the page");
        let read = |bench: &Bench| bench.session.meter_at(bench.window, point);
        assert_eq!(read(&rough), Live::Wait, "{mode}: over a rough picture");
        let (from, composed) = (stub.calls(), stub.composites());
        rough.run("check.pick", pick(COVERAGE, true));
        rough.session.set_rest(Duration::ZERO);
        rough.drain(&stub);
        let marked = stub.composed_keys(composed);
        assert!(
            marked.iter().all(|(key, _)| key.k != ROUGH_K),
            "{mode}: no rough tile marked"
        );
        zoom(&mut plain, 8.0);
        plain.run("check.pick", pick(COVERAGE, true));
        plain.drain(&exact);
        for scale in [8.0, 6.0] {
            zoom(&mut rough, scale);
            rough.drain(&stub);
            zoom(&mut plain, scale);
            plain.drain(&exact);
            assert!(matches!(read(&rough), Live::Ready(_)), "{mode} at {scale}");
            assert_eq!(read(&rough), read(&plain), "{mode} at {scale}");
            assert!(
                rough.view().shown() == plain.view().shown(),
                "{mode} at {scale}"
            );
        }
        assert!(
            asked(&stub, from).iter().all(|call| !call.2),
            "{mode}: no rough call"
        );
    }
}

/// A color trial over a rough pass: its image is shown and the exact one after it, on a zoom, and
/// on a pan that uncovers a cell of the margin alone, whose pass holds exact tiles before it asks
/// any. An image taken for another pass's is made again at every poll, and the window never rests.
#[test]
fn a_color_trial_shows_over_a_rough_pass() {
    for (mode, k) in MODES {
        let folders = ["rough", "plain"].map(|name| Folder::new(&format!("103-7-{mode}-{name}")));
        let mut shown = Vec::new();
        for (folder, rough) in folders.iter().zip([true, false]) {
            let (mut bench, stub, _) = bench(folder, mode, rough);
            let window = bench.window;
            bench.session.trial_start(window, "PANTONE 485 C");
            let color = crate::inks::DisplayColor::Rgb([0, 255, 0]);
            bench.session.trial_color(window, color);
            let from = stub.calls();
            zoom(&mut bench, 8.0);
            if rough {
                exact_waits(&mut bench, &stub, from);
            }
            for dx in [0.0, -300.0, -300.0] {
                bench.run("view.pan", json!({ "dx": dx }));
                bench.drain(&stub);
                assert_eq!(bench.view().shown_k(), k, "{mode}, rough {rough}: {dx}");
            }
            shown.push(bench.view().shown().expect("shown").clone());
        }
        assert!(shown[0] == shown[1], "{mode}: the same picture");
    }
}

/// A zoom out before the exact picture stands on the rough tiles just seen, but not while a tool
/// marks the plates.
#[test]
fn a_zoom_out_stands_on_rough_tiles() {
    for marks in [false, true] {
        let folder = Folder::new(&format!("103-5-{marks}"));
        let (mut bench, stub, _) = bench(&folder, "2x2", true);
        let window = bench.window;
        let from = stub.calls();
        zoom(&mut bench, 8.0);
        exact_waits(&mut bench, &stub, from);
        if marks {
            bench.run("check.pick", pick(COVERAGE, true));
        }
        let from = stub.calls();
        zoom(&mut bench, 4.0);
        // The calls left are canceled; their workers make the stand-ins.
        bench.session.poll(&bench.jobs);
        (0..from).for_each(|index| stub.open(index));
        bench.poll_until(|session| {
            stub.calls() > from && session.view(window).unwrap().composing.is_none()
        });
        let pictures = bench.session.pictures(window);
        let stands = pictures.iter().filter(|of| of.stand_in()).count();
        assert_eq!(stands > 0, !marks, "marks {marks}: {stands} stand-ins");
        bench.drain(&stub);
    }
}

/// The changes of what is shown that ask no plate, each by its name.
type Change = (&'static str, Setup);
type Setup = fn(&mut Bench);
const CHANGES: [Change; 8] = [
    ("alone", |bench| {
        bench.run("ink.alone", json!({ "ink": "Cyan" }));
    }),
    ("hidden", |bench| {
        bench.run("ink.visible", json!({ "ink": "Cyan", "on": false }));
    }),
    ("black", |bench| {
        bench.run("ink.alone", json!({ "ink": "Cyan" }));
        bench.run("ink.black", json!({ "on": true }));
    }),
    ("color", |bench| {
        bench.run(
            "ink.color.rgb",
            json!({ "ink": "Cyan", "r": 0, "g": 200, "b": 0 }),
        );
    }),
    ("substrate", |bench| {
        bench.run("substrate.kind", json!({ "kind": "clear" }));
    }),
    ("mode", |bench| {
        bench.run("shop.faded", json!({ "on": true }));
    }),
    ("wireframe", |bench| {
        bench.run("view.wireframe", json!({ "on": true }));
    }),
    ("trial", |bench| {
        let color = crate::inks::DisplayColor::Rgb([0, 200, 0]);
        bench.session.trial_start(bench.window, "Cyan");
        bench.session.trial_color(bench.window, color);
    }),
];

/// Lets the first pass's calls from `from` go until its picture is shown and a call of the second
/// waits: the first is the rough one, or with none `rough` that at k 1.
fn second_waits(bench: &mut Bench, stub: &Stub, from: usize, rough: bool) {
    let window = bench.window;
    let quick = if rough { ROUGH_K } else { 1 };
    bench.poll_until(|session| {
        let calls = from..stub.calls();
        let (first, second): (Vec<_>, Vec<_>) =
            calls.partition(|index| stub.max_k(*index) == 1 && stub.rough(*index) == rough);
        first.into_iter().for_each(|index| stub.open(index));
        let shown = session.view(window).unwrap().shown_k();
        second.iter().any(|index| stub.shut(*index)) && shown == quick
    });
}

/// The exact picture in work, its calls shut, with `tool` on: each change of what is shown is made
/// of the tiles of the picture on the screen, rough or at k 1, none asked again. The image is the
/// one of a window that made the change before it zoomed; so is the exact one after it. A rough
/// picture counts for the change's `screen`, never for its `sharp`.
fn changes_serve(name: &str, (mode, k): (&str, u8), rough: bool, tool: Setup, changes: &[Change]) {
    let quick = if rough { ROUGH_K } else { 1 };
    for (what, change) in changes {
        let at = format!("{mode}, rough {rough}, {what}");
        let folder = |of: &str| Folder::new(&format!("103-{name}-{mode}-{what}-{of}"));
        let (folders, mut images) = ([folder("after"), folder("before")], Vec::new());
        for (folder, after) in folders.iter().zip([true, false]) {
            let (mut bench, stub, _) = bench(folder, mode, rough);
            let window = bench.window;
            tool(&mut bench);
            bench.drain(&stub);
            if !after {
                change(&mut bench);
                bench.drain(&stub);
            }
            let from = stub.calls();
            zoom(&mut bench, 8.0);
            second_waits(&mut bench, &stub, from, rough);
            let mut shown_after = None;
            if after {
                let (old, calls) = (bench.view().shown().expect("shown").clone(), stub.calls());
                let mut tracker = Tracker::new(&bench.session, window, Rule::Ink);
                change(&mut bench);
                bench.poll_until(|session| {
                    let shown = session.view(window).unwrap().shown();
                    shown.is_some_and(|image| image.rgba != old.rgba)
                });
                let made = asked(&stub, calls);
                let again = made.iter().any(|call| call.2 || call.1 == quick);
                assert!(!again, "{at}: the first picture asked again, {made:?}");
                tracker.update(&bench.session, window, 1.0, None);
                let sharp = (!rough).then_some(1.0);
                let reached = tracker.milestones();
                assert_eq!((reached.screen, reached.sharp), (Some(1.0), sharp), "{at}");
                shown_after = Some(tracker);
            }
            assert_eq!(bench.view().shown_k(), quick, "{at}");
            let first = bench.view().shown().expect("shown").clone();
            bench.drain(&stub);
            assert_eq!(bench.view().shown_k(), k, "{at}: the exact one");
            if let Some(mut tracker) = shown_after {
                tracker.update(&bench.session, window, 2.0, None);
                let sharp = if rough { 2.0 } else { 1.0 };
                assert_eq!(tracker.milestones().sharp, Some(sharp), "{at}: its time");
            }
            images.push((first, bench.view().shown().expect("shown").clone()));
        }
        assert!(images[0].0 == images[1].0, "{at}: the quick image");
        assert!(images[0].1 == images[1].1, "{at}: the exact image");
    }
}

#[test]
fn inks_switch_over_a_rough_picture() {
    for (mode, k) in MODES {
        changes_serve("8", (mode, k), true, |_| (), &CHANGES);
    }
}

#[test]
fn inks_switch_over_a_plain_quick_picture() {
    changes_serve("9", MODES[1], false, |_| (), &CHANGES);
}

/// The exact tiles take the place of the quick ones cell by cell, after a change of what is shown
/// too: with one of them come, the window's top picture of its cell is made of it, and of the
/// others' cells of the quick tiles, in the inks chosen; on a zoom, and on a pan after it.
#[test]
fn exact_tiles_come_cell_by_cell_over_a_change() {
    for (mode, k) in MODES {
        let folder = Folder::new(&format!("103-10-{mode}"));
        let (mut bench, stub, _) = bench(&folder, mode, true);
        bench.session.set_call_rule(crate::CallRule::Tiles);
        let window = bench.window;
        let steps: [fn(&mut Bench); 2] = [
            |bench| zoom(bench, 8.0),
            |bench| bench.run("view.pan", json!({ "dx": -900.0 })),
        ];
        for (step, go) in steps.into_iter().enumerate() {
            let from = stub.calls();
            go(&mut bench);
            exact_waits(&mut bench, &stub, from);
            let ink = ["Cyan", "Magenta"][step];
            bench.run("ink.alone", json!({ "ink": ink }));
            let first = (from..stub.calls())
                .find(|index| !stub.rough(*index))
                .expect("an exact call");
            stub.open(first);
            let field = bench.view().held.as_ref().unwrap().need.field;
            let ppi = bench.view().ppi();
            let seen = bench.view().visible(&field, ppi).expect("seen");
            let seen = tile_cells(seen, field.raster).expect("cells");
            let tops = |session: &crate::Session| -> Vec<u8> {
                let pictures = session.pictures(window);
                let top = |cell: &(u32, u32)| {
                    let region = ifpdf_view_drawing::tile_region(cell.0, cell.1, field.raster);
                    let of = |image: &&Arc<ViewImage>| {
                        image.ppi == ppi && super::super::schedule::meets(image.region, region)
                    };
                    pictures.iter().rev().find(of).map(|image| image.k())
                };
                seen.iter().filter_map(top).collect()
            };
            bench.poll_until(|session| {
                let tops = tops(session);
                tops.contains(&k) && tops.len() == seen.len()
            });
            assert!(tops(&bench.session).contains(&ROUGH_K), "{mode}, {step}");
            bench.drain(&stub);
            assert_eq!(bench.view().shown_k(), k, "{mode}, {step}: the exact one");
            assert!(!layered(&bench), "{mode}, {step}: let go");
        }
    }
}



#[test]
fn a_tool_picked_over_the_exact_pass_marks_no_rough_tile() {
    for (mode, k) in MODES {
        let folder = Folder::new(&format!("103-11-{mode}"));
        let (mut bench, stub, _) = bench(&folder, mode, true);
        let from = stub.calls();
        zoom(&mut bench, 8.0);
        exact_waits(&mut bench, &stub, from);
        assert!(layered(&bench), "{mode}");
        let composed = stub.composites();
        bench.run("check.pick", pick(COVERAGE, true));
        bench.session.poll(&bench.jobs);
        assert!(!layered(&bench), "{mode}: none for the tool");
        bench.drain(&stub);
        let marked = stub.composed_keys(composed);
        assert!(
            marked.iter().all(|(key, _)| key.k != ROUGH_K),
            "{mode}: no rough tile marked"
        );
        assert_eq!(bench.view().shown_k(), k, "{mode}");
    }
}

/// The exact pass stopped or refused leaves the rough picture, and the status line says that it is
/// not finished; a stop over the exact picture stops no drawing and says nothing.
#[test]
fn the_status_line_names_an_unfinished_picture() {
    for (mode, _) in MODES {
        for refused in [false, true] {
            let at = format!("{mode}, refused {refused}");
            let folder = Folder::new(&format!("103-22-{mode}-{refused}"));
            let (mut bench, stub, _) = bench(&folder, mode, true);
            let window = bench.window;
            let from = stub.calls();
            zoom(&mut bench, 8.0);
            exact_waits(&mut bench, &stub, from);
            assert_eq!(bench.view().draw_status(), Some("status-drawing"), "{at}");
            if refused {
                stub.mode.store(6, Ordering::SeqCst);
                stub.open_all();
                bench.poll_until(|session| {
                    let state = session.view(window).unwrap().state();
                    matches!(state, crate::DrawState::Refused(_))
                });
                assert!(bench.view().message().is_some(), "{at}: with its message");
                assert_eq!(
                    bench.view().draw_status(),
                    Some("status-unfinished"),
                    "{at}"
                );
            } else {
                bench.session.stop_drawing(window);
                assert_eq!(
                    bench.view().draw_status(),
                    Some("status-unfinished"),
                    "{at}"
                );
                bench.run("view.pan", json!({ "dx": -8.0 }));
                bench.drain(&stub);
                assert_eq!(bench.view().draw_status(), None, "{at}: drawn");
                bench.session.stop_drawing(window);
                assert_eq!(bench.view().draw_status(), None, "{at}: nothing was drawn");
            }
        }
    }
}

/// Drawing stopped over a rough call leaves a pass with cells to ask and no tile: a tool that marks,
/// picked then, asks them exact.
#[test]
fn a_tool_picked_after_a_stop_asks_no_rough_tile() {
    for (mode, k) in MODES {
        let folder = Folder::new(&format!("103-18-{mode}"));
        let (mut bench, stub, _) = bench(&folder, mode, true);
        let window = bench.window;
        let from = stub.calls();
        zoom(&mut bench, 8.0);
        bench.poll_until(|_| (from..stub.calls()).any(|index| stub.rough(index)));
        bench.session.stop_drawing(window);
        let held = bench.view().held.as_ref().expect("held");
        assert!(
            held.tiles.is_empty() && !held.remaining.is_empty(),
            "{mode}"
        );
        let (from, composed) = (stub.calls(), stub.composites());
        bench.run("check.pick", pick(COVERAGE, true));
        bench.drain(&stub);
        let calls = asked(&stub, from);
        assert!(!calls.is_empty(), "{mode}: it draws again");
        assert!(calls.iter().all(|call| !call.2), "{mode}: {calls:?}");
        let marked = stub.composed_keys(composed);
        assert!(marked.iter().all(|(key, _)| key.k != ROUGH_K), "{mode}");
        assert_eq!(bench.view().shown_k(), k, "{mode}");
    }
}

/// In a window of more cells than one composite job takes, a change shows by the first job's
/// cells, over the image still in the old inks.
#[test]
fn a_change_comes_cell_by_cell_over_a_rough_picture() {
    let folder = Folder::new("103-12");
    let (mut bench, stub, _) = bench(&folder, "off", true);
    let window = bench.window;
    bench.session.set_area(window, 2048.0, 1536.0, 1.0);
    let from = stub.calls();
    zoom(&mut bench, 8.0);
    exact_waits(&mut bench, &stub, from);
    let old = bench.view().shown_key.clone();
    bench.run("ink.alone", json!({ "ink": "Cyan" }));
    bench.poll_until(|session| {
        let shown = session.view(window).unwrap().shown_key != old;
        let cells = |image: &Arc<ViewImage>| {
            image.k() == ROUGH_K && !image.stand_in() && image.region.width <= TILE_SIDE
        };
        shown || session.pictures(window).iter().any(cells)
    });
    assert!(
        bench.view().shown_key == old,
        "before the image of them all"
    );
    bench.drain(&stub);
}

/// An outside extension: its check fills `fields` of the composite, its command asks the plates'
/// values at a point.
struct Outsider {
    fields: Vec<wire::Field>,
}

impl wire::Guest for Outsider {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            about: wire::About {
                id: "outsider".to_string(),
                version: "1.0".to_string(),
                author: "Test".to_string(),
                name: "outsider-name".to_string(),
                about: "outsider-about".to_string(),
            },
            commands: vec![wire::CommandDecl {
                id: "outsider.read".to_string(),
                settings: json!({ "type": "object", "properties": { "query": {} } }),
                output: json!({ "type": "object" }),
                menu: None,
                chord: None,
                toolbar: None,
                mcp: false,
                ..Default::default()
            }],
            checks: vec![wire::CheckDecl {
                id: "outsider.over".to_string(),
                group: wire::CheckGroup::Find,
                icon: wire::Icon::default(),
                tool: None,
            }],
            treats: self.fields.clone(),
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Run { settings, .. } => {
                let query = serde_json::from_value(settings["query"].clone()).expect("a query");
                let answer = serde_json::to_value(reach.ask(query)?).expect("an answer");
                wire::Response::Output(json!({ "answer": answer }))
            }
            wire::Request::Treatment {
                field: wire::Field::Print,
                ..
            } => wire::Response::Treatment(Some(wire::Treatment::Print(wire::Print::Numbers {
                dot: 20,
                prints: 50,
                range: 500,
            }))),
            wire::Request::Treatment { .. } => {
                wire::Response::Treatment(Some(wire::Treatment::Marking(wire::Marking {
                    pass: wire::MarkPass::Over { limit: 50 },
                    look: wire::MarkLook {
                        colors: wire::MarkColors::One([255, 0, 0]),
                        fading: 50,
                    },
                })))
            }
            _ => wire::Response::Done,
        })
    }
}





#[test]
fn an_outside_extension_gets_no_rough_tile() {
    use wire::Field::{Marking, Print};
    let cases = [
        (MODES[0], vec![Marking]),
        (MODES[1], vec![Marking]),
        (("2x2", 1), vec![Marking, Print]),
    ];
    for ((mode, k), fields) in cases {
        let folder = Folder::new(&format!("103-13-{mode}-{}", fields.len()));
        let (mut bench, stub, _) = bench(&folder, mode, true);
        let guest = Box::new(Outsider { fields });
        (bench.registrar.guest(Origin::Outside, guest)).expect("it registers");
        points(&mut bench);
        let from = stub.calls();
        zoom(&mut bench, 8.0);
        exact_waits(&mut bench, &stub, from);
        let at = bench.view().from_shown([4.0, 4.0]).expect("on the page");
        let query = wire::Query::Reading {
            window: bench.window.0,
            at: wire::ReadAt::Point(wire::PagePoint {
                page: at.page,
                x: at.x,
                y: at.y,
            }),
        };
        let query = json!({ "query": serde_json::to_value(query).unwrap() });
        let read = |bench: &mut Bench| -> wire::Answer {
            let ran = bench.try_run("outsider.read", query.clone()).expect("runs");
            serde_json::from_value(ran["answer"].clone()).expect("an answer")
        };
        assert_eq!(
            read(&mut bench),
            wire::Answer::Reading(wire::Reading::Wait),
            "{mode}: over a rough picture"
        );
        let composed = stub.composites();
        bench.run("check.pick", pick("outsider.over", true));
        bench.drain(&stub);
        let marked = stub.composed_keys(composed);
        assert!(!marked.is_empty(), "{mode}: marked");
        assert!(
            marked.iter().all(|(key, _)| key.k != ROUGH_K),
            "{mode}: no rough tile marked"
        );
        assert_eq!(bench.view().shown_k(), k, "{mode}");
        assert!(
            matches!(
                read(&mut bench),
                wire::Answer::Reading(wire::Reading::Ready(_))
            ),
            "{mode}: read from the exact ones"
        );
        for (scale, on) in [(6.0, true), (5.0, false)] {
            bench.run("check.pick", pick("outsider.over", on));
            bench.drain(&stub);
            let from = stub.calls();
            zoom(&mut bench, scale);
            bench.drain(&stub);
            let rough = asked(&stub, from).iter().any(|call| call.2);
            assert_eq!(rough, !on, "{mode}: a rough call with the check {on}");
        }
    }
}

/// The tools that only simulate the print, alone and together.
const SIMULATIONS: [Change; 4] = [
    ("flexo", |bench| {
        bench.run("check.pick", pick(FLEXO, true));
    }),
    ("shift", |bench| {
        bench.run("misregistration.apart", json!({ "apart": 0.4 }));
        bench.run("check.pick", pick(MISREGISTRATION, true));
    }),
    ("repeat", |bench| {
        bench.run("repeat.on", json!({ "on": true }));
    }),
    ("flexo and repeat", |bench| {
        bench.run("check.pick", pick(FLEXO, true));
        bench.run("repeat.on", json!({ "on": true }));
    }),
];

/// The pixels of `region` of an image.
fn cut(image: &ViewImage, region: Region) -> Vec<u8> {
    let of = image.region;
    assert!(super::super::contains(of, region), "{of:?}: {region:?}");
    let left = (region.x - of.x) as usize * 4;
    let rows = image.rgba.chunks(of.width as usize * 4);
    let rows = rows.skip((region.y - of.y) as usize);
    let rows = rows.take(region.height as usize);
    rows.flat_map(|row| &row[left..left + region.width as usize * 4])
        .copied()
        .collect()
}

/// with a tool on that only simulates the print the first picture is rough and
/// simulated already. It is what the window shows of exact tiles that miss the same details; the
/// exact picture after it is that of a window with no rough one, on a zoom, a pan and the way
/// back. No reading comes from the rough one.
#[test]
fn a_simulation_takes_rough_tiles() {
    for (mode, k) in MODES {
        for (what, simulate) in SIMULATIONS {
            let at = format!("{mode}, {what}");
            let k = if what.starts_with("flexo") { 1 } else { k };
            let folders = ["rough", "plain", "missing"]
                .map(|of| Folder::new(&format!("103-14-{mode}-{what}-{of}")));
            let (mut rough, stub, _) = bench(&folders[0], mode, true);
            let (mut plain, exact, _) = bench(&folders[1], mode, false);
            let (mut missing, misses, _) = bench(&folders[2], mode, false);
            misses.mode.store(7, Ordering::SeqCst);
            for (bench, stub) in [
                (&mut rough, &stub),
                (&mut plain, &exact),
                (&mut missing, &misses),
            ] {
                simulate(bench);
                bench.drain(stub);
            }
            let read = |bench: &Bench| {
                let view = bench.view();
                let shown = view.page_point([200.0, 150.0]).expect("a page");
                let point = view.from_shown(shown).expect("on the page");
                bench.session.meter_at(bench.window, point)
            };
            let steps: [Setup; 3] = [
                |bench| zoom(bench, 8.0),
                |bench| bench.run("view.pan", json!({ "dx": -900.0 })),
                |bench| bench.run("view.pan", json!({ "dx": 450.0 })),
            ];
            for (index, step) in steps.into_iter().enumerate() {
                let from = stub.calls();
                step(&mut rough);
                if index == 0 {
                    exact_waits(&mut rough, &stub, from);
                    assert_eq!(read(&rough), Live::Wait, "{at}: read over a rough picture");
                    step(&mut missing);
                    missing.drain(&misses);
                    let view = rough.view();
                    let need = &view.held.as_ref().expect("held").need;
                    let seen = view.visible(&need.field, need.ppi).expect("seen");
                    let shown = |bench: &Bench| bench.view().shown().expect("shown").clone();
                    assert!(
                        cut(&shown(&rough), seen) == cut(&shown(&missing), seen),
                        "{at}: the simulation of the rough tiles"
                    );
                    let simulated = shown(&missing);
                    for tool in [FLEXO, MISREGISTRATION] {
                        missing.run("check.pick", pick(tool, false));
                    }
                    missing.run("repeat.on", json!({ "on": false }));
                    zoom(&mut missing, 8.0);
                    missing.drain(&misses);
                    assert!(shown(&missing) != simulated, "{at}: it changes the picture");
                }
                rough.drain(&stub);
                step(&mut plain);
                plain.drain(&exact);
                assert_eq!(rough.view().shown_k(), k, "{at}, {index}: the exact one");
                assert!(
                    rough.view().shown() == plain.view().shown(),
                    "{at}, {index}: the exact picture"
                );
                assert!(
                    matches!(read(&rough), Live::Ready(_)),
                    "{at}, {index}: read"
                );
                assert_eq!(read(&rough), read(&plain), "{at}, {index}: the reading");
            }
        }
    }
}



#[test]
fn a_simulation_changes_over_a_rough_picture() {
    let [flexo, shift, ..] = SIMULATIONS;
    let alone = CHANGES[0];
    let number: Change = ("number", |bench| {
        bench.run("flexo.prints", json!({ "percent": 20 }));
    });
    let apart: Change = ("apart", |bench| {
        bench.run("misregistration.apart", json!({ "apart": 0.2 }));
    });
    for (mode, k) in MODES {
        changes_serve("15", (mode, 1), true, |_| (), &[flexo]);
        changes_serve("16", (mode, k), true, |_| (), &[shift]);
        changes_serve("17", (mode, 1), true, flexo.1, &[number, alone]);
        changes_serve("18", (mode, k), true, shift.1, &[apart, alone]);
    }
}



#[test]
fn marked_overlaps_ask_no_rough_tile() {
    let folder = Folder::new("103-19");
    let (mut bench, stub, _) = bench(&folder, "off", true);
    bench.run("repeat.on", json!({ "on": true }));
    bench.drain(&stub);
    let steps: [(&str, serde_json::Value, bool); 3] = [
        ("repeat.overhang", json!({ "on": true }), false),
        ("repeat.faults", json!({ "on": false }), true),
        ("repeat.overhang", json!({ "on": false }), true),
    ];
    for (scale, (command, settings, rough)) in [8.0, 6.0, 5.0].into_iter().zip(steps) {
        bench.run(command, settings.clone());
        bench.drain(&stub);
        let from = stub.calls();
        zoom(&mut bench, scale);
        bench.drain(&stub);
        let calls = asked(&stub, from);
        assert_eq!(
            calls.iter().any(|call| call.2),
            rough,
            "{command} {settings}: {calls:?}"
        );
    }
}

/// With a shift on a cell is drawn of several tiles, so a tile that comes may have its neighbors
/// drawn again, each once: the exact pass and the quick one under it are one set of tiles, and
/// never draw a cell over each other's, again and again until the last tile.
#[test]
fn a_tile_that_comes_draws_no_cell_twice() {
    for (mode, rough) in [("off", true), ("2x2", true), ("2x2", false)] {
        let at = format!("{mode}, rough {rough}");
        let folder = Folder::new(&format!("103-20-{mode}-{rough}"));
        let (mut bench, stub, _) = bench(&folder, mode, rough);
        bench.session.set_call_rule(crate::CallRule::Tiles);
        SIMULATIONS[1].1(&mut bench);
        zoom(&mut bench, 8.0);
        bench.drain(&stub);
        // Beside the exact tiles in memory, new ones.
        let from = stub.calls();
        bench.run("view.pan", json!({ "dx": -600.0, "dy": -500.0 }));
        second_waits(&mut bench, &stub, from, rough);
        assert!(layered(&bench), "{at}");
        let window = bench.window;
        let mut came = 0;
        loop {
            let before = stub.composites();
            let next = (from..stub.calls()).find(|index| stub.shut(*index));
            if let (Some(next), true) = (next, came > 0) {
                bench.release(&stub, next);
            }
            bench.poll_until(|session| {
                let mut seen = HashSet::new();
                for (key, _) in stub.composed_keys(before) {
                    let cell = (key.column, key.row);
                    assert!(seen.insert(cell), "{at}: {cell:?} twice, tile {came}");
                }
                let view = session.view(window).unwrap();
                let waits = (from..stub.calls()).any(|index| stub.shut(index));
                view.composing.is_none() && (waits || session.running.is_empty())
            });
            if bench.session.running.is_empty() {
                break;
            }
            came += 1;
        }
        assert!(came > 4, "{at}: {came} tiles one by one");
    }
}

/// What the check of [`Filler`] answers now.
struct Filled {
    page: usize,
    shapes: wire::AreaShapes,
    color: [u8; 3],
    lines: wire::Lines,
}

/// A native extension whose check fills areas and draws lines over them.
struct Filler(Arc<Mutex<Filled>>);

/// How much [`Filler`] fades the artwork, and its areas' opacity, percent.
const FADED: u32 = 30;
const OPACITY: u32 = 60;

impl wire::Guest for Filler {
    fn declare(&self) -> wire::Declaration {
        let text = |of: &str| format!("filler-{of}");
        wire::Declaration {
            about: wire::About {
                id: "filler".to_string(),
                version: "1.0".to_string(),
                author: "Test".to_string(),
                name: text("name"),
                about: text("about"),
            },
            checks: vec![wire::CheckDecl {
                id: "filler.areas".to_string(),
                group: wire::CheckGroup::Find,
                icon: wire::Icon::default(),
                tool: None,
            }],
            treats: vec![wire::Field::Marking],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let filled = self.0.lock().unwrap();
        Ok(match request {
            wire::Request::Treatment { .. } => {
                wire::Response::Treatment(Some(wire::Treatment::Areas(wire::Areas {
                    page: filled.page,
                    shapes: filled.shapes.clone(),
                    looks: vec![wire::AreaLook {
                        color: filled.color,
                        opacity: OPACITY,
                    }],
                    fading: FADED,
                })))
            }
            wire::Request::CheckOverlay { .. } => wire::Response::Marks(vec![wire::Mark {
                space: wire::Space::Page(filled.page),
                shape: wire::Shape::Lines(filled.lines.clone()),
                style: wire::Style::Guide,
            }]),
            _ => wire::Response::Done,
        })
    }
}

/// A rectangle, left, top, right and bottom in points from page 1's top left, as the one area.
fn rectangle([left, top, right, bottom]: [f64; 4]) -> wire::AreaShapes {
    let [top, bottom] = [top, bottom].map(|y| A4[1] - y);
    let outline = vec![[left, top], [right, top], [right, bottom], [left, bottom]];
    let group = wire::AreaGroup {
        rule: wire::FillRule::NonZero,
        objects: vec![vec![outline]],
    };
    wire::AreaShapes::new(vec![group]).expect("the shapes hold")
}

/// The visible region of the window's picture and its pixels there.
fn seen(bench: &Bench) -> (Region, Vec<u8>) {
    let view = bench.view();
    let need = &view.held.as_ref().expect("held").need;
    let region = view.visible(&need.field, need.ppi).expect("seen");
    (region, cut(view.shown().expect("shown"), region))
}

/// Checks `after`, the pixels of `region`, against `before`, those with the check off: everywhere
/// the artwork faded to white by [`FADED`], and over it `color` at [`OPACITY`] where `inside` says
/// so; `None` there: not looked at. Gives how many pixels the area has.
fn filled_over(
    at: &str,
    region: Region,
    [before, after]: [&[u8]; 2],
    color: [u8; 3],
    inside: impl Fn(u32, u32) -> Option<bool>,
) -> usize {
    assert_eq!(before.len(), after.len(), "{at}");
    let (stays, opaque) = (1.0 - f64::from(FADED) / 100.0, f64::from(OPACITY) / 100.0);
    let mut count = 0;
    let pairs = before.chunks(4).zip(after.chunks(4)).enumerate();
    for (index, (before, after)) in pairs {
        let index = index as u32;
        let (x, y) = (
            region.x + index % region.width,
            region.y + index / region.width,
        );
        let Some(inside) = inside(x, y) else {
            continue;
        };
        count += usize::from(inside);
        for channel in 0..3 {
            let faded = 255.0 - (255.0 - f64::from(before[channel])) * stays;
            let due = if inside {
                f64::from(color[channel]) * opaque + faded * (1.0 - opaque)
            } else {
                faded
            };
            let is = f64::from(after[channel]);
            // Two bytes rounded on the way.
            assert!(
                (is - due).abs() <= 1.5,
                "{at}: {is}, not {due}, at {x}, {y}, inside {inside}"
            );
        }
    }
    count
}

/// Areas a native extension fills: over the artwork, faded, of
/// the tiles on the screen; in each copy of a repeat; on their own page alone; under a tried ink,
/// in the loupe, and beside the check's own overlay.
#[test]
fn an_extension_fills_areas() {
    let folder = Folder::new("extension-areas");
    let (mut bench, stub, _) = bench(&folder, "2x2", true);
    let (red, blue) = ([230, 20, 40], [10, 60, 240]);
    // Points; at a scale of 8 whole pixels, over the squares of the inks.
    let near = [3.0, 4.0, 20.0, 30.0];
    let segment = [[0.0, 0.0], [10.0, 10.0]];
    let lines = wire::Lines::new(vec![segment]);
    let state = Arc::new(Mutex::new(Filled {
        page: 1,
        shapes: rectangle(near),
        color: red,
        lines: lines.clone(),
    }));
    let guest = Box::new(Filler(Arc::clone(&state)));
    (bench.registrar.guest(Origin::BuiltIn, guest)).expect("it registers");
    points(&mut bench);
    let window = bench.window;
    let scale = 8.0;
    let from = stub.calls();
    zoom(&mut bench, scale);
    exact_waits(&mut bench, &stub, from);
    let in_near = move |scale: f64| {
        let [left, top, right, bottom] = near.map(|side| side * scale);
        move |x: u32, y: u32| {
            let (x, y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            Some((left..right).contains(&x) && (top..bottom).contains(&y))
        }
    };
    let area = ((near[2] - near[0]) * (near[3] - near[1]) * scale * scale) as usize;

    // 1. Over the rough picture, of its tiles.
    let (region, before) = seen(&bench);
    let calls = stub.calls();
    bench.run("check.pick", pick("filler.areas", true));
    bench.poll_until(|session| session.checked(window));
    assert_eq!(stub.calls(), calls, "no plate drawn anew");
    assert_eq!(bench.view().shown_k(), ROUGH_K, "of the rough tiles");
    let (now, after) = seen(&bench);
    assert_eq!(now, region);
    let count = filled_over("on", region, [&before, &after], red, in_near(scale));
    assert_eq!(count, area, "the whole area in view");

    // 7. The check's overlay beside its areas.
    let mut out = crate::Overlay::default();
    let check = bench.session.check(window).expect("the check on");
    check.overlay(&crate::PanelView::new(&bench.session, window), &mut out);
    let shapes: Vec<_> = out.marks.iter().map(|mark| &mark.shape).collect();
    assert_eq!(shapes, [&crate::Shape::Lines(lines)], "its lines");

    // 2. Another color: new composites alone, and not checked before they are shown.
    let composites = stub.composites();
    stub.composites_gated.store(true, Ordering::SeqCst);
    state.lock().unwrap().color = blue;
    for _ in 0..3 {
        bench.session.poll(&bench.jobs);
        assert!(!bench.session.checked(window), "the former color shown");
    }
    stub.composites_gated.store(false, Ordering::SeqCst);
    bench.poll_until(|session| {
        stub.open_composites();
        session.checked(window)
    });
    assert!(stub.composites() > composites, "composed anew");
    assert_eq!(stub.calls(), calls, "no plate for a color");
    let (_, after) = seen(&bench);
    filled_over("blue", region, [&before, &after], blue, in_near(scale));
    bench.drain(&stub);

    // 5. An ink's color tried, then taken: one picture. In black, for the stub subtracts in
    // sRGB and a trial multiplies in the wide RGB: the tints of a color part them.
    let ink = "PANTONE 485 C";
    let (_, own) = seen(&bench);
    bench.session.trial_start(window, ink);
    let color = crate::inks::DisplayColor::Rgb([0, 0, 0]);
    bench.session.trial_color(window, color);
    bench.drain(&stub);
    let (_, tried) = seen(&bench);
    bench.run(
        "ink.color.rgb",
        json!({ "ink": ink, "r": 0, "g": 0, "b": 0 }),
    );
    bench.session.trial_end(window);
    bench.drain(&stub);
    let (_, taken) = seen(&bench);
    assert!(tried != own, "the color tried shows");
    assert!(tried == taken, "tried and taken: the same pixels");

    // 6. The loupe, with the check off and on.
    bench.run("view.zoom.set", json!({ "scale": 1.0 }));
    to_corner(&mut bench.session, window, [false, false]);
    bench.drain(&stub);
    let to = bench.view().user_point([19.0, 20.0]).expect("on the page");
    bench.session.set_deeper(window, Some((to, None, 4)));
    let mut loupe = |on: bool| {
        bench.run("check.pick", pick("filler.areas", on));
        bench.drain(&stub);
        let shown = bench.session.deeper(window).expect("the loupe");
        (shown.ppi, shown.pictures)
    };
    let (_, before) = loupe(false);
    let (ppi, after) = loupe(true);
    let mut count = 0;
    assert_eq!(before.len(), after.len(), "the loupe's pictures");
    for (before, after) in before.iter().zip(&after) {
        assert_eq!(before.region, after.region, "the loupe's cells");
        let inside = in_near(f64::from(ppi) / 72.0);
        let pixels = [&before.rgba[..], &after.rgba[..]];
        count += filled_over("the loupe", after.region, pixels, blue, inside);
    }
    assert!(count > 0, "the area is in the loupe");
    bench.session.set_deeper(window, None);

    // 3. Under a repeat, in each copy.
    let wide = [100.0, 200.0, 300.0, 500.0];
    state.lock().unwrap().shapes = rectangle(wide);
    bench.run("repeat.on", json!({ "on": true }));
    bench.run("view.zoom.set", json!({ "scale": 0.25 }));
    bench.drain(&stub);
    let (region, after) = seen(&bench);
    let view = bench.view();
    let field = view.held.as_ref().expect("held").need.field;
    let repeat = (view.treatment.as_ref())
        .and_then(|of| of.repeat.clone())
        .expect("a repeat");
    let per = f64::from(view.ppi()) / 72.0;
    // Where a pixel of the field stands on the page, points from its top left; the page stands on
    // the raster's bottom row.
    let on_page = |x: u32, y: u32| {
        let of = |axis: usize, at: u32| (field.corner[axis] + i64::from(at)) as f64 + 0.5;
        let down = f64::from(field.sheet.1) - A4[1] * per;
        let at = [of(0, x) / per, (of(1, y) - down) / per];
        [0, 1].map(|axis| {
            let low = repeat.frame[axis];
            low + (at[axis] - low).rem_euclid(repeat.step[axis])
        })
    };
    // Copies stand at whole pixels: none at the area's edges is looked at.
    let edge = 2.0 / per;
    let inside = |x: u32, y: u32| {
        let at = on_page(x, y);
        let within =
            |by: f64| (0..2).all(|axis| (wide[axis] - by..wide[axis + 2] + by).contains(&at[axis]));
        (within(-edge) == within(edge)).then(|| within(0.0))
    };
    bench.run("check.pick", pick("filler.areas", false));
    bench.drain(&stub);
    let (_, before) = seen(&bench);
    let count = filled_over("repeat", region, [&before, &after], blue, inside);
    let one = (wide[2] - wide[0]) * (wide[3] - wide[1]) * per * per;
    assert!(count as f64 > 2.0 * one, "in several copies: {count}");
    bench.run("repeat.on", json!({ "on": false }));

    // 4. Shapes of page 2 on page 1, then on page 2, whose boxes are refused: faded alone.
    state.lock().unwrap().page = 2;
    for page in [1, 2] {
        bench.run("view.page.go", json!({ "page": page }));
        bench.drain(&stub);
        assert_eq!(matches!(bench.view().boxes, Some(Ok(_))), page == 1);
        let (region, before) = seen(&bench);
        bench.run("check.pick", pick("filler.areas", true));
        bench.drain(&stub);
        assert!(!bench.session.checked(window), "page {page}: not checked");
        let (_, after) = seen(&bench);
        let at = format!("page {page}");
        filled_over(&at, region, [&before, &after], blue, |_, _| Some(false));
        bench.run("check.pick", pick("filler.areas", false));
        bench.drain(&stub);
    }
}
