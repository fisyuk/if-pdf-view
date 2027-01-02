//! The deeper zoom's jobs on the fake engine. The box's calls are
//! told from the view's by their ppi: four times the view's.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ifpdf_view_drawing::{Region, TILE_SIDE, TileStore};
use serde_json::json;

use super::super::{Bench, Folder, Stub, ring_bench, to_corner};
use crate::session::Kind;
use crate::{CallRule, PagePoint, RestOrder};

const TIMES: u8 = 4;

/// A bench of one page at 0.8 with a disk store, its view drawn and at rest, its ring off; the
/// fake engine's gates are closed, and a call stopped comes back as stopped.
fn bench(name: &str) -> (Bench, Arc<Stub>, Folder, TileStore) {
    let (mut bench, stub, folder, store) = ring_bench(name, RestOrder::Sharp, 1 << 30);
    stub.mode.store(5, Ordering::SeqCst);
    bench.session.set_around(crate::Around::Off);
    bench.session.set_area(bench.window, 300.0, 300.0, 1.0);
    bench.run("view.zoom.set", json!({ "scale": 0.8 }));
    bench.drain(&stub);
    (bench, stub, folder, store.expect("a store"))
}

/// The point of the page under a place of the area.
fn under(bench: &Bench, at: [f64; 2]) -> PagePoint {
    bench.view().user_point(at).expect("on the page")
}

fn aim(bench: &mut Bench, at: [f64; 2]) -> bool {
    let to = Some((under(bench, at), None, TIMES));
    bench.session.set_deeper(bench.window, to)
}

fn deep_ppi(bench: &Bench) -> u32 {
    crate::view::ppi_of(bench.view().level() * f64::from(TIMES), false)
}

/// The engine's calls from `from` on: page, ppi, region, greatest k.
fn calls(stub: &Stub, from: usize) -> Vec<(usize, u32, Region, u8)> {
    let call = |index: usize| {
        let (page, ppi, region) = stub.call(index);
        (page, ppi, region, stub.max_k(index))
    };
    (from..stub.calls()).map(call).collect()
}

/// The cells of a call's region.
fn cells(region: Region) -> Vec<(u32, u32)> {
    let side = |start: u32, length: u32| start / TILE_SIDE..(start + length).div_ceil(TILE_SIDE);
    let columns = side(region.x, region.width);
    side(region.y, region.height)
        .flat_map(|row| columns.clone().map(move |column| (column, row)))
        .collect()
}

/// the same zoom, pan and rest with the box and without: the view's engine calls are the same
/// in the same order, and the box's of a place come after the last of them there, the sharp pass.
/// Then a pan, and an aim that left all its cells, each stop its call in flight, and new inks leave
/// it, the one call there is; and the ring is drawn whole after it, in either order of the rest.
#[test]
fn the_view_goes_first() {
    let run = |name: &str, deeper: bool| {
        let (mut bench, stub, _folder, _) = bench(name);
        // Longer than the quick pass takes: the rest before the sharp one is a gap to keep out of.
        let rest = Duration::from_millis(250);
        bench.session.set_rest(rest);
        let mut places = Vec::new();
        for (id, settings) in [
            ("view.zoom.set", json!({ "scale": 1.6 })),
            ("view.pan", json!({ "dx": -600.0, "dy": -500.0 })),
            ("view.pan", json!({ "dx": -20.0, "dy": -15.0 })),
            ("view.zoom.set", json!({ "scale": 2.3 })),
        ] {
            let from = stub.calls();
            bench.run(id, settings);
            let (start, mut quiet) = (crate::hang_tests::start(), 0);
            // As the window polls: the aim anew each round, the page going on under the pointer.
            // Until two polls in a row show no job running and no wake armed: the first may have
            // let go a wake that the second starts the work of.
            while quiet < 2 {
                if deeper {
                    aim(&mut bench, [150.0, 150.0]);
                }
                stub.open_all();
                bench.session.poll(&bench.jobs);
                let waits = bench.session.busy() || bench.session.wake_at().is_some();
                quiet = if waits { 0 } else { quiet + 1 };
                start.check("the place comes to its end");
                std::thread::sleep(Duration::from_millis(1));
            }
            let deep = deep_ppi(&bench);
            let (theirs, own): (Vec<_>, Vec<_>) = calls(&stub, from)
                .into_iter()
                .partition(|call| call.1 == deep);
            let all = calls(&stub, from);
            let last = all.iter().rposition(|call| call.1 != deep);
            let first = all.iter().position(|call| call.1 == deep);
            if deeper && let (Some(last), Some(first)) = (last, first) {
                assert!(last < first, "{id}: the box after the sharp pass");
            }
            // A pan may stay on the cells the box has; a zoom never does.
            assert!(deeper || theirs.is_empty());
            assert!(
                !deeper || id == "view.pan" || !theirs.is_empty(),
                "{id}: the box's calls"
            );
            places.push(own);
        }
        places
    };
    let (with, without) = (run("161-t-j1-a", true), run("161-t-j1-b", false));
    assert!(with.iter().any(|place| !place.is_empty()));
    assert_eq!(with, without, "the view's calls");

    // A pan stops its call, and the view's begins before that one is back; a call none of whose
    // cells is wanted stops too.
    let (mut bench, stub, _folder, _) = bench("161-t-j1-c");
    for pan in [true, false] {
        bench.run("view.zoom.set", json!({ "scale": 2.3 }));
        bench.drain(&stub);
        let deep = deep_ppi(&bench);
        let from = stub.calls();
        assert!(aim(
            &mut bench,
            if pan { [150.0, 150.0] } else { [20.0, 20.0] }
        ));
        bench.poll_until(|_| stub.calls() > from);
        assert_eq!(stub.call(from).1, deep);
        if pan {
            // Past the margin the view drew round its screen, or it would ask for nothing.
            to_corner(&mut bench.session, bench.window, [true, true]);
            bench.poll_until(|_| stub.calls() > from + 1);
            assert_ne!(stub.call(from + 1).1, deep, "the view's call");
        } else {
            aim(&mut bench, [280.0, 280.0]);
        }
        assert!(stub.canceled(from), "stopped, pan {pan}");
        bench.session.set_deeper(bench.window, None);
        bench.drain(&stub);
    }

    // New inks: its tiles are the same, so its call goes on, and no second one beside it.
    bench.run("view.zoom.set", json!({ "scale": 2.6 }));
    bench.drain(&stub);
    let (window, deep, from) = (bench.window, deep_ppi(&bench), stub.calls());
    assert!(aim(&mut bench, [150.0, 150.0]));
    bench.poll_until(|_| stub.calls() > from);
    for red in [200, 150, 100] {
        let composed = stub.composites();
        let substrate = json!({ "r": red, "g": 90, "b": 40 });
        bench.run("substrate.color.rgb", substrate);
        // The view composes its own picture anew, and is quiet again; a second call of the box
        // would hold the other worker, and the view would wait for it.
        bench.poll_until(|session| {
            let quiet = session.stops(window, Kind::Composite).is_empty();
            stub.calls() > from + 1 || (stub.composites() > composed && quiet)
        });
        for _ in 0..20 {
            bench.session.poll(&bench.jobs);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let theirs = calls(&stub, from);
    assert_eq!(theirs.len(), 1, "one call through the new inks: {theirs:?}");
    assert_eq!(theirs[0].1, deep);
    assert!(!stub.canceled(from), "it goes on");
    // Back from the page's corner, where the pan above left the view.
    bench.run("view.pan", json!({ "dx": 600.0, "dy": 600.0 }));
    bench.poll_until(|_| stub.calls() > from + 1);
    assert!(stub.canceled(from), "the view's ask still stops it");
    bench.session.set_deeper(bench.window, None);
    bench.drain(&stub);

    // The ring: as many of its calls as without the box, whichever goes first at rest.
    for order in [RestOrder::Sharp, RestOrder::Ring] {
        let ring = |deeper: bool| {
            let name = format!("161-t-j1-{}-{deeper}", order.name());
            let (mut bench, stub, _folder, _) = ring_bench(&name, order, 1 << 30);
            bench.run("view.zoom.set", json!({ "scale": 2.3 }));
            if deeper {
                aim(&mut bench, [260.0, 260.0]);
            }
            let deep = deep_ppi(&bench);
            if deeper && order == RestOrder::Sharp {
                // The box goes before the ring: while its first call runs no other starts.
                let begun = || calls(&stub, 0).iter().any(|call| call.1 == deep);
                let mut start = crate::hang_tests::start();
                while !begun() {
                    stub.open_all();
                    bench.session.poll(&bench.jobs);
                    if begun() {
                        break;
                    }
                    start.polled(&bench.session, "the box's call");
                    std::thread::sleep(Duration::from_millis(1));
                }
                let from = stub.calls();
                for _ in 0..20 {
                    bench.session.poll(&bench.jobs);
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert_eq!(calls(&stub, from), [], "beside the box's call");
            }
            bench.drain(&stub);
            let shown = bench.session.deeper(bench.window);
            let pictures = shown.map_or(0, |shown| shown.pictures.len());
            assert_eq!(pictures > 0, deeper, "{order:?}: the box to its end");
            assert!(
                !bench.view().shown_quick,
                "{order:?}: the sharp pass to its end"
            );
            let own = calls(&stub, 0).into_iter().filter(|call| call.1 != deep);
            own.flat_map(|(_, ppi, region, k)| {
                cells(region).into_iter().map(move |cell| (ppi, k, cell))
            })
            .collect::<HashSet<_>>()
        };
        assert_eq!(ring(true), ring(false), "{order:?}: the ring whole");
    }
}

/// the box sharp at four times, then two zoom-ins there: its cells are not asked of the
/// engine nor composed again, and what it lacks comes at k 1 first. At 0.8 the view's ppi is
/// rounded, so four times it is not the ppi of the zoom there.
#[test]
fn a_zoom_in_finds_the_tiles_of_the_box() {
    let (mut bench, stub, _folder, _) = bench("161-t-j2");
    bench.session.set_rough(false);
    bench.session.set_call_rule(CallRule::Tiles);
    let deep = deep_ppi(&bench);
    assert_ne!(deep, bench.view().ppi() * u32::from(TIMES));
    let from = stub.calls();
    aim(&mut bench, [150.0, 150.0]);
    bench.drain(&stub);
    let asked = calls(&stub, from);
    let sharp: HashSet<(u32, u32)> = (asked.iter())
        .filter(|call| call.1 == deep && call.3 > 1)
        .flat_map(|call| cells(call.2))
        .collect();
    assert!(!sharp.is_empty(), "sharp in the box");
    bench.session.set_deeper(bench.window, None);

    let (from, composed) = (stub.calls(), stub.composites());
    bench.run("view.zoom.in", json!({}));
    bench.run("view.zoom.in", json!({}));
    assert_eq!(bench.view().ppi(), deep);
    bench.drain(&stub);
    let asked = calls(&stub, from);
    assert_eq!(asked.first().map(|call| call.3), Some(1), "k 1 first");
    for (_, ppi, region, k) in asked {
        let again = cells(region).into_iter().any(|cell| sharp.contains(&cell));
        assert!(ppi != deep || !again, "asked again at k {k}: {region:?}");
    }
    for (key, _) in stub.composed_keys(composed) {
        let again = key.ppi == deep && sharp.contains(&(key.column, key.row));
        assert!(!again, "composed again: {key:?}");
    }
}

/// what a move costs, what a failure leaves, and what wakes the box.
#[test]
fn a_move_asks_nothing_and_a_rest_wakes() {
    // Out of reach first, so that no machine is too slow for what comes before it; then short.
    let (rest, short) = (Duration::from_secs(3600), Duration::from_millis(50));
    let (mut bench, stub, _folder, store) = bench("161-t-j3");
    bench.session.set_rest(rest);
    let deep = deep_ppi(&bench);

    // The quick tiles at once; the sharp ones wait for the last move's rest, and the loop is woken.
    let from = stub.calls();
    aim(&mut bench, [150.0, 150.0]);
    bench.drain(&stub);
    let quick = calls(&stub, from);
    assert!(
        quick.iter().all(|call| call.1 == deep && call.3 == 1),
        "{quick:?}"
    );
    assert!(!quick.is_empty());
    let (done, reads, rasters) = (
        stub.calls(),
        store.reads(),
        stub.rasters.load(Ordering::SeqCst),
    );
    let mut before = Instant::now();
    for step in 0..200 {
        before = Instant::now();
        let at = [
            150.0 + f64::from(step % 8) * 0.25,
            150.0 + f64::from(step % 5) * 0.25,
        ];
        assert!(!aim(&mut bench, at), "the same cells");
    }
    let after = Instant::now();
    assert!(!bench.session.busy(), "no job");
    assert_eq!((stub.calls(), store.reads()), (done, reads));
    assert_eq!(
        stub.rasters.load(Ordering::SeqCst),
        rasters,
        "no engine call"
    );
    let at = bench.session.wake_at().expect("a wake-up at the rest");
    assert!(
        before + rest <= at && at <= after + rest,
        "the last move and the rest"
    );
    bench.session.poll(&bench.jobs);
    assert!(!bench.session.busy(), "not before it");
    // The rest over since that poll: due until the next one, which asks.
    let over = Instant::now();
    bench.session.set_rest(over - (at - rest));
    assert_eq!(bench.session.wake_at(), Some(over), "the wake-up is due");
    bench.session.poll(&bench.jobs);
    assert!(!super::super::wakes_now(&bench.session), "once");
    bench.session.set_rest(short);
    bench.poll_until(|_| stub.calls() > done);
    assert!(stub.max_k(done) > 1, "the sharp cells");
    bench.drain(&stub);
    assert_eq!(bench.session.wake_at(), None, "nothing more to wait for");

    // A failed call leaves the view as it is and is not made again at the same cells.
    bench.run("view.zoom.set", json!({ "scale": 1.7 }));
    bench.drain(&stub);
    std::thread::sleep(short);
    bench.drain(&stub);
    stub.mode.store(2, Ordering::SeqCst);
    aim(&mut bench, [150.0, 150.0]);
    bench.drain(&stub);
    for _ in 0..3 {
        bench.session.poll(&bench.jobs);
        assert!(
            bench.session.stops(bench.window, Kind::Deeper).is_empty(),
            "asked again"
        );
    }
    assert_eq!(bench.session.wake_at(), None);
    assert_eq!(
        (bench.view().state(), bench.message()),
        (&crate::DrawState::Idle, None)
    );
    let shown = bench.session.deeper(bench.window).expect("the box stays");
    assert!(
        shown.pictures.is_empty(),
        "with the stretched picture alone"
    );
}
#[path = "map_tests.rs"]
mod map_tests;
