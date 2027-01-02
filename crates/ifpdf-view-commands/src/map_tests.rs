//! The map for the lens on the fake engine. The map's calls and the
//! lens's are at the lens's ppi, four times the view's; they are told apart by the job running.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ifpdf_view_drawing::{Own, TileStore};
use serde_json::json;

use super::super::super::{A4, Bench, Folder, Stub, pdf};
use super::{aim, calls, cells, deep_ppi};
use crate::map::MAP_KEPT_BYTES;
use crate::session::Kind;
use crate::session::held_frame::Finder;
use crate::{Around, Prepare, Pressure, RestOrder, SettingsTab};

/// A bench of `pages` A4 pages at 0.8 in an area of `side` × `side`, its tile cache of `bound`
/// over a disk store of 1 GiB in `folder`, the view drawn and at rest with the ring and the map
/// off; the fake engine's gates closed, a call stopped comes back as stopped.
fn bench_in(folder: &Path, pages: usize, side: f64, bound: u64) -> (Bench, Arc<Stub>) {
    let store = TileStore::open(&folder.join("tiles"), 1 << 30).unwrap();
    bench_over(folder, pages, side, bound, store)
}

/// [`bench_in`] over `store`.
fn bench_over(
    folder: &Path,
    pages: usize,
    side: f64,
    bound: u64,
    store: TileStore,
) -> (Bench, Arc<Stub>) {
    let path = folder.join("a.pdf");
    if !path.exists() {
        std::fs::write(&path, pdf(&vec![[595, 842]; pages])).unwrap();
    }
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    let cache = ifpdf_view_drawing::TileCache::new(bound, Some(store));
    // A later launch over the same folder is to find the tiles.
    bench.run("app.cache.free.disk", json!({ "on": false }));
    bench.session.set_tile_cache(cache);
    bench.session.set_ground(false);
    bench.session.set_area(bench.window, side, side, 1.0);
    bench.open(&path);
    let window = bench.window;
    bench.poll_until(|s| s.view(window).and_then(|v| v.document()).is_some());
    bench.drain(&stub);
    stub.mode.store(5, Ordering::SeqCst);
    bench.session.set_rest(Duration::from_millis(60));
    bench.run("view.zoom.set", json!({ "scale": 0.8 }));
    bench.drain(&stub);
    (bench, stub)
}

fn map_bench(name: &str) -> (Bench, Arc<Stub>, Folder) {
    let folder = Folder::new(name);
    let (bench, stub) = bench_in(&folder.0, 1, 300.0, 1 << 30);
    (bench, stub, folder)
}

/// Waits until every tile queued is on the disk: a tile is written on the store's own thread, and
/// the store's end drops the queued ones.
fn written(bench: &Bench) {
    let store = bench.session.tile_cache().store();
    store.expect("the store").settle();
}

/// The kinds of the jobs running.
fn kinds(bench: &Bench) -> Vec<Kind> {
    bench.session.running.iter().map(|job| job.kind).collect()
}

/// Polls as the window does, the lens aimed at `at` each round, labeling each engine call as it
/// comes by the jobs running then and opening it, until two polls in a row show no job running and
/// no wake armed (the first may have let go a wake that the second starts the work of): `v` the
/// view's, `r` the ring's, `l` the lens's, `m` the map's, `?` none alone.
fn rest(bench: &mut Bench, stub: &Stub, at: Option<[f64; 2]>) -> String {
    let (from, deep) = (stub.calls(), deep_ppi(bench));
    let mut labels = String::new();
    let (start, mut quiet) = (crate::hang_tests::start(), 0);
    while quiet < 2 {
        if let Some(at) = at {
            aim(bench, at);
        }
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(2));
        let kinds = kinds(bench);
        let alone = |kind: Kind, others: &[Kind]| {
            kinds.contains(&kind) && !others.iter().any(|other| kinds.contains(other))
        };
        while from + labels.len() < stub.calls() {
            let index = from + labels.len();
            labels.push(match stub.call(index).1 == deep {
                false if alone(Kind::Around, &[Kind::Plates, Kind::Map]) => 'r',
                false => 'v',
                true if alone(Kind::Map, &[Kind::Deeper]) => 'm',
                true if alone(Kind::Deeper, &[Kind::Map]) => 'l',
                true => '?',
            });
        }
        // Only those labeled go on: a call that came since the look above stays at its gate, and
        // its job among the running, until the next one tells whose it is.
        (0..from + labels.len()).for_each(|index| stub.open(index));
        stub.open_composites();
        let waits = bench.session.busy() || bench.session.wake_at().is_some();
        quiet = if waits { 0 } else { quiet + 1 };
        start.check(format_args!("the rest comes: {labels}"));
    }
    labels
}

/// Polls, opening every call so far and each later one not at the lens's ppi, until a map call
/// comes; its index, its gate closed.
fn map_call(bench: &mut Bench, stub: &Stub) -> usize {
    let (mut start, deep) = (crate::hang_tests::start(), deep_ppi(bench));
    stub.open_all();
    let opened = stub.calls();
    let map = |index: &usize| *index >= opened && stub.call(*index).1 == deep;
    loop {
        for index in (0..stub.calls()).filter(|index| !map(index)) {
            stub.open(index);
        }
        stub.open_composites();
        bench.session.poll(&bench.jobs);
        if let Some(index) = (opened..stub.calls()).find(map) {
            return index;
        }
        start.polled(&bench.session, "a map call comes");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The cells of the engine's calls at the lens's ppi from `from` on.
fn deep_cells(bench: &Bench, stub: &Stub, from: usize) -> HashSet<(u32, u32)> {
    let deep = deep_ppi(bench);
    (calls(stub, from).into_iter())
        .filter(|call| call.1 == deep)
        .flat_map(|call| cells(call.2))
        .collect()
}

/// The place of the area over the middle of `cell` of the raster at the lens's ppi.
fn over(bench: &Bench, cell: (u32, u32)) -> [f64; 2] {
    let view = bench.view();
    let per = f64::from(deep_ppi(bench)) / 72.0 / view.scale();
    let side = f64::from(ifpdf_view_drawing::TILE_SIDE);
    let middle = |index: u32| (f64::from(index) + 0.5) * side / per;
    let [x, y] = view.origin();
    [x + middle(cell.0), y + middle(cell.1)]
}

/// The pins' bytes of the session, and the cache's bound.
fn pinned(bench: &Bench) -> (u64, u64) {
    (
        bench.session.map_pinned,
        bench.session.tile_cache().stats().bound,
    )
}

/// After Clear the map is drawn again at the next rest, with the view where it stood. Defect: its plan,
/// done, stood for tiles that were gone. The bound holds none of them, or no call would show.
#[test]
fn the_map_comes_again_after_a_clear() {
    let folder = Folder::new("map-clear");
    let tile = u64::from(ifpdf_view_drawing::TILE_SIDE).pow(2);
    let (mut bench, stub) = bench_in(&folder.0, 1, 300.0, 16 * tile);
    bench.session.set_map(true);
    bench.run("view.zoom.set", json!({ "scale": 1.6 }));
    let from = stub.calls();
    rest(&mut bench, &stub, None);
    let mapped = deep_cells(&bench, &stub, from);
    assert!(!mapped.is_empty(), "the map is drawn");
    bench.run("app.cache.clear", json!({}));
    let from = stub.calls();
    rest(&mut bench, &stub, None);
    assert_eq!(deep_cells(&bench, &stub, from), mapped);
}

/// the map comes after all else of the view and the lens, gives way to their calls, and
/// keeps its place against the ring by the tool.
#[test]
fn the_map_comes_last() {
    // A zoom and a rest with the lens, the map on and off: the view's calls the same.
    let run = |name: &str, on: bool| {
        let (mut bench, stub, _folder) = map_bench(name);
        bench.session.set_map(on);
        bench.run("view.zoom.set", json!({ "scale": 1.6 }));
        let from = stub.calls();
        let labels = rest(&mut bench, &stub, Some([150.0, 150.0]));
        let deep = deep_ppi(&bench);
        let view: Vec<_> = calls(&stub, from)
            .into_iter()
            .filter(|call| call.1 != deep)
            .collect();
        (labels, view)
    };
    let (on, with) = run("161-t-m2-a", true);
    let (off, without) = run("161-t-m2-b", false);
    assert_eq!(with, without, "the view's calls");
    assert!(!off.contains('m'), "{off}");
    let first = on.find('m').expect("the map's calls");
    assert!(!on.contains('?'), "{on}");
    let last = |label: char| on.rfind(label).expect("{label}");
    assert!(last('v') < first && last('l') < first, "{on}");

    // A pan stops its call and the view's follows; new inks do not.
    let (mut bench, stub, _folder) = map_bench("161-t-m2-c");
    bench.session.set_map(true);
    bench.run("view.zoom.set", json!({ "scale": 1.6 }));
    let index = map_call(&mut bench, &stub);
    let deep = deep_ppi(&bench);
    bench.run("view.pan", json!({ "dx": -600.0, "dy": -500.0 }));
    bench.poll_until(|_| stub.calls() > index + 1);
    assert!(stub.canceled(index), "the pan stops the map's call");
    assert_ne!(stub.call(index + 1).1, deep, "the view's call follows");
    let index = map_call(&mut bench, &stub);
    let composed = stub.composites();
    bench.run("substrate.color.rgb", json!({ "r": 200, "g": 90, "b": 40 }));
    bench.poll_until(|session| {
        stub.composites() > composed
            && session
                .stops(session.windows()[0], Kind::Composite)
                .is_empty()
    });
    for _ in 0..20 {
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!stub.canceled(index), "new inks leave the map's call");
    assert_eq!(stub.calls(), index + 1, "no call beside it");
    bench.drain(&stub);

    // The lens at a place the map drew leaves its call; at one it did not, stops it.
    let (mut bench, stub, _folder) = {
        let folder = Folder::new("161-t-m2-d");
        let (bench, stub) = bench_in(&folder.0, 1, 600.0, 1 << 30);
        (bench, stub, folder)
    };
    bench.session.set_map(true);
    bench.run("view.zoom.set", json!({ "scale": 1.6 }));
    let first = map_call(&mut bench, &stub);
    let drawn: HashSet<(u32, u32)> = cells(stub.call(first).2).into_iter().collect();
    let index = map_call(&mut bench, &stub);
    let inside = (drawn.iter().copied())
        .find(|&(c, r)| {
            (c.saturating_sub(2)..c + 3).all(|column| {
                (r.saturating_sub(2)..r + 3).all(|row| drawn.contains(&(column, row)))
            })
        })
        .expect("a place inside the first piece");
    let at = over(&bench, inside);
    assert!(aim(&mut bench, at));
    for _ in 0..20 {
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!stub.canceled(index), "the lens inside the map");
    assert_eq!(stub.calls(), index + 1, "the lens asks nothing");
    let outside = cells(stub.call(index).2)[0];
    let at = over(&bench, outside);
    aim(&mut bench, at);
    bench.poll_until(|_| stub.calls() > index + 1);
    assert!(
        stub.canceled(index),
        "the lens outside the map stops its call"
    );
    bench.session.set_deeper(bench.window, None);
    bench.drain(&stub);

    // The ring: after the map with a measuring tool, before it with any other; never beside it.
    // The sharp pass first by the setting: `Auto` would choose by the calls' time, which the gates
    // set, and put the ring before the sharp pass, so before the map, on a slow machine.
    for measuring in [true, false] {
        let (mut bench, stub, _folder) = map_bench(&format!("161-t-m2-e-{measuring}"));
        bench.session.set_around(Around::One);
        bench.session.set_rest_order(RestOrder::Sharp);
        bench.session.set_map(true);
        bench.session.set_measuring(bench.window, measuring);
        bench.run("view.zoom.set", json!({ "scale": 1.6 }));
        let labels = rest(&mut bench, &stub, None);
        assert!(!labels.contains('?'), "{labels}");
        let (map, ring) = (labels.find('m'), labels.find('r'));
        let (last_map, last_ring) = (labels.rfind('m'), labels.rfind('r'));
        assert!(map.is_some() && ring.is_some(), "{labels}");
        if measuring {
            assert!(last_map < ring, "the map first: {labels}");
        } else {
            assert!(last_ring < map, "the ring first: {labels}");
        }
    }

    // A search due goes before the map: no map call while the search has a piece to draw
    // or a plate to read; when the map's first call comes, the search is done.
    let (mut bench, stub, _folder) = map_bench("161-t-m2-g");
    let trial = crate::session::counting::Trial::open("shop.tiles", "tiles");
    (bench.registrar.guest_module(Arc::new(trial.maker()))).unwrap();
    bench.registrar.give_points(&mut bench.session).unwrap();
    bench.session.set_map(true);
    bench.run("view.zoom.set", json!({ "scale": 1.6 }));
    bench.run("tiles.read", json!({}));
    let (window, from, mut start) = (bench.window, stub.calls(), crate::hang_tests::start());
    let mut searched = false;
    while !bench.view().map.in_flight {
        stub.open_all();
        bench.session.poll(&bench.jobs);
        searched |= kinds(&bench).contains(&Kind::Search);
        let due = bench.session.search_due(window) || bench.session.search_in_flight();
        assert!(!(bench.view().map.in_flight && due), "the map waits");
        if bench.view().map.in_flight {
            break;
        }
        start.polled(&bench.session, "the map comes");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(searched && stub.calls() > from, "the search drew");
    let far = bench.session.pass_far(window, Finder("tiles"));
    assert!(far.pages[0].next.is_none(), "its end before the map");
    bench.drain(&stub);

    // One look with the order Ring: the ring, the sharp pass, the lens, the map.
    let (mut bench, stub, _folder) = map_bench("161-t-m2-f");
    bench.session.set_around(Around::One);
    bench.session.set_rest_order(RestOrder::Ring);
    bench.session.set_map(true);
    bench.run("view.zoom.set", json!({ "scale": 1.6 }));
    let mut labels: Vec<char> = rest(&mut bench, &stub, Some([150.0, 150.0]))
        .chars()
        .collect();
    labels.dedup();
    assert_eq!(labels.into_iter().collect::<String>(), "vrvlm");
}

/// the map's tiles are the lens's: in memory, on disk past the pins, and in a later launch.
#[test]
fn the_lens_finds_the_map() {
    let folder = Folder::new("161-t-m3");
    let (mut bench, stub) = bench_in(&folder.0, 1, 300.0, 1 << 30);
    bench.session.set_map(true);
    let from = stub.calls();
    rest(&mut bench, &stub, None);
    let mapped = deep_cells(&bench, &stub, from);
    assert!(!mapped.is_empty(), "the map drew");
    let pins = bench.view().map.pins.len();
    assert_eq!(
        pins,
        mapped.len(),
        "every map tile pinned under a large bound"
    );
    // The middle of what it drew: the box there finds every cell, sharp, with no call.
    let middle = |cells: &HashSet<(u32, u32)>| {
        let mut sorted: Vec<_> = cells.iter().copied().collect();
        sorted.sort_unstable();
        sorted[sorted.len() / 2]
    };
    let place = over(&bench, middle(&mapped));
    let looked = |bench: &mut Bench, stub: &Stub, at: [f64; 2]| {
        let (from, composed) = (stub.calls(), stub.composites());
        assert!(aim(bench, at));
        bench.drain(stub);
        let deep = deep_ppi(bench);
        let asked = calls(stub, from);
        let keys: Vec<_> = stub
            .composed_keys(composed)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        assert!(!keys.is_empty(), "the box composed");
        assert!(
            keys.iter().all(|key| key.ppi == deep && key.k > 1),
            "sharp: {keys:?}"
        );
        bench.session.set_deeper(bench.window, None);
        asked
    };
    assert_eq!(
        looked(&mut bench, &stub, place),
        [],
        "the lens asks nothing"
    );

    // Two zoom-ins about the place: the view asks nothing of the mapped cells.
    let (from, deep) = (stub.calls(), deep_ppi(&bench));
    bench.run("view.zoom.in", json!({}));
    bench.run("view.zoom.in", json!({}));
    assert_eq!(bench.view().ppi(), deep, "the map's ppi");
    bench.drain(&stub);
    for (_, ppi, region, k) in calls(&stub, from) {
        let again = cells(region).iter().any(|cell| mapped.contains(cell));
        assert!(ppi != deep || !again, "asked again at k {k}: {region:?}");
    }
    written(&bench);
    drop(bench);

    // A later launch over the same store: the box at a mapped place reads the disk.
    let (mut later, stub) = bench_in(&folder.0, 1, 300.0, 1 << 30);
    assert_eq!(
        looked(&mut later, &stub, place),
        [],
        "the later launch reads the disk"
    );

    // A quarter of the cache's bound holds half the map's cells: the other half from the disk.
    let tile = 256 * 256 * 6;
    let half = Folder::new("161-t-m3-half");
    let bound = 4 * tile * (mapped.len() as u64 / 2);
    let (mut small, stub) = bench_in(&half.0, 1, 300.0, bound);
    small.session.set_map(true);
    let from = stub.calls();
    rest(&mut small, &stub, None);
    let drawn = deep_cells(&small, &stub, from);
    let pinned: HashSet<(u32, u32)> = small.view().map.pins.keys().copied().collect();
    assert!(pinned.len() < drawn.len(), "fewer pins than cells");
    let unpinned: HashSet<_> = drawn.difference(&pinned).copied().collect();
    let place = over(&small, middle(&unpinned));
    written(&small);
    let deep = deep_ppi(&small);
    let asked = looked(&mut small, &stub, place);
    assert!(
        asked.iter().all(|call| call.1 != deep),
        "from the disk: {asked:?}"
    );
}

/// the pins within a quarter of the bound, the disk within its share; a done map stays
/// done, a pan asks only for new cells; a zoom, pressure and Off release the pins; the kept
/// growth's bound stops the map.
#[test]
fn the_map_is_bounded_and_ends() {
    let tile = 256 * 256 * 6;
    let folder = Folder::new("161-t-m4");
    let (mut bench, stub) = bench_in(&folder.0, 1, 300.0, 16 * tile);
    bench.session.set_map(true);
    bench.run("view.zoom.set", json!({ "scale": 1.6 }));
    // The pins are watched for 400 ms at least, a window of observation, and until two polls in a
    // row show no job running and no wake armed, as in `rest`.
    let (begun, start, mut quiet) = (Instant::now(), crate::hang_tests::start(), 0);
    let from = stub.calls();
    while begun.elapsed() < Duration::from_millis(400) || quiet < 2 {
        stub.open_all();
        bench.session.poll(&bench.jobs);
        let waits = bench.session.busy() || bench.session.wake_at().is_some();
        quiet = if waits { 0 } else { quiet + 1 };
        let (pins, bound) = pinned(&bench);
        assert!(pins <= bound / 4, "{pins} over a quarter of {bound}");
        start.check("the state comes");
        std::thread::sleep(Duration::from_millis(1));
    }
    let drawn = deep_cells(&bench, &stub, from);
    let id = bench.view().document().unwrap();
    let bytes = bench.session.documents[&id].map_bytes;
    // Each call's box is its piece, a rectangle of cells: a byte a pixel of each plate.
    let plates = bench.view().held_tiles()[0].plates.len() as u64;
    let asked: u64 = (calls(&stub, from).into_iter())
        .filter(|call| call.1 == deep_ppi(&bench))
        .map(|call| u64::from(call.2.width) * u64::from(call.2.height) * plates)
        .sum();
    assert_eq!(bytes, asked, "every map tile to the disk");
    assert!(
        bench.view().map.pins.len() < drawn.len(),
        "past the quarter, the disk only"
    );

    // Done: ten polls more at its key start nothing; a pan by half a screen asks new cells only.
    let from = stub.calls();
    for _ in 0..10 {
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(5));
    }
    rest(&mut bench, &stub, None);
    assert_eq!(stub.calls(), from, "a done map plans nothing anew");
    bench.run("view.pan", json!({ "dx": -150.0, "dy": 0.0 }));
    rest(&mut bench, &stub, None);
    let again = deep_cells(&bench, &stub, from);
    assert!(
        !again.is_empty() && again.is_disjoint(&drawn),
        "only the cells not drawn"
    );

    // A zoom, memory pressure and Off release every pin.
    // Each at a scale of its own: the map pins what its calls draw, not what the disk holds.
    for (release, scale) in [("zoom", 1.2), ("pressure", 1.3), ("off", 1.4)] {
        bench.session.on_pressure(Pressure::Normal);
        bench.session.set_map(true);
        bench.run("view.zoom.set", json!({ "scale": scale }));
        rest(&mut bench, &stub, None);
        assert!(bench.session.map_pinned > 0, "{release}: pinned");
        match release {
            "zoom" => bench.run("view.zoom.set", json!({ "scale": 1.6 })),
            "pressure" => bench.session.on_pressure(Pressure::Warning),
            _ => bench.session.set_map(false),
        }
        bench.session.poll(&bench.jobs);
        assert_eq!(bench.session.map_pinned, 0, "{release}");
        assert!(bench.view().map.pins.is_empty(), "{release}");
        bench.drain(&stub);
    }

    // The disk share spent and no room for a pin: the map is done, ten polls start nothing.
    bench.session.on_pressure(Pressure::Normal);
    bench.session.set_map(true);
    if let Some(open) = bench.session.documents.get_mut(&id) {
        open.map_capped = true;
    }
    bench.session.map_pinned = 4 * tile;
    let from = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    rest(&mut bench, &stub, None);
    for _ in 0..10 {
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        deep_cells(&bench, &stub, from).is_empty(),
        "no room, no map"
    );

    // The kept growth's bound: the sum under it, but one call more as large as the largest so
    // far would pass it: no map, so the sum stays within the bound.
    bench.session.map_pinned = 0;
    if let Some(open) = bench.session.documents.get_mut(&id) {
        open.map_capped = false;
        open.map_grown = MAP_KEPT_BYTES - (1 << 20);
        open.map_grown_most = 2 << 20;
    }
    let from = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 2.3 }));
    rest(&mut bench, &stub, None);
    assert!(
        deep_cells(&bench, &stub, from).is_empty(),
        "a call that may pass the kept bound, no map"
    );

    // Two windows at rest, on two pages: one map call at a time, the pins of both within the
    // quarter, the front one's first.
    let two_pages = Folder::new("161-t-m4-two");
    let (mut bench, stub) = bench_in(&two_pages.0, 2, 300.0, 16 * tile);
    let one = bench.window;
    let two = bench.session.open_window();
    bench.session.set_area(two, 300.0, 300.0, 1.0);
    let path = two_pages.0.join("a.pdf");
    bench.run_in(two, "file.open", json!({ "path": path }));
    bench.poll_until(|s| s.view(two).and_then(|v| v.document()).is_some());
    bench.run_in(two, "view.page.next", json!({}));
    bench.run_in(two, "view.zoom.set", json!({ "scale": 1.6 }));
    bench.session.set_front(two);
    bench.session.set_map(true);
    bench.run("view.zoom.set", json!({ "scale": 1.6 }));
    // The pins are watched for 400 ms at least, a window of observation, and until two polls in a
    // row show no job running and no wake armed, as in `rest`.
    let (begun, start, mut quiet) = (Instant::now(), crate::hang_tests::start(), 0);
    let mut order = Vec::new();
    while begun.elapsed() < Duration::from_millis(400) || quiet < 2 {
        stub.open_all();
        bench.session.poll(&bench.jobs);
        let waits = bench.session.busy() || bench.session.wake_at().is_some();
        quiet = if waits { 0 } else { quiet + 1 };
        let maps: Vec<_> = [one, two]
            .into_iter()
            .filter(|w| {
                bench
                    .session
                    .view(*w)
                    .is_some_and(|view| view.map.in_flight)
            })
            .collect();
        assert!(maps.len() <= 1, "one map call at a time");
        order.extend(maps.first().filter(|w| order.last() != Some(*w)).copied());
        let (pins, bound) = pinned(&bench);
        assert!(
            pins <= bound / 4,
            "two windows: {pins} over a quarter of {bound}"
        );
        start.check("the state comes");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        order.first(),
        Some(&two),
        "the front window first: {order:?}"
    );
    assert!(order.contains(&one), "then the other: {order:?}");
}

/// the work at rest starts with no event after the poll that shows the full picture, by
/// that poll or by `wake_at`, the ring's and then the map's, and with the ring Off the map's.
#[test]
fn the_work_at_rest_starts_by_itself() {
    for around in [Around::One, Around::Off] {
        let (mut bench, stub, _folder) = map_bench(&format!("161-t-m5-{}", around.name()));
        bench.run("view.smoothing.set", json!({ "mode": "off" }));
        bench.drain(&stub);
        bench.session.set_around(around);
        bench.session.set_map(true);
        let rest = bench.session.rest;
        bench.run("view.zoom.set", json!({ "scale": 1.6 }));
        let deep = deep_ppi(&bench);
        let moved = Instant::now();
        let start = crate::hang_tests::start();
        let (mut ring, mut map) = (false, false);
        let mut seen = bench.woken.load(Ordering::SeqCst);
        let mut polled = false;
        // As the window's loop: a poll at a job's result or at `wake_at`, and none else; the
        // engine answers the view's calls only after the rest. A rest that ends between the poll and
        // the question is named after it.
        let mut held: Option<Instant> = None;
        while !(map && (ring || around == Around::Off)) {
            let woken = bench.woken.load(Ordering::SeqCst);
            // No poll comes any more: no wake is new, every job given has told, no instant is held.
            let told = woken as u64 >= bench.jobs.given();
            assert!(
                !(polled && woken == seen && told && held.is_none()),
                "{around:?}: the work at rest stalls (ring {ring}, map {map})"
            );
            let began = Instant::now();
            let due = held.is_some_and(|at| began >= at);
            if woken != seen || due || !polled {
                seen = woken;
                polled = true;
                held = held.filter(|_| !due);
                bench.session.poll(&bench.jobs);
                let wake = bench.session.wake_at();
                held = [held, wake].into_iter().flatten().min();
            }
            if moved.elapsed() > rest + Duration::from_millis(30) {
                stub.open_all();
            }
            let kinds = kinds(&bench);
            ring |= kinds.contains(&Kind::Around);
            map |= kinds.contains(&Kind::Map);
            assert!(
                !map || ring || around == Around::Off,
                "the ring before the map"
            );
            start.check(format_args!(
                "{around:?}: the work at rest stalls (ring {ring}, map {map})"
            ));
            std::thread::sleep(Duration::from_millis(1));
        }
        // The map's job is seen at its start; its engine call comes on a worker, with no poll.
        let asked = crate::hang_tests::start();
        while !calls(&stub, 0).iter().any(|call| call.1 == deep) {
            asked.check(format_args!("{around:?}: the map's call comes"));
            stub.open_all();
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// a rest over since the last poll wakes for the map.
#[test]
fn a_rest_over_since_the_last_poll_wakes_for_the_map() {
    let (mut bench, stub, _folder) = map_bench("rest-over-map");
    // The sharp pass first: it too waits for the rest.
    bench.session.set_rest(Duration::ZERO);
    bench.drain(&stub);
    bench.session.set_rest(Duration::from_secs(3600));
    bench.session.set_map(true);
    let begun = |session: &crate::Session| session.running.iter().any(|job| job.kind == Kind::Map);
    crate::session::tests::a_rest_unseen_wakes(&mut bench.session, &bench.jobs, begun);
    bench.session.set_map(false);
    bench.drain(&stub);
}

/// while another copy of the program has the cache's folder nothing is drawn ahead for it: no
/// ring, no level, no wait for one; the map stops where its pins are full, and the Memory tab tells of
/// the memory alone and looks again. Once the folder is free the store's wake is called, and the work
/// at rest goes on, the map's too, with the view as it was.
#[test]
fn a_shut_store_is_drawn_for_once_it_opens() {
    // The quarter for the pins holds any piece, of 64 tiles at most.
    let tile = 256 * 256 * 6;
    let bound = 4 * 100 * tile;
    let folder = Folder::new("two-copies");
    let tiles = folder.0.join("tiles");
    let woken = Arc::new(AtomicBool::new(false));
    let copy = || {
        let woken = Arc::clone(&woken);
        let own = Own {
            lets_go: Duration::from_secs(60),
            again: Duration::from_millis(2),
            wake: Arc::new(move || woken.store(true, Ordering::SeqCst)),
        };
        TileStore::open_own(&tiles, 1 << 30, own).unwrap()
    };
    let other = copy();
    let store = copy();
    assert!(store.shut());
    let (mut bench, stub) = bench_over(&folder.0, 1, 800.0, bound, store.clone());
    bench.session.set_around(Around::One);
    bench.session.set_prepare(Prepare::Open);
    bench.session.set_map(true);
    bench.open(&folder.file("b.pdf", &pdf(&[[595, 842]; 2])));
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 1.6 }));
    let line = |bench: &Bench| {
        let content = bench.session.settings_content(SettingsTab::Memory, None);
        format!("{content:?}").contains("settings-in-use-memory")
    };
    let of = |bench: &Bench| {
        let open = &bench.session.documents[&bench.view().document().unwrap()];
        (open.around_bytes, open.prepare_bytes, open.map_bytes)
    };
    // The first piece has its room; for the next one a tile is left, as if the pins were full.
    let first = map_call(&mut bench, &stub);
    bench.session.map_pinned = bound / 4;
    stub.open(first);
    rest(&mut bench, &stub, None);
    assert!(!bench.view().map.pieces.is_empty(), "more to draw");
    bench.session.map_pinned = bound / 4 - tile;

    rest(&mut bench, &stub, None);
    let view = bench.view();
    assert!(view.map.pieces.is_empty(), "no room for the next one");
    assert!(view.around.key.is_none(), "no ring");
    assert!(view.prepare.waits.is_none() && view.prepare.done.is_empty());
    assert!(view.prepare.level.is_none(), "no level");
    assert_eq!(of(&bench), (0, 0, 0));
    let pins: HashSet<_> = view.map.pins.keys().copied().collect();
    let before = deep_cells(&bench, &stub, 0);
    assert!(!pins.is_empty() && pins == before, "one piece, pinned");
    assert!(line(&bench) && bench.session.disk_settling());
    assert!(!woken.load(Ordering::SeqCst));

    let (from, seen) = (stub.calls(), bench.view().origin());
    drop(other);
    let start = crate::hang_tests::start();
    while !woken.load(Ordering::SeqCst) {
        start.check("the store's wake");
        std::thread::sleep(Duration::from_millis(1));
    }
    rest(&mut bench, &stub, None);
    written(&bench);
    let (_, level, map) = of(&bench);
    assert!(level > 0 && map > 0, "{level} {map}");
    assert!(bench.view().around.key.is_some(), "the ring");
    assert_eq!(bench.view().origin(), seen, "the view did not move");
    let more = deep_cells(&bench, &stub, from);
    assert!(!more.is_empty() && more.is_disjoint(&pins));
    // The names of the tiles at the map's ppi, in the revision's folder, the document's.
    let inside = |folder: PathBuf| {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        entries.map(|entry| entry.path()).collect::<Vec<_>>()
    };
    let documents = inside(tiles.clone()).into_iter().flat_map(inside);
    let names = documents
        .flat_map(inside)
        .map(|path| path.display().to_string());
    let deep = format!("-1-{}-", deep_ppi(&bench));
    let held = names.filter(|name| name.ends_with(".tile") && name.contains(&deep));
    assert_eq!(held.count(), more.len(), "the map's tiles");
    assert!(!line(&bench) && !bench.session.disk_settling());
}
