//! The stand-ins made from finer tiles in memory: what a zoom out shows before the
//! engine answers, in which inks, a result too late and no job where there is
//! nothing to stand in for. The stub's plates are the same at every k, so a stand-in differs
//! from the cell's own tile, and the expected pictures come by the reduction's formula.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use ifpdf_view_drawing::{
    Part, Plate, Region, Render, Tile, TileKey, ViewImage, testing, tile_region,
};
use serde_json::{Value, json};

use super::inks::{PANTONE, points};
use super::over::pick;
use super::{A4, Bench, Folder, Stub};
use crate::milestones::{Inputs, Rule, Tracker};
use crate::session::schedule::{self, Purpose, Shown, picture_cells};
use crate::{BREAK, COVERAGE, CallRule, DisplayColor, MISREGISTRATION, Session, WindowId};

type Cell = (u32, u32);

/// A view of the ink document's first page under a smoothing mode, its opening drawn.
fn bench(name: &str, gated: bool, mode: &str) -> (Bench, Arc<Stub>, Folder) {
    let folder = Folder::new(name);
    let stub = Stub::known(Stub {
        numbered: false,
        ..Arc::into_inner(Stub::new(A4, gated)).unwrap()
    });
    let mut bench = Bench::new(stub.clone(), 2);
    points(&mut bench);
    bench.session.set_ground(false);
    bench.session.set_area(bench.window, 400.0, 300.0, 1.0);
    bench.run("view.smoothing.set", json!({ "mode": mode }));
    bench.open(&folder.file("inks.pdf", &testing_pdf()));
    bench.drain(&stub);
    (bench, stub, folder)
}

fn testing_pdf() -> Vec<u8> {
    ifpdf_view_document::testing::inks_pdf()
}

fn zoom(bench: &mut Bench, scale: f64) {
    bench.run("view.zoom.set", json!({ "scale": scale }));
}

fn pan(bench: &mut Bench, dy: f64) {
    bench.run("view.pan", json!({ "dy": dy }));
}

/// The level of 800 % sharp over an area, then over another past it, each with its margin: what
/// each pass drew.
fn two_areas(bench: &mut Bench, stub: &Stub) -> [Region; 2] {
    zoom(bench, 8.0);
    bench.drain(stub);
    let drawn = |bench: &Bench| bench.view().held.as_ref().expect("held").need.region;
    let first = drawn(bench);
    pan(bench, -600.0);
    bench.drain(stub);
    [first, drawn(bench)]
}

fn visible(bench: &Bench) -> Region {
    let view = bench.view();
    let held = view.held.as_ref().expect("held");
    view.visible(&held.need.field, view.ppi()).expect("seen")
}

/// The stand-ins drawn, bottom first.
fn stands(session: &Session, window: WindowId) -> Vec<Arc<ViewImage>> {
    let mut pictures = session.pictures(window);
    pictures.retain(|picture| picture.stand_in());
    pictures
}

fn cell(picture: &ViewImage) -> Cell {
    (picture.region.x / 256, picture.region.y / 256)
}

/// Polls until no composite job runs and the engine was asked since call `from`.
fn stood(bench: &mut Bench, stub: &Stub, from: usize) -> Vec<Arc<ViewImage>> {
    let window = bench.window;
    bench.poll_until(|session| {
        stub.calls() > from && session.view(window).unwrap().composing.is_none()
    });
    stands(&bench.session, window)
}

/// The pixels two regions share.
fn shared(a: Region, b: Region) -> u32 {
    let side =
        |a: u32, wide: u32, b: u32, other: u32| (a + wide).min(b + other).saturating_sub(a.max(b));
    side(a.x, a.width, b.x, b.width) * side(a.y, a.height, b.y, b.height)
}

/// What a stand-in must show: the stub's plates of a level twice finer by the reduction's formula
/// (v = ⌊(Σ + 2) / 4⌋, the rasters' rows level), composed as a held tile of those plates is.
fn expected(bench: &Bench, stand: &ViewImage) -> Vec<u8> {
    let view = bench.view();
    let document = bench.session.documents[&view.document.unwrap()]
        .document
        .clone();
    let region = stand.region;
    let mean = |index: usize, x: u32, y: u32| {
        let at = |dx, dy| u32::from(testing::value(1, index, 2 * x + dx, 2 * y + dy));
        ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8
    };
    let plates = testing::page_inks(1).into_iter().enumerate();
    let plates = plates.map(|(index, (name, equivalent))| {
        Plate::new(
            name,
            Some(equivalent),
            (region.y..region.y + region.height)
                .flat_map(|y| (region.x..region.x + region.width).map(move |x| mean(index, x, y)))
                .collect::<Vec<u8>>(),
        )
    });
    let (column, row) = cell(stand);
    let tile = Arc::new(Tile {
        key: TileKey {
            hash: document.hash(),
            options: view.layers.choice.options(),
            page: 1,
            ppi: stand.ppi,
            k: 2,
            column,
            row,
        },
        region,
        plates: plates.collect(),
        lines: None,
        ring: None,
        free: false,
    });
    let field = view.partial.as_ref().unwrap().need.field;
    let part = Part { region, k: 2 };
    let cells: Vec<_> = (picture_cells(&[tile], &field, region).into_iter())
        .map(|cell| (cell, part))
        .collect();
    let inks = view.shown_inks();
    let shown = Shown {
        covering: inks.clone(),
        composed: inks,
        fold: Vec::new(),
        treatment: view.treatment.clone(),
        printing: view.printing(),
        areas: None,
        wire: None,
        comments: None,
        weight: view.drawn().lines,
    };
    let render: Arc<dyn Render> = Stub::inks();
    let purpose = Purpose::Shown;
    let job = schedule::composite_job(render, document, cells, None, shown, purpose, false);
    let handle = bench.jobs.spawn(job);
    let made = loop {
        match handle.try_result() {
            Some(result) => break result.unwrap(),
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    };
    let made = made.downcast::<schedule::Composed>().unwrap();
    made.composites.into_iter().next().unwrap().0.rgba
}

/// The calls from `from`: page, ppi, region, `max_k`.
fn calls(stub: &Stub, from: usize) -> Vec<(usize, u32, Region, u8)> {
    let of = |index| {
        let (page, ppi, region) = stub.call(index);
        (page, ppi, region, stub.max_k(index))
    };
    (from..stub.calls()).map(of).collect()
}

/// Opens the quick pass's calls until the full one's first waits at its gate; its index.
fn sharp_waits(bench: &mut Bench, stub: &Stub, from: usize) -> usize {
    let mut start = crate::hang_tests::start();
    loop {
        bench.session.poll(&bench.jobs);
        for index in from..stub.calls() {
            if stub.max_k(index) > 1 {
                return index;
            }
            stub.open(index);
        }
        start.polled(&bench.session, "the full pass is asked");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// the areas sharp at 800 % are there at 400 % before the engine answers, each stand-in goes
/// with its cell's own tile, and what the engine is asked is the same.
#[test]
fn the_areas_seen_are_there_before_the_engine() {
    gain("2x2");
}


#[test]
fn the_areas_seen_are_there_with_no_smoothing() {
    gain("off");
}

fn gain(mode: &str) {
    let name = format!("14p3-s1-{mode}");
    let (mut bench, stub, _folder) = bench(&name, true, mode);
    bench.session.set_rough(false);
    let window = bench.window;
    let areas = two_areas(&mut bench, &stub);
    bench.session.set_call_rule(CallRule::Tiles);
    let mut tracker = Tracker::new(&bench.session, window, Rule::Drawn);
    let from = stub.calls();
    zoom(&mut bench, 4.0);
    let made = stood(&mut bench, &stub, from);
    assert!(
        bench.view().held_tiles().is_empty(),
        "no plates call returned"
    );
    let need = bench.view().partial.as_ref().unwrap().need.clone();
    for of in areas {
        let region = need.region;
        let half = Region {
            x: of.x / 2,
            y: of.y / 2,
            width: of.width / 2,
            height: of.height / 2,
        };
        let under: u32 = made.iter().map(|stand| shared(stand.region, half)).sum();
        assert!(under > 0);
        assert_eq!(under, shared(half, region), "{mode}: {half:?} is there");
    }
    for stand in &made {
        assert_eq!(
            stand.rgba,
            expected(&bench, stand),
            "{mode} {:?}",
            stand.region
        );
    }
    let over = made
        .iter()
        .find(|stand| shared(stand.region, need.visible) > 0);
    let over = over.expect("one seen").region;
    let middle = [over.x + over.width / 2, over.y + over.height / 2];
    let at = middle.map(|side| f64::from(side) * 72.0 / f64::from(need.ppi));
    let point = bench.view().from_shown(at).expect("on the page");
    let live = bench.session.meter_at(window, point);
    assert!(
        matches!(live, crate::Live::Wait),
        "the meter reads no stand-in"
    );
    let inputs = Inputs {
        raster: need.field.raster,
        visible: need.visible,
        full_k: None,
    };
    tracker.update(&bench.session, window, 1.0, Some(inputs));
    let reached = tracker.milestones();
    assert_eq!(
        (reached.first, reached.screen),
        (None, None),
        "no milestone"
    );

    let mut sharp = from;
    if mode != "off" {
        sharp = sharp_waits(&mut bench, &stub, from);
        let ks: Vec<u8> = (bench.session.pictures(window).iter())
            .map(|picture| picture.k())
            .collect();
        let first = ks.iter().position(|k| *k == 0).expect("stand-ins");
        assert!(ks[..first].contains(&1), "the quick tiles came: {ks:?}");
        assert!(ks[first..].iter().all(|k| *k == 0), "under them: {ks:?}");
        assert_eq!(ks[first..].len(), made.len());
    }
    // The own tiles one by one.
    let mut left: HashSet<Cell> = made.iter().map(|stand| cell(stand)).collect();
    for index in sharp.. {
        if index == stub.calls() {
            break;
        }
        let (_, _, region) = stub.call(index);
        bench.release(&stub, index);
        bench.poll_until(|session| {
            let view = session.view(window).unwrap();
            view.composing.is_none() && (stub.calls() > index + 1 || view.in_flight.is_none())
        });
        left.remove(&(region.x / 256, region.y / 256));
        let now = stands(&bench.session, window);
        let now: HashSet<Cell> = now.iter().map(|stand| cell(stand)).collect();
        assert_eq!(now, left, "{mode}: its cell's alone goes");
    }
    bench.drain(&stub);
    assert!(
        stands(&bench.session, window).is_empty(),
        "{mode}: none is left"
    );

    let name = format!("14p3-s1-never-{mode}");
    let (mut never, other, _folder) = self::bench(&name, true, mode);
    never.session.set_rough(false);
    never.session.set_call_rule(CallRule::Tiles);
    let since = other.calls();
    zoom(&mut never, 4.0);
    pan(&mut never, -300.0);
    never.drain(&other);
    assert_eq!(never.view().origin(), bench.view().origin());
    assert_eq!(
        calls(&stub, from),
        calls(&other, since),
        "{mode}: the calls"
    );
    let pictures = |bench: &Bench| bench.session.pictures(bench.window);
    assert!(pictures(&bench) == pictures(&never), "{mode}: the pictures");
    assert!(
        bench.view().shown() == never.view().shown(),
        "{mode}: the image"
    );
}

/// a pan past the need during the full pass, or a stop, leaves the stand-ins of the cells
/// still asked: the inks are the same.
#[test]
fn a_pan_and_a_stop_leave_the_stand_ins() {
    for stop in [false, true] {
        let name = format!("14p3-s1-kept-{stop}");
        let (mut bench, stub, _folder) = bench(&name, true, "2x2");
        let window = bench.window;
        two_areas(&mut bench, &stub);
        let from = stub.calls();
        zoom(&mut bench, 4.0);
        stood(&mut bench, &stub, from);
        sharp_waits(&mut bench, &stub, from);
        let mut before = stands(&bench.session, window);
        assert!(!before.is_empty());
        if stop {
            bench.run("view.draw.stop", json!({}));
        } else {
            pan(&mut bench, 600.0);
        }
        let need = |bench: &Bench| bench.view().partial.as_ref().unwrap().need.region;
        let old = need(&bench);
        bench.session.poll(&bench.jobs);
        let region = need(&bench);
        assert_eq!(region == old, stop, "a new need, or the same");
        before.retain(|stand| shared(stand.region, region) > 0);
        let after = stands(&bench.session, window);
        let stays = |old: &Arc<ViewImage>| after.iter().any(|new| Arc::ptr_eq(old, new));
        assert!(
            !before.is_empty() && before.iter().all(stays),
            "stop: {stop}"
        );
        bench.drain(&stub);
    }
}

/// at a level left after its quick pass its k 1 tiles come from memory at once: no visible
/// cell shows one bare at any poll where it gets a whole stand-in.
#[test]
fn no_quick_tile_from_memory_lies_bare() {
    let (mut bench, stub, _folder) = bench("14p3-s1-bare", false, "2x2");
    bench.session.set_rough(false);
    let window = bench.window;
    bench.session.set_rest(Duration::from_secs(3600));
    zoom(&mut bench, 4.0);
    bench.drain(&stub);
    zoom(&mut bench, 8.0);
    stub.composites_gated.store(true, Ordering::SeqCst);
    bench.poll_until(|session| {
        let view = session.view(window).unwrap();
        let held = view
            .held
            .as_ref()
            .is_some_and(|held| held.need.ppi == 576 && held.complete());
        held && view.in_flight.is_none() && view.composing.is_some()
    });
    let from = stub.calls();
    zoom(&mut bench, 4.0);
    bench.poll_until(|session| {
        let view = session.view(window).unwrap();
        let held = view
            .held
            .as_ref()
            .is_some_and(|held| held.need.ppi == 288 && held.complete());
        held && view.in_flight.is_none()
    });
    assert!(
        bench.view().composing.is_some(),
        "the last job of 800 % holds the slot"
    );
    assert_eq!(stub.calls(), from, "its k 1 tiles were in memory");
    stub.composites_gated.store(false, Ordering::SeqCst);
    stub.open_composites();
    let seen = visible(&bench);
    let mut bare: HashSet<Cell> = HashSet::new();
    // The guard alone: the end is the idleness that `Wait::polled` fails at.
    let (mut quick, start) = (false, crate::hang_tests::start());
    while bench.session.busy() {
        bench.session.poll(&bench.jobs);
        let mut pictures = bench.session.pictures(window);
        pictures
            .retain(|of| of.ppi == 288 && of.region.width <= 256 && shared(of.region, seen) > 0);
        let over: HashSet<Cell> = (pictures.iter())
            .filter(|of| of.k() == 0)
            .map(|of| cell(of))
            .collect();
        let under = pictures.iter().filter(|of| of.k() == 1).map(|of| cell(of));
        let under: Vec<Cell> = under.collect();
        quick |= !under.is_empty();
        bare.extend(under.into_iter().filter(|cell| !over.contains(cell)));
        start.check("the jobs end");
        std::thread::sleep(Duration::from_millis(1));
    }
    let raster = bench.view().held.as_ref().unwrap().need.field.raster;
    let mut whole = stands(&bench.session, window);
    whole.retain(|of| of.region == tile_region(cell(of).0, cell(of).1, raster));
    assert!(quick && !whole.is_empty());
    assert!(whole.iter().all(|of| !bare.contains(&cell(of))), "{bare:?}");
}

/// a stand-in is made as its own tile will be, whatever the inks, the substrate and the
/// tool, and goes with the inks it was made in.
#[test]
fn a_stand_in_is_treated_as_its_tile() {
    let (mut bench, stub, _folder) = bench("14p3-s2", true, "2x2");
    bench.session.set_rough(false);
    let window = bench.window;
    two_areas(&mut bench, &stub);
    let from = stub.calls();
    zoom(&mut bench, 4.0);
    let mut before = stood(&mut bench, &stub, from);
    let steps: [(&str, Value); 6] = [
        ("ink.visible", json!({ "ink": "Cyan", "on": false })),
        ("substrate.kind", json!({ "kind": "clear" })),
        ("ink.kind", json!({ "ink": "Magenta", "kind": "opaque" })),
        ("meter.limit", json!({ "percent": 120 })),
        ("check.pick", pick(COVERAGE, true)),
        ("coverage.fading", json!({ "percent": 20 })),
    ];
    for (command, settings) in steps {
        bench.run(command, settings);
        bench.session.poll(&bench.jobs);
        let old = |of: &Arc<ViewImage>| before.iter().any(|old| Arc::ptr_eq(old, of));
        let limit = command == "meter.limit";
        let stays = stands(&bench.session, window).iter().any(old);
        assert_eq!(stays, limit, "{command}: only an unseen limit leaves them");
        let made = stood(&mut bench, &stub, from);
        assert_eq!(made.len(), before.len(), "{command}: they come again");
        assert!(limit || *made != *before, "{command} shows");
        for stand in &made {
            let region = stand.region;
            assert!(
                stand.rgba == expected(&bench, stand),
                "{command} {region:?}"
            );
        }
        before = made;
    }
    bench.drain(&stub);
}

/// a job's stand-ins that come once the view is at another ppi, at the same composite
/// generation, go nowhere, and the new need gets its own.
#[test]
fn a_stand_in_too_late_is_not_placed() {
    let (mut bench, stub, _folder) = bench("14p3-s3", false, "2x2");
    let window = bench.window;
    bench.session.set_rest(Duration::from_secs(3600));
    for scale in [2.0, 4.0, 8.0] {
        zoom(&mut bench, scale);
        bench.drain(&stub);
    }
    stub.composites_gated.store(true, Ordering::SeqCst);
    let waits = |ppi: u32| {
        move |session: &Session| {
            let view = session.view(window).unwrap();
            let held = view.held.as_ref().is_some_and(|held| held.need.ppi == ppi);
            held && view.in_flight.is_none() && view.standing.is_some()
        }
    };
    zoom(&mut bench, 4.0);
    bench.poll_until(waits(288));
    let generation = bench.view().composite_generation;
    zoom(&mut bench, 2.0);
    bench.poll_until(waits(144));
    assert_eq!(bench.view().composite_generation, generation, "none raised");
    stub.composites_gated.store(false, Ordering::SeqCst);
    stub.open_composites();
    while bench.session.busy() {
        bench.session.poll(&bench.jobs);
        let late = stands(&bench.session, window)
            .iter()
            .any(|of| of.ppi != 144);
        assert!(!late, "a stand-in of 400 % at 200 %");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!stands(&bench.session, window).is_empty(), "its own came");
}

/// Draws to the end; whether a job of stand-ins was asked on the way.
fn asks(bench: &mut Bench, stub: &Stub) -> bool {
    // The guard alone: the end is the idleness that `Wait::polled` fails at.
    let (mut asked, start) = (false, crate::hang_tests::start());
    loop {
        stub.open_all();
        bench.session.poll(&bench.jobs);
        asked |= bench.view().standing.is_some();
        if !bench.session.busy() {
            return asked;
        }
        start.check("the jobs end");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// no job of stand-ins where no cell can have one, or needs none.
#[test]
fn no_stand_in_is_asked_in_vain() {
    let (mut bench, stub, _folder) = bench("14p3-s4", true, "2x2");
    let window = bench.window;
    zoom(&mut bench, 4.0);
    assert!(!asks(&mut bench, &stub), "past the finest level held");
    zoom(&mut bench, 8.0);
    assert!(!asks(&mut bench, &stub), "past the finest level held");
    zoom(&mut bench, 4.0);
    assert!(!asks(&mut bench, &stub), "a level complete in memory");
    // A pan past its need, the engine held back: the new cells alone are looked at.
    let old: HashSet<Cell> = bench.view().partial.as_ref().unwrap().own.clone();
    let from = stub.calls();
    pan(&mut bench, -600.0);
    stood(&mut bench, &stub, from);
    let partial = bench.view().partial.as_ref().unwrap();
    assert!(!old.is_empty() && !partial.looked.is_empty());
    assert!(partial.looked.is_disjoint(&old), "its own cells ask none");
    bench.drain(&stub);
    assert!(!asks(&mut bench, &stub), "a sharp view");
    bench.run("app.piece", json!({ "size": "256" }));
    assert!(!asks(&mut bench, &stub), "a Piece Size redraw");

    zoom(&mut bench, 8.0);
    bench.drain(&stub);
    bench.session.trial_start(window, PANTONE);
    bench
        .session
        .trial_color(window, DisplayColor::Rgb([1, 2, 3]));
    bench.drain(&stub);
    zoom(&mut bench, 2.0);
    assert!(!asks(&mut bench, &stub), "a trial's color");
    bench.session.trial_end(window);
    bench.drain(&stub);

    bench.run("misregistration.apart", json!({ "apart": 0.4 }));
    let tools = [
        ("check.pick", pick(BREAK, true)),
        ("check.pick", pick(MISREGISTRATION, true)),
        ("repeat.on", json!({})),
    ];
    for (command, settings) in tools {
        let (tool, scale) = (settings.to_string(), 3.0);
        bench.run(command, settings);
        zoom(&mut bench, 8.0);
        bench.drain(&stub);
        zoom(&mut bench, scale);
        assert!(!asks(&mut bench, &stub), "{command} {tool}");
        if command == "check.pick" {
            let id = if tool.contains(BREAK) {
                BREAK
            } else {
                MISREGISTRATION
            };
            bench.run(command, pick(id, false));
        }
        zoom(&mut bench, 8.0);
        bench.drain(&stub);
    }
}
