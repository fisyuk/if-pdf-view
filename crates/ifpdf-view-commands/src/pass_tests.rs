



use ifpdf_view_barcodes::Bits;
use ifpdf_view_codes::barcodes::middle;
use ifpdf_view_drawing::most_spots;

use super::*;
use crate::COVERAGE;
use crate::session::barcodes::User;
use crate::session::counting::{Look, OneRead, PPI, Step, Trial};
use crate::session::schedule::{census_spots, plates_at};
use crate::session::{DocumentId, Kind};

/// The trial's search of the page shown.
impl Bench {
    fn find(&mut self) {
        self.run("barcodes.read", json!({}));
    }
}

/// The resolution of the trial's pass here, but where a test names others: six blocks a page.
const AT: u32 = 300;
/// The number of the blocks of a page at [`AT`].
const BLOCKS: usize = 6;

/// [`Bench::new`] with the trial in the place of Barcodes.
fn trial(name: &str) -> (Bench, Trial) {
    trial_at(name, &[AT], u64::MAX)
}

/// The same with these resolutions and the most pixels of all plates the trial takes a page of.
fn trial_at(name: &str, ppis: &[u32], most: u64) -> (Bench, Trial) {
    let (registrar, trial) = placed(ppis, most);
    let bench = Bench::of_registrar(registrar, name, &inks_pdf(), Stub::default());
    (bench, trial)
}

fn placed(ppis: &[u32], most: u64) -> (Registrar, Trial) {
    let trial = Trial::open(BARCODES, "barcodes");
    trial.passes[0].ppis.set(ppis.to_vec()).unwrap();
    trial.passes[0].most.set(most).unwrap();
    let mut registrar = Registrar::new();
    registrar.add(&ViewWithout(&[BARCODES])).unwrap();
    registrar.guest_module(Arc::new(trial.maker())).unwrap();
    (registrar, trial)
}

/// How far the pass over `page` is, as its extension is told; none before it is begun.
fn begun(bench: &Bench, page: usize) -> Option<wire::PageFar> {
    let far = bench.session.pass_far(bench.window, Finder::BARCODES);
    far.pages.into_iter().find(|far| far.page.page == page)
}

fn far(bench: &Bench, page: usize) -> wire::PageFar {
    begun(bench, page).expect("begun")
}

fn ended(bench: &Bench, page: usize) -> Option<wire::PassEnd> {
    begun(bench, page)?.page.ended
}

fn flies(bench: &Bench) -> bool {
    bench.session.pass_far(bench.window, Finder::BARCODES).flies
}

/// Every block of `page` handed to the trial once.
fn whole(trial: &Trial, page: usize) -> bool {
    let mut blocks = trial.passes[0].blocks(page);
    blocks.sort_unstable();
    blocks == (0..BLOCKS).collect::<Vec<_>>()
}

fn document(bench: &Bench) -> u64 {
    (bench.session.view(bench.window).unwrap().document.unwrap()).0
}

/// Whether the finders have their store for the document of `window`.
fn stored(bench: &Bench, window: WindowId) -> bool {
    let id = bench.session.view(window).unwrap().document.unwrap();
    bench.session.documents[&id].codes.has_store()
}

/// Polls until a call of the search waits for its stop.
fn held(bench: &mut Bench) {
    bench.until("a piece held", |bench| {
        let free = bench.stub.free.load(Ordering::SeqCst);
        bench.stub.through() >= free && bench.session.search_in_flight() && flying(bench)
    });
}

/// The calls from `from` on, a stopped one in upper case.
fn order(bench: &Bench, from: usize) -> String {
    let order = bench.stub.order.lock().unwrap();
    let case = |(kind, stopped): &(char, bool)| match stopped {
        true => kind.to_ascii_uppercase(),
        false => *kind,
    };
    order[from..].iter().map(case).collect()
}

/// The search's calls from `from` on: the ppi and the region in pixels.
fn calls_from(bench: &Bench, from: usize) -> Vec<(u32, [u32; 4])> {
    let calls = bench.stub.calls.lock().unwrap();
    let of = |call: &Call| {
        let Region {
            x,
            y,
            width,
            height,
        } = call.2;
        (call.1, [x, y, x + width, y + height])
    };
    calls[from..].iter().map(of).collect()
}

/// The calls of the search at `ppi`, each with whether it was stopped, from `from` on.
fn calls_at(bench: &Bench, ppi: u32, from: usize) -> Vec<([u32; 4], bool)> {
    let calls = calls_from(bench, from);
    let stopped = bench.stub.calls.lock().unwrap()[from..]
        .iter()
        .map(|call| call.3)
        .collect::<Vec<_>>();
    let of = calls
        .into_iter()
        .zip(stopped)
        .filter(|((at, _), _)| *at == ppi);
    of.map(|((_, region), stopped)| (region, stopped)).collect()
}

/// Polls a while, as the window's loop does, with a piece of the search held.
fn polls(bench: &mut Bench) {
    for _ in 0..20 {
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The pages the search's calls that were not stopped are of, from call `from` on, each where its
/// calls begin.
fn pages_read(bench: &Bench, from: usize) -> Vec<usize> {
    let calls = bench.stub.calls.lock().unwrap();
    let mut pages: Vec<usize> = Vec::new();
    for call in calls[from..].iter().filter(|call| !call.3) {
        if pages.last() != Some(&call.0) {
            pages.push(call.0);
        }
    }
    pages
}

/// A second window on a document of its own.
fn other_window(bench: &mut Bench, name: &str) -> WindowId {
    let (first, second) = (bench.window, bench.session.open_window());
    bench.session.set_area(second, 250.0, 250.0, 1.0);
    bench.window = second;
    bench.open(name, &inks_pdf());
    bench.session.set_zoom(second, Zoom::Scale(1.25), None);
    bench.settle();
    bench.window = first;
    second
}

/// A second window on the document of the first.
fn twin_window(bench: &mut Bench) -> WindowId {
    let second = bench.session.open_window();
    let view = bench.session.views[&bench.window].clone();
    bench.session.views.insert(second, view);
    second
}

/// each block of the page is drawn once and handed over once, those the window shows first and
/// from its middle out, one call at a time and past the tile cache; asked again after a pan and a
/// zoom, none is drawn again. The resolution the page is looked at is the pass's own.
#[test]
fn a_pass_draws_each_block_once_from_the_middle_out() {
    let (mut bench, trial) = trial_at("k1", &[PPI], u64::MAX);
    let (w, pass) = (bench.window, &trial.passes[0]);
    assert_ne!(
        bench.session.codes_drawn(w, 1).0,
        PPI,
        "before it is searched"
    );
    let tiles = bench.session.tile_cache().stats();
    bench.find();
    bench.settle();
    let (ppi, error) = bench.session.codes_drawn(w, 1);
    assert_eq!((ppi, error.is_none()), (PPI, true));

    let far = far(&bench, 1);
    let from = middle(far.seen.expect("the page shown"));
    let away = |block: &usize| {
        let [x, y] = middle(far.page.blocks[*block].map(f64::from));
        let shown = far.page.shown.contains(block);
        (!shown, (x - from[0]).hypot(y - from[1]) as u64)
    };
    let order = pass.blocks(1);
    assert_eq!(order.len(), far.page.blocks.len(), "{order:?}");
    assert!(
        order.iter().map(away).is_sorted(),
        "from the middle out: {order:?}"
    );
    assert!(pass.whole(document(&bench)), "each tile once a plate");
    assert_eq!(bench.stub.asked(PPI, 0).len(), order.len());
    assert_eq!(bench.stub.most.load(Ordering::SeqCst), 1, "one at a time");
    assert_eq!(bench.session.tile_cache().stats(), tiles, "past the cache");

    let calls = bench.stub.count();
    bench.pan(-340.0);
    bench.session.set_zoom(w, Zoom::Scale(2.0), None);
    bench.find();
    bench.settle();
    assert_eq!(bench.stub.count(), calls, "nothing drawn again");
}

/// a move of the hand, in the pass's window or in another, stops the block in flight; none
/// comes while the hand moves, the loop wakes at the rest, and that block is drawn again, the ones
/// drawn before it are not.
#[test]
fn a_move_stops_the_block_in_flight_and_the_rest_brings_it_again() {
    for elsewhere in [false, true] {
        let (mut bench, trial) = trial(&format!("k1-move-{elsewhere}"));
        let moved = match elsewhere {
            true => other_window(&mut bench, "k1-move-other"),
            false => bench.window,
        };
        bench.stub.let_through(1);
        bench.find();
        held(&mut bench);
        // A rest no slow machine outlasts: what is asserted before it holds whatever the jobs take.
        bench.session.set_rest(Duration::from_secs(3600));
        bench.session.pan(moved, -2.0, 0.0);
        bench.session.poll(&bench.jobs);
        bench.until("the block is stopped", |bench| !bench.session.busy());
        for step in 0..50 {
            let by = if step % 2 == 0 { 1.0 } else { -1.0 };
            bench.session.pan(moved, by, 0.0);
            bench.session.poll(&bench.jobs);
        }
        let stopped: Vec<bool> = (bench.stub.calls.lock().unwrap().iter())
            .map(|call| call.3)
            .collect();
        assert_eq!(stopped, [false, true], "elsewhere {elsewhere}");
        assert!(bench.session.wake_at().is_some(), "the rest wakes the loop");
        // Also where it ended after the last poll.
        let begun = crate::Session::search_in_flight;
        crate::session::tests::a_rest_unseen_wakes(&mut bench.session, &bench.jobs, begun);
        bench.session.set_rest(Duration::ZERO);
        bench.stub.let_all();
        bench.settle();
        assert_eq!(bench.stub.asked(AT, 0).len(), BLOCKS, "each drawn once");
        assert!(whole(&trial, 1));
        assert_eq!(bench.stub.most.load(Ordering::SeqCst), 1);
    }
}

/// a pan to another block brings that one next, and the block drawn stays drawn. The extension
/// is told whether a block the window shows is still to come.
#[test]
fn a_pan_brings_the_block_under_the_window_next() {
    let (mut bench, trial) = trial("k1-pan");
    bench.stub.let_through(1);
    bench.find();
    held(&mut bench);
    assert_eq!(far(&bench, 1).next, Some(false), "the one shown is drawn");
    bench.pan(-340.0);
    assert_eq!(far(&bench, 1).next, Some(true), "the one shown now is not");
    bench.session.poll(&bench.jobs);
    bench.stub.let_through(1);
    bench.until("the second block", |_| trial.passes[0].blocks(1).len() == 2);
    assert_eq!(bench.stub.asked(AT, 0), [(0, 0), (1, 0)]);
    assert_eq!(far(&bench, 1).next, Some(false), "hidden ones are left");
    bench.stub.let_all();
    bench.settle();
    assert!(whole(&trial, 1));
    assert_eq!(far(&bench, 1).next, None, "none is left");
}

/// the window's sharp picture and its ring come before the first block, in either order, and no
/// two calls run at once.
#[test]
fn a_pass_waits_for_the_window_and_the_map_for_it() {
    for order in RestOrder::ALL {
        // Before the bench, so gone after it.
        let folder = Folder::new(&format!("pass-store-{}", order.name()));
        let (mut bench, _trial) = trial(&format!("k2-{}", order.name()));
        let store = TileStore::open(&folder.0, 1 << 30).unwrap();
        (bench.session).set_tile_cache(TileCache::new(1 << 30, Some(store)));
        bench.run("view.smoothing.set", json!({ "mode": "4x4" }));
        bench.settle();
        bench.session.set_around(Around::One);
        bench.session.set_rest_order(order);
        let before = bench.stub.views();
        // Over the second block alone.
        let w = bench.window;
        bench.session.set_area(w, 400.0, 400.0, 1.0);
        bench.session.set_zoom(w, Zoom::Scale(4.0), None);
        to_corner(&mut bench.session, w, [false, false]);
        bench.session.pan(w, -1300.0, 0.0);
        bench.find();
        bench.until("a block", |bench| bench.stub.count() > 0);
        let drawn = bench.stub.views.lock().unwrap()[before..].to_vec();
        bench.settle();
        let held = (bench.session.view(w).unwrap().held.as_ref())
            .unwrap()
            .need
            .clone();
        let of = drawn.iter().filter(|(ppi, ..)| *ppi == held.ppi);
        let (mut sharp, mut ring) = (0, 0);
        for (_, k, region) in of {
            let (a, b) = (region, held.region);
            let meets = a.x < b.x + b.width
                && b.x < a.x + a.width
                && a.y < b.y + b.height
                && b.y < a.y + a.height;
            sharp += usize::from(*k > 1 && meets);
            ring += usize::from(!meets);
        }
        assert!(sharp > 0 && ring > 0, "{order:?}: {drawn:?}");
        assert_eq!(bench.stub.views(), before + drawn.len(), "{order:?}: last");
        assert_eq!(bench.stub.asked(AT, 0)[0], (1, 0), "{order:?}");
        assert_eq!(bench.stub.most.load(Ordering::SeqCst), 1, "{order:?}");
    }
}

/// a frame asked for while a block is in flight stops it and comes first, after a need of its
/// own window; then the block again, never two calls at once.
#[test]
fn a_frame_comes_after_its_window_s_need_and_before_the_pass() {
    let (mut bench, trial) = trial("k2-frame");
    bench.session.set_around(Around::One);
    bench.settle();
    bench.stub.let_through(0);
    bench.find();
    held(&mut bench);
    let from = bench.stub.order.lock().unwrap().len();
    to_corner(&mut bench.session, bench.window, [true, false]);
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    // The poll that stops the block held, before the stub lets it through.
    bench.session.poll(&bench.jobs);
    bench.stub.let_all();
    bench.settle();
    let order = order(&bench, from).replace('B', "");
    let (f, b) = (order.find('f'), order.find('b'));
    let need = f.is_some_and(|f| f > 0 && order[..f].chars().all(|kind| kind == 'v'));
    assert!(need && b > f, "{order}");
    assert_eq!(trial.looks.framed.lock().unwrap().len(), 1, "read once");
    assert_eq!(bench.stub.most.load(Ordering::SeqCst), 1);
    assert!(whole(&trial, 1));
}

/// a reading of the meter and the pieces of the deeper zoom stop the block in flight, which is
/// drawn again after them.
#[test]
fn the_meter_and_the_deeper_zoom_stop_a_block() {
    for deeper in [false, true] {
        let (mut bench, trial) = trial(&format!("k3-{deeper}"));
        bench.stub.let_through(0);
        bench.find();
        bench.until("a block in flight", flying);
        let views = bench.stub.views();
        if deeper {
            let at = (bench.session.view(bench.window).unwrap())
                .user_point([100.0, 100.0])
                .expect("on the page");
            (bench.session).set_deeper(bench.window, Some((at, None, 2)));
        } else {
            bench.run("meter.point", json!({ "page": 1, "x": 100.0, "y": 100.0 }));
        }
        // Two threads: the stopped block may be written down after the zoom's first piece.
        bench.until("the block is stopped", |bench| {
            bench.stub.count() > 0 && (!deeper || bench.stub.views() > views)
        });
        assert!(bench.stub.calls.lock().unwrap()[0].3, "deeper {deeper}");
        bench.stub.let_all();
        bench.settle();
        assert_eq!(trial.passes[0].told().begun, BLOCKS, "each drawn once");
        assert_eq!(bench.stub.most.load(Ordering::SeqCst), 1);
        assert!(whole(&trial, 1));
    }
}

/// Brings page 1 to `end` with a part of its blocks drawn and none in flight; `Broken` by an urgent
/// reading that panics, held in its job until it is let go.
fn bring(bench: &mut Bench, trial: &Trial, end: wire::PassEnd) {
    let pass = &trial.passes[0];
    match end {
        wire::PassEnd::Stopped => {
            bench.stub.let_through(2);
            bench.find();
            held(bench);
            assert!(flies(bench), "a block in flight");
            bench.run("view.draw.stop", json!({}));
        }
        wire::PassEnd::Failed => {
            bench.stub.fails.store(3, Ordering::SeqCst);
            bench.find();
        }
        wire::PassEnd::Broken => {
            pass.reading.once();
            bench.stub.let_through(2);
            bench.find();
            bench.until("a reading held", |_| pass.reading.page() == 1);
            held(bench);
            let panicked = JobError::Panicked("a reader's panic".to_string());
            let w = bench.window;
            assert!(bench.session.apply_reading(w, Err(panicked)));
            pass.reading.let_go();
            // The block in flight goes to its end, and none after it.
            bench.stub.let_through(1);
        }
    }
    bench.until("the page's end", |bench| {
        ended(bench, 1).is_some() && !flies(bench)
    });
}

/// a page that ended before its end says how, to its extension and to its pass, with the error
/// where there is one; no call of it flies any more, and none comes by itself. What is drawn is
/// still read after a stop and after a failure, and never after a reading that failed. Asked again,
/// the page goes on: no block drawn is drawn again.
#[test]
fn a_pass_tells_how_a_page_ended() {
    use wire::PassEnd::{Broken, Failed, Stopped};
    for end in [Stopped, Failed, Broken] {
        let (mut bench, trial) = trial(&format!("k4-{end:?}"));
        let pass = &trial.passes[0];
        pass.long.once();
        pass.long.let_go();
        bring(&mut bench, &trial, end);
        bench.stub.let_all();
        bench.settle();
        assert_eq!(ended(&bench, 1), Some(end));
        assert!(!flies(&bench), "{end:?}: nothing in flight");
        let reason = far(&bench, 1).failed.map(|failed| format!("{failed:?}"));
        let words = match end {
            Stopped => None,
            Failed => Some("a stub's refusal"),
            Broken => Some("a reader's panic"),
        };
        assert_eq!(reason.is_some(), words.is_some(), "{end:?}: {reason:?}");
        assert!(reason.unwrap_or_default().contains(words.unwrap_or("")));
        let error = bench.session.codes_drawn(bench.window, 1).1;
        assert_eq!(error.is_some(), words.is_some(), "{end:?}");
        let read = pass.told().read.clone();
        match end {
            Broken => assert_eq!(read, [""; 0], "read no more"),
            _ => {
                assert_eq!(read, [format!("{}/long", pass.key)], "{end:?}");
                assert_eq!(pass.told().ended[&1], Some(end), "the pass is told so");
            }
        }

        let calls = bench.stub.count();
        assert!(!whole(&trial, 1), "{end:?}: left before its end");
        bench.settle();
        assert_eq!(bench.stub.count(), calls, "{end:?}: it lasts");
        bench.find();
        bench.settle();
        assert_eq!((ended(&bench, 1), flies(&bench)), (None, false));
        assert!(whole(&trial, 1), "{end:?}: each block once");
        assert_eq!(pass.told().let_go, [0; 0], "{end:?}");
    }
}

/// a block that fails once its pass has gone over to another page ends its own page, and the
/// other one is read to its end.
#[test]
fn a_block_that_fails_late_ends_its_own_page_alone() {
    let (mut bench, trial) = trial("k4-late");
    bench.stub.let_through(0);
    bench.stub.fails.store(1, Ordering::SeqCst);
    bench.find();
    held(&mut bench);
    bench.run("barcodes.read", json!({ "page": 2 }));
    let work = bench.session.in_work(bench.window, Finder::BARCODES);
    assert_eq!(work, Some(2), "the pass went on");
    assert!(flies(&bench), "the block of the first page is not stopped");
    bench.stub.let_all();
    bench.settle();
    let first = bench.stub.calls.lock().unwrap()[0];
    assert_eq!((first.0, first.3), (1, false), "the call that failed");
    assert_eq!(ended(&bench, 1), Some(wire::PassEnd::Failed));
    assert_eq!(ended(&bench, 2), None);
    assert!(whole(&trial, 2), "the second page to its end");
}

/// so does a piece of the extension's own, which no command for another page stops.
#[test]
fn a_native_piece_that_fails_late_ends_its_own_page_alone() {
    let (mut bench, trial) = trial("k4-late-own");
    trial.looks.due.lock().unwrap().push(look(false));
    bench.stub.let_through(BLOCKS);
    bench.stub.fails.store(BLOCKS + 1, Ordering::SeqCst);
    bench.find();
    held(&mut bench);
    assert!(whole(&trial, 1), "after the page's blocks");
    bench.run("barcodes.read", json!({ "page": 2 }));
    let work = bench.session.in_work(bench.window, Finder::BARCODES);
    assert_eq!(work, Some(2), "the pass went on");
    // The piece alone is let through, so its failure is seen before the second page's first block.
    bench.stub.let_through(1);
    bench.until("the piece's failure", |bench| {
        ended(bench, 1).is_some() || ended(bench, 2).is_some()
    });
    assert_eq!(calls_at(&bench, look(false).ppi, 0).len(), 1);
    assert_eq!(ended(&bench, 1), Some(wire::PassEnd::Failed));
    assert_eq!(ended(&bench, 2), None);
    bench.stub.let_all();
    bench.settle();
    assert_eq!(ended(&bench, 2), None);
    assert!(whole(&trial, 2), "the second page to its end");
}

/// once another page is searched, the tiles of one that ended stay for its urgent reading and
/// go after it; those of one whose reading failed go at once.
#[test]
fn the_tiles_of_a_page_that_ended_stay_for_an_urgent_reading_alone() {
    use wire::PassEnd::{Broken, Failed, Stopped};
    for end in [Stopped, Failed, Broken] {
        let (mut bench, trial) = trial(&format!("k4-tiles-{end:?}"));
        let pass = &trial.passes[0];
        bring(&mut bench, &trial, end);
        bench.stub.let_through(0);
        pass.reading.once();
        bench.run("barcodes.read", json!({ "page": 2 }));
        bench.until("a block of the second page held", |bench| {
            begun(bench, 2).is_some() && flies(bench) && flying(bench)
        });
        let at_once = pass.told().let_go.contains(&1);
        assert_eq!(at_once, end == Broken, "{end:?}");
        assert_eq!(pass.told().ended[&1], Some(end), "the pass is told so");
        pass.reading.let_go();
        bench.stub.let_all();
        bench.settle();
        assert_eq!(pass.told().let_go, [1], "{end:?}: then they go");
        assert!(whole(&trial, 2), "{end:?}");
    }
}

/// Polls until the long reading begins again or the session is idle: one of them comes, whether a
/// command stopped the reading for good or not.
fn begun_again(bench: &mut Bench, long: &OneRead) -> bool {
    let start = crate::hang_tests::start();
    let mut quiet = 0;
    while long.begun() < 2 && quiet < 2 {
        start.check("the reading again, or the rest");
        bench.session.poll(&bench.jobs);
        let waits = bench.session.busy() || bench.session.wake_at().is_some();
        quiet = if waits { 0 } else { quiet + 1 };
        std::thread::sleep(Duration::from_millis(1));
    }
    long.begun() > 1
}

/// a long reading in work is stopped with the search, and the page asked again reads it. A
/// command that is no Stop, and whose plan names the page by the readings alone, leaves it due.
#[test]
fn a_stop_in_a_long_reading_leaves_it_due() {
    for stop in [true, false] {
        let (mut bench, trial) = trial(&format!("k4-long-{stop}"));
        let pass = &trial.passes[0];
        pass.long.once();
        bench.find();
        bench.until("the long reading", |_| pass.long.page() == 1);
        match stop {
            true => bench.run("barcodes.stop", json!({})),
            false => bench.run("barcodes.read", json!({ "pages": [] })),
        };
        let again = begun_again(&mut bench, &pass.long);
        assert_eq!(again, !stop, "stop {stop}: begun again");
        pass.long.let_go();
        if stop {
            assert_eq!(pass.long.page(), 0, "it ended");
            assert_eq!(pass.told().read, [""; 0]);
            bench.find();
        }
        bench.settle();
        assert_eq!(pass.told().read, [format!("{}/long", pass.key)]);
        assert!(whole(&trial, 1), "no block drawn again");
    }
}

/// The long reading of a page that has ended, no page in work, is stopped by the Stop of its search
/// and by Stop Drawing for good, and holds nothing back; a page stopped so hides no other's.
#[test]
fn a_stop_ends_the_long_reading_of_a_page_not_in_work() {
    let reads = |case: &str| {
        let (mut bench, trial) = trial(&format!("k4-ended-{case}"));
        trial.passes[0].long.once();
        bring(&mut bench, &trial, wire::PassEnd::Stopped);
        let long = Arc::clone(&trial.passes[0].long);
        bench.until("the long reading", |_| long.page() == 1);
        assert_eq!(bench.session.in_work(bench.window, Finder::BARCODES), None);
        (bench, trial, long)
    };
    for stop in ["barcodes.stop", "view.draw.stop"] {
        let (mut bench, _trial, long) = reads(stop);
        bench.run(stop, json!({}));
        // Not told to stop, it would be held for good.
        let mut codes = (bench.session.running.iter()).filter(|job| job.kind == Kind::Codes);
        assert!(codes.all(|job| job.log.stop.is_some()), "{stop}: stopped");
        assert!(!begun_again(&mut bench, &long), "{stop}: begun again");
        assert_eq!(long.page(), 0, "{stop}: it ended");
        assert!(!bench.session.search_due(bench.window), "{stop}: searched");
    }

    let (mut bench, trial, long) = reads("other");
    bench.run("barcodes.stop", json!({}));
    let reading = &trial.passes[0].reading;
    reading.once();
    bench.stub.let_through(2);
    bench.run("barcodes.read", json!({ "page": 2 }));
    // Held, the urgent reading of the first page keeps its tiles.
    bench.until("the urgent reading", |_| reading.page() == 1);
    held(&mut bench);
    bench.run("barcodes.stop", json!({}));
    assert_eq!(ended(&bench, 2), Some(wire::PassEnd::Stopped));
    reading.let_go();
    bench.until("the other page's long reading", |_| long.page() == 2);
    long.let_go();
}

/// A piece of the extension's own of an empty region at the page's corner names its page: a command
/// whose plan goes on with it leaves the page in work.
#[test]
fn a_native_piece_of_no_region_names_its_page() {
    let (mut bench, trial) = trial("k7-empty");
    bench.find();
    bench.settle();
    assert!(whole(&trial, 1));
    let look = Look {
        region: [0; 4],
        ..look(false)
    };
    trial.looks.due.lock().unwrap().push(look);
    bench.find();
    // Before any poll: a poll puts the page back in work by the piece.
    let work = bench.session.in_work(bench.window, Finder::BARCODES);
    assert_eq!(work, Some(1));
}

/// a page is drawn at the first resolution its pass takes its own plates at, as many as stand
/// on it; where it takes none, the page has failed with the pass's words and no call, and a frame
/// on it is read all the same.
#[test]
fn a_page_its_pass_finds_too_large_fails() {
    let (wide, high) = raster(PAGE, PPI);
    let pixels = u64::from(wide) * u64::from(high);
    // Of the inks of the file, the spots stand on pages 1 and 2 alone.
    let (mut bench, trial) = trial_at("k4-plates", &[PPI, 200], pixels * 4);
    bench.run("barcodes.read", json!({ "pages": [3, 1] }));
    bench.settle();
    let id = bench.session.views[&bench.window].document.unwrap();
    let spots = |page| census_spots(bench.session.info.get(&id), page);
    let plates = [3, 1].map(|page| plates_at(spots(page), PPI));
    assert!(plates[0] <= 4 && plates[1] > 4, "{plates:?}");
    assert_eq!([3, 1].map(|page| far(&bench, page).page.ppi), [PPI, 200]);
    let asked = [
        ((wide, high), plates[0]),
        ((wide, high), plates[1]),
        (raster(PAGE, 200), plates[1]),
    ];
    assert_eq!(trial.passes[0].told().fitted, asked);

    let (mut bench, trial) = trial_at("k4-large", &[PPI, 200], 1);
    bench.find();
    bench.settle();
    assert_eq!(ended(&bench, 1), Some(wire::PassEnd::Failed));
    let failed = format!("{:?}", far(&bench, 1).failed);
    assert!(failed.contains("too large"), "{failed}");
    assert_eq!(bench.stub.count(), 0, "no call");
    bench.frame([17.0, 9.0, 52.0, 29.0]);
    bench.settle();
    assert_eq!(trial.looks.framed.lock().unwrap().len(), 1, "a frame reads");
}

/// A page whose own plates fit a higher resolution than the engine's most waits for the census as a
/// large frame does, and begins once, by its own; after a census that failed it goes by the most.
/// Where the most fits too it waits for nothing.
#[test]
fn a_page_waits_for_a_census_that_decides_its_resolution() {
    let (wide, high) = raster(PAGE, PPI);
    let most = u64::from(wide) * u64::from(high) * (4 + most_spots(PPI)) as u64;
    let failed = || InfoState::Failed(crate::Error::new("info.read"));
    let cases = [
        ("reads", InfoState::Reading, most - 1),
        ("failed", failed(), most - 1),
        ("any", InfoState::Reading, u64::MAX),
    ];
    for (name, state, most) in cases {
        let (mut bench, _trial) = trial_at(&format!("census-{name}"), &[PPI, 200], most);
        let id = bench.session.views[&bench.window].document.unwrap();
        let known = bench.session.info.insert(id, state).expect("gathered");
        bench.find();
        bench.settle();
        if name == "reads" {
            assert!(begun(&bench, 1).is_none(), "{name}: it waits");
            assert_eq!(bench.stub.count(), 0, "{name}: no call");
            bench.session.info.insert(id, known);
            bench.settle();
        }
        let page = far(&bench, 1);
        let at = if name == "failed" { 200 } else { PPI };
        assert_eq!((page.page.ppi, page.next), (at, None), "{name}");
    }
}

/// a run goes through the pages asked in their order, whatever page is shown meanwhile; one
/// that fails is not the end of it. After it no store is left.
#[test]
fn a_run_of_pages_goes_on_past_one_that_fails() {
    let (mut bench, trial) = trial("k5");
    bench.go(2);
    bench.settle();
    bench.stub.let_through(1);
    bench.run("barcodes.read", json!({ "pages": [2, 3, 1] }));
    held(&mut bench);
    assert!(stored(&bench, bench.window));
    // Another page shown: the page in work is read to its end first.
    bench.go(1);
    bench.session.poll(&bench.jobs);
    bench.stub.let_all();
    bench.until("the second page of the run", |_| {
        !trial.passes[0].blocks(3).is_empty()
    });
    assert!(whole(&trial, 2), "the page in work to its end");
    let next = bench.stub.count() + 2;
    bench.stub.fails.store(next, Ordering::SeqCst);
    bench.settle();
    assert_eq!(pages_read(&bench, 0), [2, 3, 1]);
    let ends = [2, 3, 1].map(|page| ended(&bench, page));
    assert_eq!(ends, [None, Some(wire::PassEnd::Failed), None]);
    assert!(whole(&trial, 1) && !whole(&trial, 3));
    assert!(!stored(&bench, bench.window), "no store after the run");
}

/// each page of a run draws through a store of its own. By the engine's boxes a page is told
/// where it stands: `info_pdf`'s first, whose point (x, y) is shown at (2y, 2x) from the top left
/// corner, its trim box `[20 30 280 180]` (`boxes_read_as_shown` of `ifpdf-view-drawing`).
#[test]
fn each_page_of_a_run_draws_through_a_store_of_its_own() {
    let render = Arc::new(Stores::default());
    let (registrar, _trial) = placed(&[AT], u64::MAX);
    let stub = Arc::new(Stub::default());
    let mut bench = Bench::by(registrar, render.clone(), stub, "k5-stores", &inks_pdf());
    bench.settle();
    // The stores freed, each 50 ms late, and how many were at each reclaim.
    let freed = Arc::new(AtomicUsize::new(0));
    bench.session.stores_freed = Some(Arc::clone(&freed));
    let reclaims: Arc<Mutex<Vec<usize>>> = Arc::default();
    let at = Arc::clone(&reclaims);
    bench.session.set_reclaim(Some(Arc::new(move || {
        at.lock().unwrap().push(freed.load(Ordering::SeqCst));
    })));
    bench.run("barcodes.read", json!({ "pages": [1, 2, 3] }));
    bench.settle();
    // Ten seconds at the least: with no reclaim the count below fails.
    for _ in 0..500 {
        if !reclaims.lock().unwrap().is_empty() {
            break;
        }
        polls(&mut bench);
    }
    polls(&mut bench);
    assert_eq!(*reclaims.lock().unwrap(), [3], "once, all three freed");
    bench.session.set_reclaim(None);
    let stores = render.0.lock().unwrap().clone();
    let firsts: Vec<(usize, u64)> = (stores.iter().enumerate())
        .filter(|(at, (page, _))| *at == 0 || stores[at - 1].0 != *page)
        .map(|(_, call)| *call)
        .collect();
    assert_eq!(firsts, [(1, 0), (2, 0), (3, 0)], "{stores:?}");
    assert!(!stored(&bench, bench.window));

    bench.open("k5-boxes", &info_pdf());
    bench.find();
    bench.settle();
    let page = far(&bench, 1).page;
    assert_eq!(page.trim, Some([60.0, 40.0, 360.0, 560.0]));
    assert_eq!(page.to_page, [0.0, 0.5, 0.5, 0.0, 0.0, 0.0]);
}

/// The finders of a document and the check of its total coverage draw through one store, which goes
/// with the last of them. The finder asked last is inside its page
/// when the one asked first begins: one piece runs at a time.
#[test]
fn the_finders_of_a_document_share_a_store() {
    const MARK: u64 = 1_000_000;
    let (mut registrar, first) = placed(&[AT], u64::MAX);
    let last = Trial::open("shop.last", "last");
    last.passes[0].ppis.set(vec![AT]).unwrap();
    registrar.guest_module(Arc::new(last.maker())).unwrap();
    let stub = Stub::default();
    let mut bench = Bench::of_registrar(registrar, "shared", &inks_pdf(), stub);
    let w = bench.window;
    let id = bench.session.view(w).unwrap().document.unwrap();
    bench.stub.let_through(0);
    bench.run("last.read", json!({}));
    held(&mut bench);
    let most = bench.session.search_store;
    let document = bench.session.documents[&id].document.clone();
    let codes = &mut bench.session.documents.get_mut(&id).unwrap().codes;
    let user = User::Finder(Finder("last"));
    ifpdf_view_drawing::testing::fill_kept(&codes.own_store(user, &document, most), MARK);
    let from = bench.stub.stores.lock().unwrap().len();

    // The first finder draws a block; its next one is held.
    bench.run("barcodes.read", json!({}));
    bench.stub.let_through(2);
    bench.until("a block of the first finder", |_| {
        !first.passes[0].blocks(1).is_empty()
    });
    assert_eq!(last.passes[0].blocks(1).len(), 1, "inside its page");
    held(&mut bench);

    // The check: its calls go before the finders' next blocks.
    bench.stub.gate.store(true, Ordering::SeqCst);
    bench.run("coverage.measured", json!({ "on": true }));
    bench.session.views.get_mut(&w).unwrap().check = Some(COVERAGE);
    bench.stub.let_all();
    bench.until("a call of the check", |bench| bench.session.check_flying());
    assert_eq!(bench.session.finders_held(), MARK, "one store");
    bench.stub.gate.store(false, Ordering::SeqCst);

    bench.until("the first finder's end", |bench| {
        whole(&first, 1) && begun(bench, 1).is_some_and(|far| far.next.is_none())
    });
    assert!(!whole(&last, 1) && !bench.session.check_waited());
    assert!(stored(&bench, w), "the last finder draws through it still");
    bench.settle();
    assert!(whole(&last, 1) && !stored(&bench, w), "gone with the last");
    let stores = bench.stub.stores.lock().unwrap()[from..].to_vec();
    let ppi = bench.session.meter_ppi(w);
    assert!(stores.iter().any(|(at, _)| *at == ppi), "the check's");
    assert!(stores.iter().all(|(_, held)| *held == MARK), "{stores:?}");
}

/// The finders' stores of all documents keep the bound of one:
/// the one longest unused goes, but one a call draws through stays; a rise of the memory's pressure
/// leaves none.
#[test]
fn the_finders_stores_keep_one_bound() {
    use ifpdf_view_drawing::testing::fill_kept;
    const MB: u64 = 1_000_000;
    let (mut bench, _trial) = trial("bound");
    let second = other_window(&mut bench, "bound-other");
    let ids = [bench.window, second].map(|w| bench.session.view(w).unwrap().document.unwrap());
    bench.session.search_store = 10 * MB;
    for id in ids {
        fill_kept(&bench.session.documents[&id].kept, MB);
    }
    let own = ids.map(|id| bench.session.documents[&id].kept.held());
    let fill = |bench: &mut Bench, id: DocumentId| {
        let open = bench.session.documents.get_mut(&id).unwrap();
        let user = User::Finder(Finder::BARCODES);
        fill_kept(&open.codes.own_store(user, &open.document, 10 * MB), 6 * MB);
    };
    let bytes = |bench: &Bench| ids.map(|id| bench.session.documents[&id].codes.held() / MB);

    fill(&mut bench, ids[0]);
    fill(&mut bench, ids[1]);
    bench.session.poll(&bench.jobs);
    assert_eq!(bytes(&bench), [0, 6], "the one longest unused");

    // The first document's again, by a call that waits, and the second's used after it.
    bench.stub.let_through(0);
    bench.find();
    held(&mut bench);
    fill(&mut bench, ids[0]);
    let open = bench.session.documents.get_mut(&ids[1]).unwrap();
    let user = User::Finder(Finder::BARCODES);
    drop(open.codes.own_store(user, &open.document, 10 * MB));
    assert_eq!(bytes(&bench), [6, 6]);
    bench.session.poll(&bench.jobs);
    assert_eq!(bytes(&bench), [6, 0], "a call draws through the first");
    let kept = ids.map(|id| bench.session.documents[&id].kept.held());
    assert_eq!(kept, own, "the documents' own");

    bench.session.on_pressure(Pressure::Warning);
    assert_eq!(bench.session.finders_held(), 0, "under pressure");
    assert!(
        ids.iter()
            .all(|id| !bench.session.documents[id].codes.has_store())
    );
    bench.stub.let_all();
}

/// an urgent reading due while a long one runs stops it and goes first; the long one is then
/// asked again and comes to its end.
#[test]
fn an_urgent_reading_goes_first() {
    let (mut bench, trial) = trial("k6");
    let pass = &trial.passes[0];
    pass.long.once();
    bench.find();
    bench.until("the long reading", |_| pass.long.page() == 1);
    pass.reading.once();
    pass.reading.let_go();
    bench.until("the urgent one", |_| !pass.told().read.is_empty());
    assert_eq!(pass.told().read, [pass.key.as_str()]);
    pass.long.let_go();
    bench.settle();
    let long = format!("{}/long", pass.key);
    assert_eq!(pass.told().read, [pass.key.clone(), long]);
    assert_eq!((pass.reading.begun(), pass.long.begun()), (1, 2));
}

/// A piece of the first page, plain or in red: its region wider than a block.
fn look(red: bool) -> Look {
    Look {
        key: if red { "red" } else { "plain" },
        page: 1,
        region: [256, 256, 1792, 768],
        ppi: 1200,
        red,
    }
}

/// a native piece of a page runs on under a pan, a zoom, the deeper zoom, a reading of the
/// meter and a frame, one call never stopped; its extension's stop ends it, and asked again it is
/// drawn whole again; another file in its window takes it away.
#[test]
fn a_native_piece_runs_on_under_a_move() {
    for red in [false, true] {
        let (mut bench, trial) = trial(&format!("k7-{red}"));
        let w = bench.window;
        trial.looks.due.lock().unwrap().push(look(red));
        bench.stub.let_through(BLOCKS);
        bench.find();
        held(&mut bench);
        assert!(whole(&trial, 1), "after the page's blocks");
        bench.pan(-2.0);
        polls(&mut bench);
        bench.session.set_zoom(w, Zoom::Scale(2.0), None);
        polls(&mut bench);
        let at = (bench.session.view(w).unwrap())
            .user_point([100.0, 100.0])
            .expect("on the page");
        bench.session.set_deeper(w, Some((at, None, 2)));
        polls(&mut bench);
        bench.run("meter.point", json!({ "page": 1, "x": 100.0, "y": 100.0 }));
        polls(&mut bench);
        bench.frame([17.0, 9.0, 52.0, 29.0]);
        polls(&mut bench);
        assert_eq!(calls_at(&bench, 1200, 0), [], "neither stopped nor through");
        bench.run("barcodes.stop", json!({}));
        polls(&mut bench);
        bench.until("stopped", |bench| !calls_at(bench, 1200, 0).is_empty());
        bench.stub.let_all();
        bench.settle();
        assert!(!trial.looks.due.lock().unwrap().is_empty(), "not read");
        bench.find();
        bench.settle();
        let calls = calls_at(&bench, 1200, 0);
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert_eq!((calls[0].0, calls[0].1), (calls[1].0, true), "whole again");
        assert!(!calls[1].1);
        let came = trial.looks.came.lock().unwrap().clone();
        let (key, inks) = came.last().unwrap();
        let mut plates = INKS.map(str::to_string).to_vec();
        plates.extend(red.then(String::new));
        assert_eq!(
            (key.as_str(), inks.as_ref()),
            (look(red).key, Some(&plates))
        );

        // An opening in its own window: its piece goes with it.
        trial.looks.due.lock().unwrap().push(look(red));
        let from = bench.stub.count();
        bench.stub.let_through(0);
        bench.find();
        held(&mut bench);
        bench.open("k7-other", &inks_pdf());
        let after = calls_at(&bench, 1200, from);
        assert!(after.len() == 1 && after[0].1, "{after:?}");
    }
}

/// a native piece over the bound of the memory for its kind is told so with no call, and one of
/// the other kind is drawn.
#[test]
fn a_native_piece_over_its_bound_is_not_drawn() {
    for red in [false, true] {
        let (mut bench, trial) = trial(&format!("k7-bound-{red}"));
        for open in bench.session.documents.values_mut() {
            match red {
                true => open.codes.measure_bits = Some(1),
                false => open.codes.look_bits = Some(1),
            }
        }
        *trial.looks.due.lock().unwrap() = vec![look(red), look(!red)];
        bench.find();
        bench.settle();
        let came = trial.looks.came.lock().unwrap().clone();
        let came: Vec<_> = (came.iter())
            .map(|(key, inks)| (key.as_str(), inks.is_some()))
            .collect();
        let want = [(look(red).key, false), (look(!red).key, true)];
        assert_eq!(came, want);
        assert_eq!(calls_at(&bench, 1200, 0).len(), 1, "one drawn");
    }
}

/// With no census to come a native piece counts the engine's most plates, not the window's inks: a
/// page may draw inks the window does not know.
#[test]
fn a_native_piece_counts_the_most_plates_with_no_census() {
    let (mut bench, trial) = trial("k7-most");
    let look = look(false);
    let [x0, y0, x1, y1] = look.region;
    // The region is of whole tiles.
    let most = Bits::most(x1 - x0, y1 - y0) * (4 + most_spots(look.ppi)) as u64;
    let id = bench.session.views[&bench.window].document.unwrap();
    let failed = InfoState::Failed(crate::Error::new("info.read"));
    bench.session.info.insert(id, failed);
    let open = bench.session.documents.get_mut(&id).unwrap();
    open.codes.look_bits = Some(most - 1);
    trial.looks.due.lock().unwrap().push(look);
    bench.find();
    bench.settle();
    let came = trial.looks.came.lock().unwrap().clone();
    assert_eq!(came, [("plain".to_string(), None)], "over the bound");
    assert_eq!(calls_at(&bench, 1200, 0), [], "nothing drawn");
}

/// an ink's kind changed while a frame is read, or after it, brings the frame's piece again in
/// the inks as they are now.
#[test]
fn a_frame_is_read_again_in_other_inks() {
    for late in [false, true] {
        let (mut bench, trial) = trial(&format!("k8-{late}"));
        let framed = || trial.looks.framed.lock().unwrap().clone();
        if !late {
            bench.stub.let_through(0);
        }
        bench.frame([17.0, 9.0, 52.0, 29.0]);
        match late {
            true => bench.settle(),
            false => bench.until("the frame's piece held", flying),
        }
        bench.run("ink.kind", json!({ "ink": "Spot", "kind": "opaque" }));
        bench.session.poll(&bench.jobs);
        bench.stub.let_all();
        bench.settle();
        assert_eq!(bench.framed_state(), "Read", "late {late}");
        let window = bench.window.0;
        let wire::Answer::Inks(Some(inks)) =
            bench.session.answer_for_test(wire::Query::Inks { window })
        else {
            panic!("the inks");
        };
        let now = format!("{:?} {:?}", inks.listed, inks.substrate);
        assert_eq!(framed().last(), Some(&now), "late {late}: the inks now");
        let first = framed()[0].clone();
        assert_eq!(framed().len(), 2, "late {late}");
        assert_ne!(first, now);
    }
}

/// a pass and its store end with the switch of its extension: on again nothing is drawn until
/// it is asked, and then the page goes on.
#[test]
fn a_pass_ends_with_its_switch_and_its_window() {
    let (mut bench, trial) = trial("k9-switch");
    bench.stub.let_through(1);
    bench.find();
    held(&mut bench);
    let switch = |bench: &mut Bench, on: bool| {
        bench.run("app.extension", json!({ "id": BARCODES, "on": on }));
    };
    switch(&mut bench, false);
    assert!(!flying(&bench), "stopped before any poll");
    assert!(!stored(&bench, bench.window), "the store went");
    let through = bench.stub.through();
    bench.stub.let_all();
    bench.settle();
    switch(&mut bench, true);
    bench.settle();
    assert_eq!(bench.stub.through(), through, "nothing until asked");
    bench.find();
    bench.settle();
    assert!(whole(&trial, 1));

    // By its window: closed, or another file opened in it; the first window on the document goes on
    // with every block drawn so far.
    for closes in [true, false] {
        let (mut bench, trial) = self::trial(&format!("k9-window-{closes}"));
        let (first, second) = (bench.window, twin_window(&mut bench));
        bench.window = second;
        bench.stub.let_through(2);
        bench.find();
        held(&mut bench);
        assert!(stored(&bench, first));
        if closes {
            assert!(bench.session.close_window(second));
        } else {
            bench.open("k9-window-other", &layers_pdf());
        }
        bench.window = first;
        assert!(!stored(&bench, first), "closes {closes}: the store went");
        assert_eq!(trial.passes[0].told().forgotten, [0; 0]);
        bench.stub.let_all();
        bench.settle();
        assert_eq!(trial.passes[0].blocks(1).len(), 2, "nothing by itself");
        bench.find();
        bench.settle();
        assert!(whole(&trial, 1), "closes {closes}: each block once");
    }
}

/// a page searched to its end stays drawn for the other window on its document once the window
/// that searched it is closed, and under a choice of layers taken back; it is told with the choice
/// it is drawn under.
#[test]
fn a_page_searched_stays_with_the_other_window_of_its_document() {
    let (registrar, trial) = placed(&[AT], u64::MAX);
    let stub = Stub::default();
    let mut bench = Bench::of_registrar(registrar, "k9-stays", &layers_pdf(), stub);
    let (first, second) = (bench.window, twin_window(&mut bench));
    bench.find();
    bench.settle();
    let calls = bench.stub.count();
    bench.window = second;
    assert!(bench.session.close_window(first));
    bench.settle();
    bench.find();
    bench.settle();
    assert_eq!(bench.stub.count(), calls, "no block again");
    assert!(whole(&trial, 1));
    bench.layer(false);
    bench.settle();
    assert_eq!(bench.stub.count(), calls, "nothing by itself");
    bench.layer(true);
    bench.find();
    bench.settle();
    assert_eq!(bench.stub.count(), calls, "the former layers");
    let told = far(&bench, 1).page.layers;
    bench.layer(false);
    bench.find();
    bench.settle();
    let shown = bench.session.view(second).unwrap().layers.choice.options();
    assert_eq!(far(&bench, 1).page.layers, shown);
    assert_ne!(told, shown, "another choice");
}

/// [`trial`] with its pass from the top, its takes let through one by one.
fn from_top(name: &str) -> (Bench, Trial) {
    let (bench, trial) = trial(name);
    trial.passes[0].order.set(wire::BlockOrder::Top).unwrap();
    trial.passes[0].let_through(1);
    (bench, trial)
}

/// The promises of [`wire::TilePass::order`] over the calls as they came: each block taken and each
/// told is the lowest one of its page not told since its tiles last went, and no take begins within
/// another.
fn keeps_order(trial: &Trial) {
    let steps = trial.passes[0].told().steps.clone();
    let (mut next, mut within) = (HashMap::new(), None);
    for step in &steps {
        match *step {
            Step::Take(page, block) => {
                assert_eq!(within.replace((page, block)), None, "{step:?} of {steps:?}");
                let next = *next.entry(page).or_insert(0);
                assert_eq!(block, next, "{step:?} of {steps:?}");
            }
            Step::Made(page, block) => assert_eq!(within.take(), Some((page, block))),
            Step::Taken(page, block) => {
                let next = next.entry(page).or_insert(0);
                assert_eq!(block, *next, "{step:?} of {steps:?}");
                *next += 1;
            }
            Step::LetGo(page) => _ = next.insert(page, 0),
        }
    }
}

/// Polls until the take of the second block of the first page waits in its job, the first one told.
fn second_held(bench: &mut Bench, trial: &Trial) {
    bench.find();
    bench.until("the second take held", |_| trial.passes[0].held());
    assert_eq!(trial.passes[0].blocks(1), [0]);
}

/// from the top the blocks come by number, though the window shows another; whether it
/// shows the next one is told as in the other order.
#[test]
fn a_pass_from_the_top_draws_its_blocks_by_number() {
    let (mut bench, trial) = from_top("top");
    let pass = &trial.passes[0];
    pass.let_through(0);
    bench.pan(-340.0);
    bench.settle();
    bench.find();
    bench.until("the first take held", |_| pass.held());
    let page = far(&bench, 1);
    assert_eq!((page.page.shown, page.next), (vec![1], Some(false)));
    pass.let_through(1);
    bench.until("the second take held", |_| pass.held());
    assert_eq!(far(&bench, 1).next, Some(true));
    pass.let_through(usize::MAX);
    bench.settle();
    assert_eq!(pass.blocks(1), (0..BLOCKS).collect::<Vec<_>>());
    keeps_order(&trial);
}

/// a block stopped while its take runs is not told, though the take comes to its end, and
/// is taken again before any later one: stopped by a move, and by Stop Drawing in the window that
/// draws it once another window of the document has asked for the page.
#[test]
fn from_the_top_a_stopped_block_is_taken_again() {
    for twin in [false, true] {
        let (mut bench, trial) = from_top(&format!("top-stop-{twin}"));
        let (pass, first) = (&trial.passes[0], bench.window);
        let second = twin_window(&mut bench);
        second_held(&mut bench, &trial);
        if twin {
            bench.window = second;
            bench.find();
            bench.window = first;
            bench.run("view.draw.stop", json!({}));
        } else {
            bench.pan(-2.0);
            bench.session.poll(&bench.jobs);
        }
        assert!(!bench.session.flying().contains("Search"), "twin {twin}");
        pass.let_through(usize::MAX);
        bench.settle();
        assert!(whole(&trial, 1), "twin {twin}");
        let steps = pass.told().steps.clone();
        let takes = steps.iter().filter(|step| **step == Step::Take(1, 1));
        assert_eq!(takes.count(), 2, "twin {twin}: {steps:?}");
        keeps_order(&trial);
    }
}

/// a page let go with a block in its take, for a page asked in its window or in another of
/// the document, is told nothing of that block and begins from the first one: asked again after the
/// take's end and before it.
#[test]
fn from_the_top_a_page_let_go_begins_again() {
    for (elsewhere, at_once) in [(false, false), (false, true), (true, false), (true, true)] {
        let what = format!("elsewhere {elsewhere}, at once {at_once}");
        let (mut bench, trial) = from_top(&format!("top-go-{elsewhere}-{at_once}"));
        let (pass, first) = (&trial.passes[0], bench.window);
        let second = twin_window(&mut bench);
        second_held(&mut bench, &trial);
        bench.window = if elsewhere { second } else { first };
        bench.run("barcodes.read", json!({ "page": 2 }));
        bench.until("the tiles let go", |_| pass.told().let_go == [1]);
        assert!(bench.session.flying().contains("Search"), "{what}");
        bench.window = first;
        if !at_once {
            pass.let_through(usize::MAX);
            bench.settle();
            assert!(whole(&trial, 2), "{what}");
        }
        bench.find();
        polls(&mut bench);
        pass.let_through(usize::MAX);
        bench.settle();
        let again: Vec<usize> = [0].into_iter().chain(0..BLOCKS).collect();
        assert_eq!(pass.blocks(1), again, "{what}");
        keeps_order(&trial);
    }
}

/// a window closed with a block in its take: another window of the document takes no block
/// before that take has ended, and then the same one again.
#[test]
fn from_the_top_a_closed_window_s_take_ends_first() {
    let (mut bench, trial) = from_top("top-close");
    let (pass, first) = (&trial.passes[0], bench.window);
    let second = twin_window(&mut bench);
    second_held(&mut bench, &trial);
    assert!(bench.session.close_window(first));
    bench.window = second;
    bench.find();
    polls(&mut bench);
    pass.let_through(usize::MAX);
    // Not `until`: while the closed window's take ends the session counts no job and has no wake,
    // which `until` fails at. The job's end wakes the shipped window.
    let start = crate::hang_tests::start();
    while !whole(&trial, 1) {
        start.check("the page whole");
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(1));
    }
    keeps_order(&trial);
}

/// a turn of Show Whole Media Box lets go of a page searched, though the document stays;
/// asked again, the page is searched from its first block.
#[test]
fn a_turn_of_the_area_lets_go_of_the_page_searched() {
    let (registrar, _trial) = placed(&[AT], u64::MAX);
    let boxes = "/MediaBox [0 0 504 264] /CropBox [14 14 490 250]".to_string();
    let page = (boxes, "<< >>".to_string(), b"9 9 9 9 re f".to_vec());
    let file = ifpdf_view_document::testing::boxed_pages_pdf(&[page]);
    let mut bench = Bench::of_registrar(registrar, "pass-area", &file, Stub::default());
    for on in [true, false] {
        bench.find();
        bench.settle();
        assert!(begun(&bench, 1).is_some(), "{on}");
        assert_eq!(bench.stub.asked(AT, 0).len(), BLOCKS, "{on}");
        bench.run("view.media", json!({ "shown": on }));
        assert!(begun(&bench, 1).is_none(), "{on}");
        bench.settle();
        assert!(begun(&bench, 1).is_none(), "{on}, at rest");
        bench.stub.calls.lock().unwrap().clear();
    }
}
