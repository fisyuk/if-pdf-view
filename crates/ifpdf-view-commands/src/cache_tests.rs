//! The Memory Cache and the Disk Cache of Settings: what a machine
//! offers, what a stored choice works as, and what the caches let go of.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use ifpdf_view_drawing::{
    FREED_AT_ONCE, Plate, Region, TILE_DISK_BYTES, Tile, TileCache, TileKey, TileStore, ViewImage,
};
use serde_json::{Value, json};

use super::{A4, Bench, Folder, Stub, choices, pdf};
use crate::arrangement::NO_TILE_MEMORY;
use crate::session::JobStop;
use crate::session::barcodes::User;
use crate::session::held_frame::Finder;
use crate::{Arrangement, Content, DisplayColor, Pressure, SettingsTab, Text, WindowId};

const GIB: u64 = 1 << 30;

/// A bench whose machine has `memory` GiB.
fn machine(memory: Option<u64>) -> Bench {
    let mut bench = Bench::new(Stub::new(A4, false), 1);
    bench.session.set_machine_memory(memory.map(|n| n * GIB));
    bench
}

/// The Memory Cache's row: the MiB offered, the chosen one, the note's figure.
fn memory_row(bench: &Bench) -> (Vec<u32>, Option<u32>, Option<String>) {
    let content = bench.session.settings_content(SettingsTab::Memory, None);
    let (options, chosen) = choices(&content)[0].clone();
    let offered: Vec<u32> = (options.iter())
        .map(|run| u32::try_from(run.settings["mib"].as_u64().unwrap()).unwrap())
        .collect();
    let Content::List(rows) = content else {
        panic!("a list");
    };
    let note = match rows.into_iter().next() {
        Some(Content::Setting { note, .. }) => note,
        other => panic!("{other:?}"),
    };
    let figure = note.and_then(|note| match note.text().clone() {
        Text::Message { args, .. } => Some(args[0].1.clone()),
        Text::Plain(none) if none.is_empty() => None,
        other => panic!("{other:?}"),
    });
    (offered.clone(), chosen.map(|at| offered[at]), figure)
}

/// A plane of `bytes` samples, the first of them laid: an empty one holds none of its bytes.
fn plane(bytes: usize) -> Vec<u8> {
    let mut samples = vec![0; bytes];
    samples[0] = 1;
    samples
}

/// what machines of 8, 16, 32, 128 and 512 GB and of unknown memory offer, and what no
/// choice, a stored Unlimited (0) and a stored 16 GB work as there: the row's choice and note and
/// the cache's bound; the stored value stays.
#[test]
fn a_machine_offers_what_fits_its_memory() {
    let to_4: &[u32] = &[512, 1024, 2048, 4096];
    let and = |more: &[u32]| [to_4, more].concat();
    // Memory; offered; of no choice, 0 and 16384 the choice in effect and the bound in GiB.
    let machines = [
        (Some(8), and(&[]), [(1024, 1), (4096, 4), (4096, 4)]),
        (Some(16), and(&[0]), [(0, 8), (0, 8), (0, 8)]),
        (Some(32), and(&[8192, 0]), [(0, 16), (0, 16), (0, 16)]),
        (
            Some(128),
            and(&[8192, 16384, 0]),
            [(0, 64), (0, 64), (16384, 16)],
        ),
        (
            Some(512),
            and(&[8192, 16384, 0]),
            [(0, 256), (0, 256), (16384, 16)],
        ),
        (None, and(&[]), [(1024, 1), (4096, 4), (4096, 4)]),
    ];
    for (memory, offered, works) in machines {
        for (stored, (choice, bound)) in [NO_TILE_MEMORY, 0, 16384].into_iter().zip(works) {
            let at = format!("{stored} stored on {memory:?} GB");
            let mut bench = machine(memory);
            bench.session.set_start_arrangement(Arrangement {
                tile_memory_mib: stored,
                ..Arrangement::defaults(&[])
            });
            let figure = (choice == 0).then(|| bound.to_string());
            let row = (offered.clone(), Some(choice), figure);
            assert_eq!(memory_row(&bench), row, "{at}");
            assert_eq!(bench.session.tile_cache().bound(), bound * GIB, "{at}");
            let kept = bench.session.start_arrangement().tile_memory_mib;
            assert_eq!(kept, stored, "{at}: it stays stored");
        }
    }
}

/// a form of the last builds with no Memory Cache in it, and an older one, which held the
/// former default 1024 with no choice made, take the machine's default; a chosen one reads as it
/// was. From now on every choice is stored, 1 GB and Unlimited too, and reads back.
#[test]
fn a_memory_choice_is_told_from_none() {
    let form = |change: &dyn Fn(&mut serde_json::Map<String, serde_json::Value>)| {
        let text = Arrangement::defaults(&[]).to_json();
        let mut form: serde_json::Value = serde_json::from_str(&text).unwrap();
        change(form.as_object_mut().unwrap());
        let read = Arrangement::from_json(&form.to_string()).unwrap();
        read.merge(&[]).tile_memory_mib
    };
    assert_eq!(form(&|_| {}), NO_TILE_MEMORY, "no choice");
    let older = |mib: u32| {
        form(&|form| {
            form.remove("choices_only_all");
            form.insert("tile_memory_mib".into(), json!(mib));
        })
    };
    assert_eq!(older(1024), NO_TILE_MEMORY, "the former default");
    assert_eq!(older(2048), 2048);

    let mut bench = machine(Some(128));
    for mib in crate::TILE_MEMORY_MIB {
        bench.run("app.cache.memory", json!({ "mib": mib }));
        let written = bench.session.start_arrangement().to_json();
        let form: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(form.get("tile_memory_mib"), Some(&json!(mib)));
        let read = Arrangement::from_json(&written).unwrap().merge(&[]);
        assert_eq!(read.tile_memory_mib, mib);
    }
}

/// the commands take every size of their lists, applied at once in bytes, and refuse any
/// other, which changes nothing.
#[test]
fn the_cache_commands_take_their_sizes_alone() {
    let folder = Folder::new("107-t-a3");
    let store = TileStore::open(&folder.0, TILE_DISK_BYTES).expect("the store opens");
    let mut bench = machine(Some(128));
    let cache = TileCache::new(GIB, Some(store.clone()));
    bench.session.set_tile_cache(cache.clone());
    for (mib, bound) in [
        (512, GIB / 2),
        (1024, GIB),
        (2048, 2 * GIB),
        (4096, 4 * GIB),
        (8192, 8 * GIB),
        (16384, 16 * GIB),
        (0, 64 * GIB),
    ] {
        bench.run("app.cache.memory", json!({ "mib": mib }));
        assert_eq!(cache.bound(), bound, "{mib} MiB");
    }
    for gib in [1, 4, 16, 64] {
        bench.run("app.cache.disk", json!({ "gib": gib }));
        assert_eq!(store.bound(), gib * GIB, "{gib} GiB");
    }
    for (id, settings) in [
        ("app.cache.memory", json!({ "mib": 3000 })),
        ("app.cache.memory", json!({ "mib": 32768 })),
        ("app.cache.memory", json!({ "mib": NO_TILE_MEMORY })),
        ("app.cache.disk", json!({ "gib": 0 })),
        ("app.cache.disk", json!({ "gib": 256 })),
    ] {
        let before = (cache.bound(), store.bound());
        assert!(bench.try_run(id, settings.clone()).is_err(), "{settings}");
        assert_eq!((cache.bound(), store.bound()), before, "{settings}");
    }
}

/// Opens `path` in `window` of 800 × 600 and draws it.
fn show(bench: &mut Bench, stub: &Stub, window: WindowId, path: &Path) {
    bench.session.set_area(window, 800.0, 600.0, 1.0);
    let path = json!({ "path": path.to_str().unwrap() });
    bench.run_in(window, "file.open", path);
    bench.drain(stub);
}

/// a document's tiles leave the memory cache with its last window: not while another window
/// shows it or a file of the same content, never those of another document; so does what is known
/// of its pages; another document opened in its window closes it too. The disk store keeps its
/// tiles, and the file opened again is drawn from them.
#[test]
fn a_closed_document_leaves_the_memory_cache() {
    let folder = Folder::new("107-t-b1");
    let one = folder.file("one.pdf", &pdf(&[[595, 842]]));
    let copy = folder.file("copy.pdf", &pdf(&[[595, 842]]));
    let other = folder.file("other.pdf", &pdf(&[[595, 842], [595, 842]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 1);
    let store = TileStore::open(&folder.0.join("tiles"), TILE_DISK_BYTES).expect("the store opens");
    let cache = TileCache::new(GIB, Some(store.clone()));
    bench.run("app.cache.free.disk", json!({ "on": false }));
    bench.session.set_tile_cache(cache.clone());
    let tiles = |cache: &TileCache| cache.stats().tiles;

    let fourth = bench.window;
    show(&mut bench, &stub, fourth, &other);
    let others = tiles(&cache);
    let [first, second, third] = [&one, &one, &copy].map(|path| {
        let window = bench.session.open_window();
        show(&mut bench, &stub, window, path);
        window
    });
    let all = tiles(&cache);
    assert!(others > 0 && all > others, "{others} of {all}");
    let id = bench.session.views[&first].document.unwrap();
    let document = bench.session.documents[&id].document.clone();
    let drawn = bench.session.views[&first].drawn();
    assert!(cache.notes(&document, 1, &drawn).is_some());

    bench.session.close_window(first);
    assert_eq!(tiles(&cache), all, "another window shows it");
    bench.session.close_window(second);
    assert_eq!(tiles(&cache), all, "a file of the same content is open");
    bench.session.close_window(third);
    assert_eq!(tiles(&cache), others, "the other document's alone");
    assert!(cache.notes(&document, 1, &drawn).is_none());
    assert_eq!(bench.session.documents.len(), 1);

    store.settle();
    let (calls, reads) = (stub.calls(), store.reads());
    show(&mut bench, &stub, fourth, &one);
    assert!(store.reads() > reads, "drawn from the disk");
    assert_eq!(stub.calls(), calls, "no call of the engine");
    bench.session.close_window(fourth);
    let stats = cache.stats();
    let none = (stats.tiles, stats.bytes);
    assert_eq!(none, (0, 0), "nor a tile of the one it replaced");
}

/// a tile drawn by a call in flight as its document closed does not stay in the memory
/// cache; those of the document opened again do.
#[test]
fn a_tile_after_the_close_does_not_stay() {
    let folder = Folder::new("107-t-b2");
    let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 1);
    let window = bench.window;
    show(&mut bench, &stub, window, &path);
    let calls = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.poll_until(|_| stub.calls() > calls);
    let cache = bench.session.tile_cache().clone();
    bench.session.close_window(window);
    assert!(stub.shut(calls), "the call is in flight");
    assert_eq!(cache.stats().tiles, 0);
    bench.release(&stub, calls);
    assert_eq!(cache.stats().tiles, 0, "the late tiles");
    let window = bench.session.open_window();
    show(&mut bench, &stub, window, &path);
    assert!(cache.stats().tiles > 0, "opened again");
}

/// under Unlimited the tiles' bound is what the documents' kept stores leave of the half of
/// the memory, followed at each poll; a size chosen is the tiles' own.
#[test]
fn unlimited_is_shared_with_the_kept_stores() {
    let folder = Folder::new("107-t-b3");
    let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 1);
    bench.session.set_machine_memory(Some(128 * GIB));
    let window = bench.window;
    show(&mut bench, &stub, window, &path);
    let id = bench.session.views[&window].document.unwrap();
    let kept = bench.session.documents[&id].kept.clone();
    let cache = bench.session.tile_cache().clone();
    for megabytes in [40, 60] {
        kept.clear();
        ifpdf_view_drawing::testing::fill_kept(&kept, megabytes * 1_000_000);
        bench.session.poll(&bench.jobs);
        assert_eq!(cache.bound(), 64 * GIB - megabytes * 1_000_000);
    }
    for (held, bound) in [(63 * GIB, GIB), (64 * GIB, GIB), (200 * GIB, GIB)] {
        bench.session.fit_tile_memory(held);
        assert_eq!(cache.bound(), bound, "{held} held leaves the tiles 1 GiB");
    }
    bench.run("app.cache.memory", json!({ "mib": 8192 }));
    bench.session.poll(&bench.jobs);
    assert_eq!(cache.bound(), 8 * GIB);
    kept.clear();
    bench.run("app.cache.memory", json!({ "mib": 0 }));
    assert_eq!(cache.bound(), 64 * GIB);

    // The finders' store beside the document's.
    let open = bench.session.documents.get_mut(&id).unwrap();
    let user = User::Finder(Finder::BARCODES);
    let finders = open.codes.own_store(user, &open.document, 80_000_000);
    ifpdf_view_drawing::testing::fill_kept(&finders, 70_000_000);
    ifpdf_view_drawing::testing::fill_kept(&kept, 40_000_000);
    bench.session.poll(&bench.jobs);
    assert_eq!(cache.bound(), 64 * GIB - 110_000_000);

    // The bytes of its file, once it counts as a long one.
    bench.session.file_shares.set_least(0);
    bench.session.poll(&bench.jobs);
    let file = bench.session.documents[&id].document.bytes();
    assert_eq!(cache.bound(), 64 * GIB - 110_000_000 - file);
}

/// The bytes of a view's pictures by its own fields, each buffer once, whether two of them hold one,
/// and which hold any: the shown, a pass's, the ground's, the overview's, the deeper zoom's, the
/// trial's spare.
fn pictures_of(view: &crate::View) -> (u64, bool, [bool; 6]) {
    let of = |images: Vec<&Arc<ViewImage>>| {
        let of = |image: &&Arc<ViewImage>| (image.rgba.as_ptr(), image.rgba.len());
        images.iter().map(of).collect::<Vec<_>>()
    };
    let passes = view.partial.iter();
    let holders = [
        of(view.shown.iter().collect()),
        of(passes
            .flat_map(|p| p.pictures.values().chain(p.stands.values()))
            .collect()),
        of(view.ground.image.iter().collect()),
        of(view
            .overview
            .iter()
            .map(|overview| &overview.image)
            .collect()),
        of(view.deeper.images().collect()),
        (view.trial.iter().flat_map(|trial| &trial.spare))
            .map(|spare| (spare.rgba.as_ptr(), spare.rgba.len()))
            .collect(),
    ];
    let hold = holders.each_ref().map(|buffers| !buffers.is_empty());
    let all: Vec<_> = holders.concat();
    let once: HashMap<_, _> = all.iter().copied().collect();
    let bytes = once.values().map(|bytes| *bytes as u64).sum();
    (bytes, once.len() < all.len(), hold)
}

/// Each holder of the pictures is counted, and a picture two of them hold once; the pieces a window
/// told of go with it.
#[test]
fn every_holder_is_counted_once() {
    let (mut bench, stub, _folder) = super::small_bench("memory-holders", &pdf(&[[595, 842]]));
    let w = bench.window;
    let (mut shared, mut held) = (false, [false; 6]);
    let mut look = |bench: &Bench, at: &str| {
        let (bytes, twice, hold) = pictures_of(bench.view());
        assert_eq!(bench.session.memory().pictures, bytes, "{at}");
        shared |= twice;
        for (held, hold) in held.iter_mut().zip(hold) {
            *held |= hold;
        }
    };
    look(&bench, "fit");
    // The ground takes the picture it bridges to by its `Arc`.
    let view = bench.session.views.get_mut(&w).expect("a view");
    let own = std::mem::replace(&mut view.ground.image, view.shown.clone());
    look(&bench, "a picture held twice");
    let view = bench.session.views.get_mut(&w).expect("a view");
    view.ground.image = own;
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    bench.session.poll(&bench.jobs);
    look(&bench, "zoomed");
    bench.poll_until(|s| s.view(w).is_some_and(|view| view.partial.is_some()));
    look(&bench, "a pass under way");
    bench.drain(&stub);
    let at = bench
        .view()
        .user_point([400.0, 300.0])
        .expect("on the page");
    bench.session.set_deeper(w, Some((at, None, 2)));
    bench.drain(&stub);
    look(&bench, "the deeper zoom");
    bench.session.set_deeper(w, None);
    bench.session.trial_start(w, "Cyan");
    for tried in [[0, 128, 0], [0, 255, 0]] {
        bench.session.trial_color(w, DisplayColor::Rgb(tried));
        bench.drain(&stub);
        look(&bench, "a color tried");
    }
    assert_eq!(
        (shared, held),
        (true, [true; 6]),
        "a state without its picture"
    );

    // The trial's bases, four words of two bytes a pixel, by the sides of their regions.
    let composites = bench.session.memory().composites;
    let view = bench.session.views.get_mut(&w).expect("a view");
    let bases = std::mem::take(&mut view.trial.as_mut().expect("a trial").bases);
    let pixels = |region: Region| u64::from(region.width) * u64::from(region.height);
    let words: u64 = bases.values().map(|base| 8 * pixels(base.region)).sum();
    assert!(words > 0, "a trial without a base");
    let without = bench.session.memory().composites;
    assert_eq!(composites - without, words, "the trial's bases");

    bench.session.set_window_bytes(w, 3 << 18);
    bench.session.set_window_bytes(WindowId(u64::MAX), 1);
    assert_eq!(bench.session.memory().window, 3 << 18);
    bench.session.close_window(w);
    let memory = bench.session.memory();
    assert_eq!(
        (memory.window, memory.pictures, memory.composites),
        (0, 0, 0)
    );
}

/// under Unlimited, the cache at its bound, a kept store that grew takes tiles
/// from it at the next poll, and the reclaim hook is not called: it would purge at each poll.
#[test]
fn a_poll_evicts_without_a_reclaim() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SIDE: u32 = 8192;
    const TILE: u64 = 64 << 20;
    let folder = Folder::new("115-poll");
    let path = folder.file("a.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 1);
    let cache = TileCache::new(GIB, None);
    bench.session.set_tile_cache(cache.clone());
    // A share of 17 such tiles: over the least the tiles keep, small enough for a test to fill.
    bench.session.unlimited = Some(17 * TILE);
    let window = bench.window;
    show(&mut bench, &stub, window, &path);
    let id = bench.session.views[&window].document.unwrap();
    let kept = bench.session.documents[&id].kept.clone();
    bench.session.poll(&bench.jobs);
    for column in 0..18 {
        // Zeros but the first, which the system gives without memory of their own until written.
        drop::<Arc<Tile>>(cache.put(Tile {
            key: TileKey {
                hash: [7; 32],
                options: 0,
                page: 1,
                ppi: 72,
                k: 1,
                column,
                row: 0,
            },
            region: Region {
                x: 0,
                y: 0,
                width: SIDE,
                height: SIDE,
            },
            plates: vec![Plate::new("", None, plane(TILE as usize))],
            lines: None,
            ring: None,
            free: false,
        }));
    }
    let full = cache.stats();
    assert!(full.bytes + TILE > full.bound, "the cache at its bound");

    let reclaims = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&reclaims);
    bench.session.set_reclaim(Some(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    })));
    ifpdf_view_drawing::testing::fill_kept(&kept, TILE);
    bench.session.poll(&bench.jobs);
    let after = cache.stats();
    assert_eq!(after.bound, full.bound - TILE, "the store's growth");
    assert!(after.tiles < full.tiles, "tiles were let go");
    assert_eq!(reclaims.load(Ordering::SeqCst), 0, "with no reclaim");
}

/// a warning of memory pressure leaves 1 GiB of the tiles, the latest used, once: the bound
/// stays, and the tiles drawn after it are kept past 1 GiB.
#[test]
fn a_warning_shrinks_the_memory_cache_once() {
    const SIDE: u32 = 8192;
    const TILE: u64 = 64 << 20;
    let mut bench = Bench::new(Stub::new(A4, false), 1);
    let cache = TileCache::new(4 * GIB, None);
    bench.session.set_tile_cache(cache.clone());
    let key = |column| TileKey {
        hash: [7; 32],
        options: 0,
        page: 1,
        ppi: 72,
        k: 1,
        column,
        row: 0,
    };
    // Zeros but the first, which the system gives without memory of their own until written.
    let put = |column| {
        let region = Region {
            x: 0,
            y: 0,
            width: SIDE,
            height: SIDE,
        };
        let samples = plane(TILE as usize);
        let plates = vec![Plate::new("", None, samples)];
        drop::<Arc<Tile>>(cache.put(Tile {
            key: key(column),
            region,
            plates,
            lines: None,
            ring: None,
            free: false,
        }));
    };
    (0..20).for_each(put);
    bench.session.on_pressure(Pressure::Warning);
    let stats = cache.stats();
    assert_eq!((stats.bytes, stats.bound), (GIB, 4 * GIB));
    assert!(
        !cache.contains(&key(3)) && cache.contains(&key(4)),
        "the oldest went"
    );
    (20..24).for_each(put);
    bench.session.on_pressure(Pressure::Warning);
    assert_eq!(cache.stats().bytes, 20 * TILE);
}

/// closing or replacing a document drops off the UI thread strictly before `reclaim`;
/// pressure rises, cache-bound reductions, and `app.cache.clear` invoke `reclaim` after dropping
/// evicted tiles, while a repeated non-rising pressure does not.
#[test]
fn closing_a_document_drops_off_thread_and_triggers_reclaim_after_drop() {
    use std::sync::{Mutex, Weak, mpsc};
    use std::thread::ThreadId;
    use std::time::Duration;

    const SIDE: u32 = 8192;
    const TILE: u64 = 64 << 20;
    const TIMEOUT: Duration = Duration::from_secs(5);

    let folder = Folder::new("111-t2");
    let one = folder.file("one.pdf", &pdf(&[[595, 842]]));
    let other = folder.file("other.pdf", &pdf(&[[595, 842], [595, 842]]));
    let stub = Stub::new(A4, false);
    let mut bench = machine(Some(128));
    let cache = TileCache::new(4 * GIB, None);
    bench.session.set_tile_cache(cache.clone());

    let watched: Arc<Mutex<Option<Weak<Tile>>>> = Arc::new(Mutex::new(None));
    let (tx, rx) = mpsc::channel::<(ThreadId, Option<usize>)>();
    let watched_hook = Arc::clone(&watched);
    bench.session.set_reclaim(Some(Arc::new(move || {
        let strong = watched_hook
            .lock()
            .expect("watched lock")
            .as_ref()
            .map(Weak::strong_count);
        let _ = tx.send((std::thread::current().id(), strong));
    })));
    let main_thread = std::thread::current().id();

    let put_tile = |hash: [u8; 32], column: u32, size: usize| -> Weak<Tile> {
        let tile = cache.put(Tile {
            key: TileKey {
                hash,
                options: 0,
                page: 1,
                ppi: 72,
                k: 1,
                column,
                row: 0,
            },
            region: Region {
                x: 0,
                y: 0,
                width: SIDE,
                height: SIDE,
            },
            plates: vec![Plate::new("", None, plane(size))],
            lines: None,
            ring: None,
            free: false,
        });
        let weak = Arc::downgrade(&tile);
        drop(tile);
        weak
    };

    // Axis 1: close_window (last window) drops tiles off-thread strictly before reclaim.
    let window = bench.window;
    show(&mut bench, &stub, window, &one);
    let id = bench.session.views[&window].document.unwrap();
    let one_hash = bench.session.documents[&id].document.hash();
    *watched.lock().expect("watched lock") = Some(put_tile(one_hash, 999, 1024));
    bench.session.close_window(window);
    let (thread, strong) = rx
        .recv_timeout(TIMEOUT)
        .expect("close_window should trigger reclaim");
    assert_ne!(thread, main_thread, "close_window should drop off-thread");
    assert_eq!(strong, Some(0), "tiles must be dropped before reclaim");

    // Axis 2: file.open replacing a document in the same window drops old document off-thread.
    let window = bench.session.open_window();
    show(&mut bench, &stub, window, &one);
    *watched.lock().expect("watched lock") = Some(put_tile(one_hash, 998, 1024));
    show(&mut bench, &stub, window, &other);
    let (thread, strong) = rx
        .recv_timeout(TIMEOUT)
        .expect("file.open replace should trigger reclaim");
    assert_ne!(
        thread, main_thread,
        "replacing a document should drop off-thread"
    );
    assert_eq!(strong, Some(0), "replaced tiles must be dropped first");
    bench.session.close_window(window);
    let _ = rx.recv_timeout(TIMEOUT).expect("closing other");

    // Axis 3: on_pressure(Warning) + repeated Warning (no reclaim) + Critical.
    let synthetic = [7; 32];
    let first = put_tile(synthetic, 0, TILE as usize);
    for col in 1..20 {
        let _ = put_tile(synthetic, col, TILE as usize);
    }
    *watched.lock().expect("watched lock") = Some(first);
    bench.session.on_pressure(Pressure::Warning);
    let (_, strong) = rx
        .recv_timeout(TIMEOUT)
        .expect("Warning pressure should trigger reclaim");
    assert_eq!(strong, Some(0), "evicted tile dropped before reclaim");

    bench.session.on_pressure(Pressure::Warning);
    assert!(
        rx.recv_timeout(Duration::from_millis(50)).is_err(),
        "repeated non-rising Warning must not trigger reclaim"
    );

    let survivor = put_tile(synthetic, 25, 1024);
    *watched.lock().expect("watched lock") = Some(survivor);
    bench.session.on_pressure(Pressure::Critical);
    let (_, strong) = rx
        .recv_timeout(TIMEOUT)
        .expect("Critical pressure should trigger reclaim");
    assert_eq!(strong, Some(0), "trimmed tile dropped before reclaim");

    // Axis 4: set_tile_memory lowering the bound evicts tiles and triggers reclaim.
    bench.run("app.cache.memory", json!({ "mib": 1024 }));
    let oldest = put_tile(synthetic, 100, TILE as usize);
    for col in 101..110 {
        let _ = put_tile(synthetic, col, TILE as usize);
    }
    *watched.lock().expect("watched lock") = Some(oldest);
    bench.run("app.cache.memory", json!({ "mib": 512 }));
    let (_, strong) = rx
        .recv_timeout(TIMEOUT)
        .expect("lowering cache memory bound should trigger reclaim");
    assert_eq!(strong, Some(0), "bound-evicted tile dropped before reclaim");

    // Axis 5: app.cache.clear trims remaining unpinned tiles and triggers reclaim.
    let remaining = put_tile(synthetic, 200, 1024);
    *watched.lock().expect("watched lock") = Some(remaining);
    bench.run("app.cache.clear", json!({}));
    let (_, strong) = rx
        .recv_timeout(TIMEOUT)
        .expect("app.cache.clear should trigger reclaim");
    assert_eq!(strong, Some(0), "cleared tile dropped before reclaim");

    // Axis 6: more tiles than are freed at once are freed on another thread.
    let first = put_tile(synthetic, 300, 16);
    for col in 1..=FREED_AT_ONCE as u32 {
        let _ = put_tile(synthetic, 300 + col, 16);
    }
    *watched.lock().expect("watched lock") = Some(first);
    bench.run("app.cache.clear", json!({}));
    let (thread, strong) = rx
        .recv_timeout(TIMEOUT)
        .expect("clearing many tiles should trigger reclaim");
    assert_ne!(thread, main_thread, "many tiles should be freed off-thread");
    assert_eq!(strong, Some(0), "many tiles dropped before reclaim");
}

/// `app.cache.free` (`free_on_close`) defaults to on, persists off across JSON
/// round-trip, shows its toggle row in Settings › Memory, and controls whether closing a document
/// forgets its tiles while still reclaiming `View`/`Open` off-thread; turned on, it forgets the
/// tiles of the documents closed while it was off, never an open one's.
#[test]
fn free_on_close_setting_persists_and_controls_tile_forgetting() {
    use std::sync::{Mutex, Weak, mpsc};
    use std::thread::ThreadId;
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(5);

    // Axis 1: older JSON defaults to true and default is omitted on serialize; false round-trips.
    let default_json = Arrangement::defaults(&[]).to_json();
    let parsed: serde_json::Value = serde_json::from_str(&default_json).unwrap();
    assert!(
        parsed.get("free_on_close").is_none(),
        "default free_on_close should be omitted from JSON"
    );
    let read_default = Arrangement::from_json(&default_json).unwrap().merge(&[]);
    assert!(read_default.free_on_close);

    let folder = Folder::new("111-t5");
    let one = folder.file("one.pdf", &pdf(&[[595, 842]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 1);
    let cache = TileCache::new(GIB, None);
    bench.session.set_tile_cache(cache.clone());

    let toggle_row = |bench: &Bench| -> (bool, String, serde_json::Value) {
        let Content::List(rows) = bench.session.settings_content(SettingsTab::Memory, None) else {
            panic!("Memory tab should be a list");
        };
        match &rows[3] {
            Content::Setting { control, .. } => match &**control {
                Content::Toggle { on, run, .. } => (*on, run.id.clone(), run.settings.clone()),
                other => panic!("expected toggle in row 2, got {other:?}"),
            },
            other => panic!("expected setting in row 2, got {other:?}"),
        }
    };

    // Axis 2: SettingsTab::Memory toggle row reflects `on` and invokes `app.cache.free` with `!on`.
    assert_eq!(
        toggle_row(&bench),
        (true, "app.cache.free".to_string(), json!({ "on": false }))
    );
    bench.run("app.cache.free", json!({ "on": false }));
    assert_eq!(
        toggle_row(&bench),
        (false, "app.cache.free".to_string(), json!({ "on": true }))
    );

    bench.run("window.arrangement.reset", json!({}));
    assert_eq!(
        toggle_row(&bench),
        (false, "app.cache.free".to_string(), json!({ "on": true })),
        "a reset of the panels leaves the switch off"
    );

    let off_json = bench.session.start_arrangement().to_json();
    let parsed_off: serde_json::Value = serde_json::from_str(&off_json).unwrap();
    assert_eq!(parsed_off.get("free_on_close"), Some(&json!(false)));
    let read_off = Arrangement::from_json(&off_json).unwrap().merge(&[]);
    assert!(!read_off.free_on_close);

    // Axis 3: with free_on_close == false, close_window keeps tiles in TileCache, still runs
    // reclaim off-thread for View/Open, and reopening reuses cached tiles without calling render.
    let watched: Arc<Mutex<Option<Weak<Tile>>>> = Arc::new(Mutex::new(None));
    let (tx, rx) = mpsc::channel::<(ThreadId, Option<usize>)>();
    let watched_hook = Arc::clone(&watched);
    bench.session.set_reclaim(Some(Arc::new(move || {
        let strong = watched_hook
            .lock()
            .expect("watched lock")
            .as_ref()
            .map(Weak::strong_count);
        let _ = tx.send((std::thread::current().id(), strong));
    })));
    let main_thread = std::thread::current().id();

    let window = bench.window;
    show(&mut bench, &stub, window, &one);
    let id = bench.session.views[&window].document.unwrap();
    let one_hash = bench.session.documents[&id].document.hash();
    let tiles_open = cache.stats().tiles;
    assert!(tiles_open > 0);
    bench.session.close_window(window);
    let (thread, _) = rx
        .recv_timeout(TIMEOUT)
        .expect("off-close should still reclaim View/Open");
    assert_ne!(thread, main_thread);
    assert_eq!(
        cache.stats().tiles,
        tiles_open,
        "tiles stay in memory cache when free_on_close is off"
    );

    let calls_before = stub.calls();
    let window = bench.session.open_window();
    show(&mut bench, &stub, window, &one);
    assert_eq!(
        stub.calls(),
        calls_before,
        "reopening should hit cached tiles without calling engine"
    );

    // Axis 4: turned on, it keeps the tiles of a document closed while it was off and open again,
    // and forgets them once the document is closed.
    bench.run("app.cache.free", json!({ "on": true }));
    assert_eq!(cache.stats().tiles, tiles_open, "an open document's stay");
    bench.run("app.cache.free", json!({ "on": false }));
    bench.session.close_window(window);
    rx.recv_timeout(TIMEOUT).expect("the close should reclaim");
    assert_eq!(cache.stats().tiles, tiles_open, "still off, they stay");
    bench.run("app.cache.free", json!({ "on": true }));
    assert_eq!(cache.stats().tiles, 0, "a closed document's go");
    rx.recv_timeout(TIMEOUT)
        .expect("tiles let go should reclaim");

    // Axis 5: with free_on_close == true, close_window forgets tiles before reclaim.
    let window = bench.session.open_window();
    show(&mut bench, &stub, window, &one);
    let tile = cache.put(Tile {
        key: TileKey {
            hash: one_hash,
            options: 0,
            page: 1,
            ppi: 72,
            k: 1,
            column: 997,
            row: 0,
        },
        region: Region {
            x: 0,
            y: 0,
            width: 256,
            height: 256,
        },
        plates: vec![Plate::new("", None, plane(1024))],
        lines: None,
        ring: None,
        free: false,
    });
    *watched.lock().expect("watched lock") = Some(Arc::downgrade(&tile));
    drop(tile);
    bench.session.close_window(window);
    let (thread, strong) = rx
        .recv_timeout(TIMEOUT)
        .expect("on-close should trigger reclaim");
    assert_ne!(thread, main_thread);
    assert_eq!(strong, Some(0), "forgotten tiles dropped before reclaim");
    assert_eq!(cache.stats().tiles, 0);
}

/// The names of the documents' folders that hold a tile in the store's folder `tiles`, the
/// store's work done.
pub(super) fn on_disk(store: &TileStore, tiles: &Path) -> Vec<String> {
    let inside = |folder: &Path| -> Vec<std::path::PathBuf> {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        entries.map(|entry| entry.path()).collect()
    };
    store.settle();
    let documents = inside(tiles).into_iter().flat_map(|root| inside(&root));
    let mut held: Vec<String> = documents
        .filter(|document| {
            (inside(document).iter()).any(|file| file.extension().is_some_and(|e| e == "tile"))
        })
        .map(|document| document.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    held.sort();
    held
}

/// `app.cache.free.disk` (`free_disk_on_close`) is on at first, absent from the
/// JSON then; a stored form without the field (as one written while it was off at first) reads as
/// on; off is written and read back; it stays over a reset of the panels and has its row under the
/// memory's.
#[test]
fn the_disk_s_switch_is_on_and_kept() {
    let read = |json: &str| Arrangement::from_json(json).unwrap().merge(&[]);
    let default = Arrangement::defaults(&[]).to_json();
    assert!(!default.contains("free_disk_on_close"));
    assert!(read(&default).free_disk_on_close);

    let mut bench = machine(None);
    let row = |bench: &Bench| {
        let Content::List(rows) = bench.session.settings_content(SettingsTab::Memory, None) else {
            panic!("a list");
        };
        let Content::Setting { control, .. } = &rows[4] else {
            panic!("{:?}", rows[4]);
        };
        match &**control {
            Content::Toggle { on, run, .. } => (*on, run.id.clone(), run.settings.clone()),
            other => panic!("{other:?}"),
        }
    };
    let id = || "app.cache.free.disk".to_string();
    assert_eq!(row(&bench), (true, id(), json!({ "on": false })));
    bench.run(&id(), json!({ "on": false }));
    bench.run("window.arrangement.reset", json!({}));
    assert_eq!(row(&bench), (false, id(), json!({ "on": true })));
    let stored = bench.session.start_arrangement().to_json();
    assert!(stored.contains("free_disk_on_close"));
    assert!(!read(&stored).free_disk_on_close);
}

/// a place next to the file clears "Delete Cached Tiles from Disk", which the way back
/// leaves as it is; the stored form names a chosen place alone, an unknown word is the system's
/// folder, and a reset of the panels keeps the place.
#[test]
fn a_place_beside_clears_the_checkbox() {
    let mut bench = machine(None);
    let stored = |bench: &Bench| -> Value {
        serde_json::from_str(&bench.session.start_arrangement().to_json()).unwrap()
    };
    for place in ["beside", "both"] {
        bench.run("app.cache.free.disk", json!({ "on": true }));
        bench.run("app.cache.disk.location", json!({ "in": place }));
        bench.run("window.arrangement.reset", json!({}));
        assert_eq!(stored(&bench)["tile_disk_place"], place);
        assert!(!bench.session.start_arrangement().free_disk_on_close);
        bench.run("app.cache.disk.location", json!({ "in": "system" }));
        assert!(!bench.session.start_arrangement().free_disk_on_close);
        assert_eq!(stored(&bench).get("tile_disk_place"), None, "{place}");
    }
    let mut form = stored(&bench);
    form["tile_disk_place"] = json!("cloud");
    let read = Arrangement::from_json(&form.to_string())
        .unwrap()
        .merge(&[]);
    assert_eq!(read.tile_disk_place, "system");
}

/// with `app.cache.free.disk` on, a document's tiles leave the disk with its last window:
/// not while another window shows it or a file of the same content; another document opened in its
/// window closes it too. Turned on, it deletes those of the files closed before, never an open
/// one's.
#[test]
fn a_closed_document_leaves_the_disk_when_asked() {
    let folder = Folder::new("free-disk");
    let one = folder.file("one.pdf", &pdf(&[[595, 842]]));
    let copy = folder.file("copy.pdf", &pdf(&[[595, 842]]));
    let other = folder.file("other.pdf", &pdf(&[[595, 842], [595, 842]]));
    let earlier = folder.file("earlier.pdf", &pdf(&[[842, 595]]));
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 1);
    let tiles = folder.0.join("tiles");
    let store = TileStore::open(&tiles, TILE_DISK_BYTES).expect("the store opens");
    (bench.session).set_tile_cache(TileCache::new(GIB, Some(store.clone())));
    let held = || on_disk(&store, &tiles);
    let hash = |bench: &Bench, window: WindowId| -> String {
        let id = bench.session.views[&window].document.unwrap();
        let hash = bench.session.documents[&id].document.hash();
        hash.iter().map(|byte| format!("{byte:02x}")).collect()
    };

    let window = bench.window;
    bench.run("app.cache.free.disk", json!({ "on": false }));
    show(&mut bench, &stub, window, &earlier);
    let closed = hash(&bench, window);
    bench.session.close_window(window);
    let first = bench.session.open_window();
    show(&mut bench, &stub, first, &one);
    let one_hash = hash(&bench, first);
    let one_alone = vec![one_hash.clone()];
    let mut both = vec![closed, one_hash];
    both.sort();
    assert_eq!(held(), both, "off: the closed one's stay");
    bench.run_in(first, "app.cache.free.disk", json!({ "on": true }));
    assert_eq!(held(), one_alone, "turned on: the open one's alone");

    let [second, third] = [&one, &copy].map(|path| {
        let window = bench.session.open_window();
        show(&mut bench, &stub, window, path);
        window
    });
    bench.session.close_window(first);
    bench.session.close_window(second);
    assert_eq!(held(), one_alone, "a file of the same content is open");
    bench.session.close_window(third);
    assert_eq!(held(), [] as [String; 0]);

    let window = bench.session.open_window();
    show(&mut bench, &stub, window, &one);
    assert_eq!(held(), one_alone);
    show(&mut bench, &stub, window, &other);
    assert_eq!(held(), [hash(&bench, window)], "the one it replaced went");
}

/// Plain files next to a PDF: the calls for the system's lists are the program's.
#[cfg(not(target_os = "linux"))]
#[derive(Debug)]
struct PlainFiles;

#[cfg(not(target_os = "linux"))]
impl ifpdf_view_drawing::AccessLists for PlainFiles {
    fn of(&self, _: &std::path::Path) -> std::io::Result<Option<String>> {
        Ok(None)
    }

    fn create(&self, _: &std::path::Path, _: &str) -> std::io::Result<std::fs::File> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// what a session wrote next to a file is found by another one, with a system folder of
/// its own and nothing chosen, before its first picture; not where View does not look there unasked
/// (macOS). A host's document has no file to be next to: its tiles are in the system's folder.
/// The engine draws meanwhile; here each of its calls, one to a tile, goes on until it is stopped, so
/// the page is on screen by those tiles alone: nothing remains of the pass, and no call is counted.
///
#[test]
fn a_second_session_opens_from_beside() {
    for looks in [true, false] {
        let folder = Folder::new(&format!("cache-beside-{looks}"));
        let one = folder.file("one.pdf", &pdf(&[[595, 842]]));
        let session = |name: &str, gated: bool| {
            let stub = Stub::new(A4, gated);
            let mut bench = Bench::new(stub.clone(), 1);
            let tiles = folder.0.join(name);
            let store = TileStore::open(&tiles, TILE_DISK_BYTES).expect("the store opens");
            store.look_beside(looks);
            #[cfg(not(target_os = "linux"))]
            store.set_access_lists(Arc::new(PlainFiles));
            (bench.session).set_tile_cache(TileCache::new(GIB, Some(store.clone())));
            (stub, bench, store, tiles)
        };
        let (stub, mut bench, store, tiles) = session("first", false);
        bench.run("app.cache.disk.location", json!({ "in": "beside" }));
        let window = bench.window;
        show(&mut bench, &stub, window, &one);
        assert!(stub.calls() > 0);
        assert_eq!(on_disk(&store, &tiles), [] as [String; 0]);

        let hosted = folder.file("hosted.pdf", &pdf(&[[842, 595]]));
        let mut of_host = super::opened(&hosted, "hosted");
        let place = bench.session.looks_beside();
        of_host.beside = place.look(&of_host.handle, &of_host.document, &JobStop::new());
        let hash = of_host.document.hash();
        let window = bench.session.open_window();
        bench.session.set_area(window, 800.0, 600.0, 1.0);
        let opening = bench.session.views[&window].opening_generation;
        assert!((bench.session).apply_opening(window, opening, Ok(of_host)));
        bench.drain(&stub);
        let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(on_disk(&store, &tiles), [hash]);

        let (stub, mut bench, ..) = session("second", looks);
        let window = bench.window;
        if !looks {
            show(&mut bench, &stub, window, &one);
            assert!(stub.calls() > 0);
            continue;
        }
        bench.session.set_call_rule(crate::CallRule::Tiles);
        stub.mode.store(5, Ordering::SeqCst);
        bench.session.set_area(window, 800.0, 600.0, 1.0);
        bench.session.set_timing(true);
        let path = json!({ "path": one.to_str().unwrap() });
        bench.run_in(window, "file.open", path);
        let start = crate::hang_tests::start();
        loop {
            // A gate opens only for a call that was stopped.
            for call in (0..stub.calls()).filter(|call| stub.canceled(*call)) {
                stub.open(call);
            }
            bench.session.poll(&bench.jobs);
            if !bench.session.busy() {
                break;
            }
            start.check("the tiles beside end the calls");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let view = &bench.session.views[&window];
        let held = view.held.as_ref().expect("a pass");
        assert!(
            !bench.session.pictures(window).is_empty()
                && held.complete()
                && held.remaining.is_empty()
        );
        assert!(held.tiles.len() > 1 && held.calls.is_empty());
        let events = bench.session.timing().since(0).0;
        let sharp = |event: &Arc<crate::timing::Event>| {
            event.name == "milestone" && event.text("name") == Some("sharp")
        };
        assert!(events.iter().any(sharp), "the log tells a page from disk");
        let open = &bench.session.documents[&view.document.unwrap()];
        let marks = |marks: &crate::split::Marks| format!("{marks:?}");
        assert_eq!(marks(&open.marks), marks(&crate::split::Marks::default()));
    }
}
