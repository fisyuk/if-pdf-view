//! where `Session::gauge_edge` finds the edges, through
//! the engine: shifted by Simulate Misregistration, in the copies of a repeat cut by their frames
//! and stepped closer by Overhang, none under a staggered cut, under the layers drawn, of the page shown
//! alone.
//!

use std::sync::{Arc, Weak};
use std::time::Duration;

use ifpdf_view_document::testing::{
    EDGES_LAYER, EDGES_MY, EDGES_PANEL, EDGES_TURNED, EDGES_X, OVERHANG_PAGE, OVERHANG_TRIM,
    SEAMLESS_PAGE, SEAMLESS_STEP, SEAMLESS_TRIM, SNAPS_CREASE, SNAPS_DISC, SNAPS_INSET, SNAPS_PAGE,
    SNAPS_UPRIGHT, SNAPS_WIDE, STAGGERED_DIE, boxed_pages_pdf, crop_rotated_pdf, edges_pdf,
    edges_turn, overhang_pdf, pages_pdf, seamless_pdf, snaps_pdf, staggered_pdf,
};
use ifpdf_view_document::{Document, MadeOf, Tilt};
use ifpdf_view_drawing::{CUT_PAGE_BYTES, EngineRender, KEPT_BYTES, Kept, PageBoxes, Painted};
use ifpdf_view_qc::{Apart, BUDGET, SHOWN_EPSILON};
use serde_json::json;

use super::super::breaks::settle;
use super::super::inks::points;
use super::super::layers::on_layer;
use super::super::over::pick;
use super::super::{A4, Bench, Folder, Stub};
use crate::gauge::GAUGE;
use crate::jobs::JobError;
use crate::session::Kind;
use crate::{MISREGISTRATION, PointerEvent, PointerKind, SurfacePoint};

/// The questions of a move whose answer comes late.
#[path = "catch_tests.rs"]
mod late;

const MM: f64 = 72.0 / 25.4;

/// `file` in a window that shows it whole at 300 ppi, the gauge in hand, settled.
fn opened(folder: &Folder, file: &[u8]) -> Bench {
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    points(&mut bench);
    bench.session.set_area(bench.window, 900.0, 900.0, 1.0);
    bench.open(&folder.file("edges.pdf", file));
    settle(&mut bench);
    bench.run("view.zoom.set", json!({ "scale": 300.0 / 72.0 }));
    bench.run("tool.pick", json!({ "id": GAUGE }));
    settle(&mut bench);
    assert_eq!(bench.view().ppi(), 300);
    bench
}

/// A logical pixel in shown points.
fn pixel(bench: &Bench) -> f64 {
    72.0 / f64::from(bench.view().ppi())
}

/// The place caught across a level line through `at` (shown points).
fn level(bench: &Bench, at: [f64; 2]) -> Option<f64> {
    bench.session.gauge_edge(bench.window, at, 0.0)
}

/// The thread that frees the walk this one let go of since the last look.
fn freed() -> Option<std::thread::JoinHandle<()>> {
    crate::session::geometry::FREED.take()
}

/// The shown point of a point of default user space.
fn shown(bench: &Bench, [x, y]: [f64; 2]) -> [f64; 2] {
    bench.view().shown_point(x, y).expect("the page's boxes")
}

/// The geometry walks of the window: in flight, of the view's generation.
fn walks(bench: &Bench) -> usize {
    let running = bench.session.running.iter();
    running.filter(|job| job.kind == Kind::Geometry).count()
}

fn near(found: Option<f64>, meant: f64, within: f64, what: &str) {
    let found = found.unwrap_or_else(|| panic!("{what}: caught"));
    assert!(
        (found - meant).abs() <= within,
        "{what}: {found} for {meant}"
    );
}

/// plain, shifted, repeated and lent edges; the layers and the page by the key; one walk a
/// key, none by a move; a strip given up at its budget.
#[test]
fn edges_where_the_print_stands() {
    let folder = Folder::new("146-t-g3");
    let mut bench = opened(&folder, &edges_pdf());
    let px = pixel(&bench);
    let generation = bench.view().geometry.generation;
    // One key, one walk: polls and a move start none.
    let at = bench.view().area_point(shown(&bench, EDGES_X)).unwrap();
    let event = PointerEvent {
        kind: PointerKind::Move,
        button: None,
        mods: Default::default(),
        surface: SurfacePoint { x: at[0], y: at[1] },
        page: bench.view().user_point(at),
    };
    bench.session.pointer(bench.window, &event);
    bench.session.poll(&bench.jobs);
    assert_eq!(walks(&bench), 0, "a move starts no walk");
    assert_eq!(bench.view().geometry.generation, generation);
    // The lone "x" from 4 pixels below its baseline, and the layer's line.
    let [x, y] = shown(&bench, EDGES_X);
    near(level(&bench, [x + 1.7, y + 4.0 * px]), y, 0.01, "the x");
    let [lx, ly] = shown(&bench, EDGES_LAYER);
    near(
        level(&bench, [lx + 4.0, ly + 3.0 * px]),
        ly,
        px / 2.0,
        "the layer",
    );

    // Simulate Misregistration at 2 mm, Yellow hidden: the M+Y text's baseline is Magenta's alone,
    // the panel's top edge Cyan's, each where its plate stands.
    let hash = ifpdf_view_document::sha256(&edges_pdf());
    let down = |seed: u32, ink: &str| {
        let apart = Apart {
            microns: 2000,
            document: hash,
            seed,
            tilt: Tilt::NONE,
        };
        apart.offset(ink, 300)[1]
    };
    let seed = (0..200).find(|seed| {
        let (magenta, cyan) = (down(*seed, "Magenta"), down(*seed, "Cyan"));
        let apart = (magenta - cyan).abs() >= 2;
        let across = |dy: i32| (2..=8).contains(&dy.abs());
        apart && across(magenta) && across(cyan)
    });
    let seed = seed.expect("a seed moving both 2 pixels at least, 2 apart");
    bench.run("misregistration.apart", json!({ "apart": 2.0 }));
    bench.run("misregistration.again", json!({ "seed": seed }));
    bench.run("check.pick", pick(MISREGISTRATION, true));
    bench.run("ink.visible", json!({ "ink": "Yellow", "on": false }));
    settle(&mut bench);
    let apart = bench.session.apart(bench.window).expect("a document");
    assert_eq!((apart.microns, apart.seed), (2000, seed));
    let by = |ink: &str| f64::from(apart.offset(ink, 300)[1]) * px;
    let [mx, my] = shown(&bench, EDGES_MY);
    let baseline = my + by("Magenta");
    near(
        level(&bench, [mx + 6.0, baseline + 3.0 * px]),
        baseline,
        px / 2.0,
        "the M+Y text's baseline, Magenta's",
    );
    let [left, _, _, top] = EDGES_PANEL;
    let [px0, py0] = shown(&bench, [left, top]);
    let edge = py0 + by("Cyan");
    near(
        level(&bench, [px0 + 60.0, edge + 3.0 * px]),
        edge,
        px / 2.0,
        "the panel's top edge, Cyan's",
    );
    bench.run("check.pick", pick(MISREGISTRATION, false));
    bench.run("ink.visible", json!({ "ink": "Yellow", "on": true }));
    settle(&mut bench);

    // The layer hidden: read again, its line is not caught; the "x" still is.
    let walked = bench.view().geometry.generation;
    on_layer(&mut bench, "layer.visible", "Line", Some(false)).expect("the layer");
    settle(&mut bench);
    assert!(bench.view().geometry.generation > walked, "read again");
    assert_eq!(
        level(&bench, [lx + 4.0, ly + 3.0 * px]),
        None,
        "a hidden layer"
    );
    near(
        level(&bench, [x + 1.7, y + 4.0 * px]),
        y,
        0.01,
        "the x again",
    );

    // Another page: nothing until its geometry comes, then its own edges.
    bench.run("view.page.next", json!({}));
    assert_eq!(
        level(&bench, [x + 1.7, y + 4.0 * px]),
        None,
        "the former page's"
    );
    settle(&mut bench);
    assert_eq!(walks(&bench), 0);
    assert!(bench.view().geometry.generation > walked + 1);
    // Page 2 turns page 1 by 24°: the lone "x"'s turned baseline from 4 pixels below it.
    let (size, degrees) = EDGES_TURNED;
    let [a, b, c, d, e, f] = edges_turn(size, degrees);
    let [ux, uy] = [EDGES_X[0] + 1.7, EDGES_X[1]];
    let on = shown(&bench, [a * ux + c * uy + e, b * ux + d * uy + f]);
    let [sin, cos] = ifpdf_view_qc::normal(degrees);
    let foot = [on[0] + 4.0 * px * sin, on[1] + 4.0 * px * cos];
    let found = bench.session.gauge_edge(bench.window, foot, degrees);
    near(found, on[0] * sin + on[1] * cos, 0.01, "page 2's x");




    let mut left = BUDGET;
    let found = bench
        .session
        .edge_within(bench.window, foot, degrees, &mut left);
    near(found, on[0] * sin + on[1] * cos, 0.01, "within the budget");
    let mut short = BUDGET - left - 1;
    let given_up = bench
        .session
        .edge_within(bench.window, foot, degrees, &mut short);
    assert_eq!(given_up, None, "a strip short of its work by one: free");
}




#[test]
fn edges_of_the_copies() {
    let folder = Folder::new("146-t-g3-copies");
    let mut bench = opened(&folder, &seamless_pdf());
    bench.run("repeat.on", json!({ "on": true }));
    settle(&mut bench);
    let px = pixel(&bench);
    let [_, _, right, _] = SEAMLESS_TRIM.map(|mm| f64::from(mm) * MM);
    // The right copy's left half of "Step", 3 mm past the seam, from 3 pixels above its top.
    let top = f64::from(SEAMLESS_STEP[0][1]) * MM;
    let foot = [right + 3.0 * MM, top - 3.0 * px];
    near(level(&bench, foot), top, px / 2.0, "the neighbor's bar");
    // "Out" outside the home frame's right edge, its top at 20 mm: cut away with the frame.
    let out = [right + 2.0 * MM, 20.0 * MM + 3.0 * px];
    assert_eq!(level(&bench, out), None, "past the home frame");

    // Overhang: Custom, the trim box grown by 4 mm on the right and 1.5 mm at the
    // bottom, stepped by 4 mm and 1.5 mm closer, so the step is the trim box's sides. The left
    // neighbor's Yellow, 2 mm out of its trim's right side over its top 2 mm, inside its frame,
    // lies at [12, 14] × [12, 14] mm; Yellow alone shown.
    let mut bench = opened(&folder, &overhang_pdf());
    bench.run("repeat.on", json!({}));
    let [l, t, r, b] = OVERHANG_TRIM.map(|mm| mm * MM);
    let height = OVERHANG_PAGE[1] * MM;
    let own = json!({ "page": 1, "left": l, "bottom": height - (b + 1.5 * MM),
        "right": r + 4.0 * MM, "top": height - t });
    bench.run("repeat.own", json!({ "rect": own }));
    let lend = json!({ "on": true, "horizontal": 4.0, "vertical": 1.5 });
    bench.run("repeat.overhang", lend);
    bench.run("ink.alone", json!({ "ink": "Yellow" }));
    settle(&mut bench);
    let px = pixel(&bench);
    let foot = [13.0 * MM, 14.0 * MM + 3.0 * px];
    near(
        level(&bench, foot),
        14.0 * MM,
        px / 2.0,
        "the neighbor's overhang",
    );
    // Off, the copies stand 64 mm apart: the neighbor's Yellow lies at 8 mm, cut by the frame.
    bench.run("repeat.overhang", json!({ "on": false }));
    settle(&mut bench);
    assert_eq!(level(&bench, foot), None, "no overhang");

    // A staggered cut: the die, not the frame, decides which copy a place shows. Column 2's top
    // step, where the copy above meets the home one: caught by the frame's grid with no cut; with
    // the cut that step of the home page is hidden, so nothing is caught.
    let mut bench = opened(&folder, &staggered_pdf());
    bench.run("repeat.on", json!({}));
    settle(&mut bench);
    let px = pixel(&bench);
    let [_, step] = STAGGERED_DIE[2];
    let foot = [36.0 * MM, step * MM - 3.0 * px];
    near(level(&bench, foot), step * MM, px, "the die's step, no cut");
    bench.run("repeat.stagger", json!({ "on": true }));
    settle(&mut bench);
    let cut = bench.view().repetition().and_then(|repeat| repeat.cut);
    assert!(cut.is_some(), "the cut in effect");
    assert_eq!(level(&bench, foot), None, "a staggered cut");
}

/// the last hold of a walk that a window lets go of is freed on a thread of its own, when
/// its page is turned and when its answer comes too late; a walk another window holds stays. Defect:
/// a page's paths freed on the thread that draws the window.
#[test]
fn a_walk_let_go_is_freed_elsewhere() {
    let folder = Folder::new("walk-let-go");
    let page = |place: u32| {
        let content = format!("{place} 10 m 60 40 l S").into_bytes();
        (String::from("<< >>"), content)
    };
    let pdf = pages_pdf(72.0, 72.0, &[page(10), page(20), page(30)]);
    let mut bench = opened(&folder, &pdf);
    let walk = |bench: &Bench, window| {
        let view = bench.session.view(window).expect("a view");
        let walk = bench.session.walk_held(view).expect("the walk is in");
        walk.as_ref().expect("walked").clone()
    };
    let gone = |walked: Weak<Painted>, what: &str| {
        let thread = freed().unwrap_or_else(|| panic!("{what}: freed elsewhere"));
        thread.join().expect("the thread ends");
        assert!(walked.upgrade().is_none(), "{what}: freed");
    };
    let window = bench.window;
    assert!(freed().is_none(), "nothing let go of yet");

    let walked = Arc::downgrade(walk(&bench, window).painted());
    bench.run("view.page.next", json!({}));
    bench.session.poll(&bench.jobs);
    gone(walked, "the page turned");
    settle(&mut bench);

    // An answer of the generation before this page's.
    let late = walk(&bench, window);
    let generation = bench.view().geometry.generation;
    bench.run("view.page.next", json!({}));
    bench.session.poll(&bench.jobs);
    assert!(freed().is_none(), "the answer holds it");
    let walked = Arc::downgrade(late.painted());
    (bench.session).apply_geometry(window, generation, Ok(Box::new(late)));
    gone(walked, "a late answer");
    settle(&mut bench);

    // A second window on the page.
    let second = bench.session.open_window();
    let view = bench.session.views[&window].clone();
    bench.session.views.insert(second, view);
    let held = Arc::downgrade(walk(&bench, second).painted());
    bench.run("view.page.previous", json!({}));
    bench.session.poll(&bench.jobs);
    settle(&mut bench);
    assert!(freed().is_none(), "the other window holds it");
    let stands = walk(&bench, second);
    let held = held.upgrade().expect("nobody freed it");
    assert!(Arc::ptr_eq(stands.painted(), &held), "and it stands");
}

/// a refusal is held for its key, asked as none; no poll starts its walk again. The
/// engine reads `edges_pdf()`, so its walk is taken out and a refusal of its generation applied.
#[test]
fn a_refusal_held() {
    let folder = Folder::new("146-refused");
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    points(&mut bench);
    bench.open(&folder.file("edges.pdf", &edges_pdf()));
    bench.drain(&stub);
    bench.run("tool.pick", json!({ "id": GAUGE }));
    bench.session.poll(&bench.jobs);
    assert_eq!(walks(&bench), 1, "the key's walk");
    bench
        .session
        .running
        .retain(|job| job.kind != Kind::Geometry);
    let generation = bench.view().geometry.generation;
    let refused = Err(JobError::Failed(crate::Error::new("draw.page")));
    bench
        .session
        .apply_geometry(bench.window, generation, refused);
    for _ in 0..3 {
        bench.session.poll(&bench.jobs);
    }
    assert_eq!(walks(&bench), 0, "a refusal held: no walk again");
    assert_eq!(level(&bench, shown(&bench, EDGES_X)), None);
}

/// a walk and letters the user stopped start again by a change of
/// the view, by another tool and by the catch switched on, by no poll; a stop with none of them in
/// flight holds nothing.
#[test]
fn a_stop_holds_the_walk() {
    let folder = Folder::new("stop-holds-the-walk");
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    points(&mut bench);
    bench.open(&folder.file("edges.pdf", &edges_pdf()));
    bench.drain(&stub);
    // The walks and the letters in flight after a poll.
    let polled = |bench: &mut Bench| {
        bench.session.poll(&bench.jobs);
        let of = |kind| {
            let running = bench.session.running.iter();
            running.filter(|job| job.kind == kind).count()
        };
        [of(Kind::Geometry), of(Kind::Letters)]
    };
    // The user's stop as the window sees it: what is in flight ends as stopped.
    let stop = |bench: &mut Bench| {
        bench.run("view.draw.stop", json!({}));
        (bench.session.running).retain(|job| !matches!(job.kind, Kind::Geometry | Kind::Letters));
        let (window, view) = (bench.window, bench.view());
        let (walk, letters) = (view.geometry.generation, view.letters.generation);
        let session = &mut bench.session;
        session.apply_geometry(window, walk, Err(JobError::Stopped));
        session.apply_letters(window, letters, Err(JobError::Stopped));
    };

    bench.run("tool.pick", json!({ "id": GAUGE }));
    assert_eq!(polled(&mut bench), [1, 1]);
    stop(&mut bench);
    for _ in 0..3 {
        assert_eq!(polled(&mut bench), [0, 0], "stopped");
    }
    bench.run("view.zoom.in", json!({}));
    assert_eq!(polled(&mut bench), [1, 1], "the view changed");
    stop(&mut bench);
    assert_eq!(polled(&mut bench), [0, 0], "stopped again");
    bench.run("tool.pick", json!({ "id": crate::TAPE }));
    assert_eq!(polled(&mut bench), [1, 0], "another tool");
    stop(&mut bench);
    assert_eq!(polled(&mut bench), [0, 0], "stopped again");
    bench.run("tape.snap", json!({ "on": false }));
    assert_eq!(polled(&mut bench), [0, 0], "the catch off");
    bench.run("tape.snap", json!({ "on": true }));
    assert_eq!(polled(&mut bench), [1, 0], "the catch on");

    // Nothing of them in flight.
    stop(&mut bench);
    bench.run("tool.pick", json!({ "id": crate::HAND }));
    assert_eq!(polled(&mut bench), [0, 0]);
    stop(&mut bench);
    bench.run("tool.pick", json!({ "id": GAUGE }));
    assert_eq!(polled(&mut bench), [1, 1], "nothing was stopped");
}

/// one walk of a page for all who read it, by the holder's
/// count of the walks started. Defects: a taker that walks for itself; a staggered cut that looks for
/// a walk by its layers, or loses the ink of what is off.
#[test]
fn one_walk_of_a_page() {
    let folder = Folder::new("one-walk-of-a-page");
    let started = |bench: &Bench| bench.session.kept_walks_started();
    // A second window on the document of the first.
    let twin = |bench: &mut Bench| {
        let second = bench.session.open_window();
        let view = bench.session.views[&bench.window].clone();
        bench.session.views.insert(second, view);
        second
    };
    let shown = |file: &[u8]| {
        let mut bench = Bench::new(Arc::new(EngineRender), 2);
        points(&mut bench);
        bench.session.set_area(bench.window, 900.0, 900.0, 1.0);
        bench.open(&folder.file("page.pdf", file));
        settle(&mut bench);
        bench
    };
    let gauge = json!({ "id": GAUGE });
    let walk = |bench: &Bench, window| {
        let view = bench.session.view(window).expect("a view");
        let walk = bench.session.walk_held(view).expect("the walk is in");
        walk.as_ref().expect("walked").clone()
    };

    // Two windows on one page.
    let mut bench = shown(&edges_pdf());
    let (one, two) = (bench.window, twin(&mut bench));
    bench.run_in(one, "tool.pick", gauge.clone());
    bench.run_in(two, "tool.pick", gauge.clone());
    settle(&mut bench);
    assert_eq!(started(&bench), 1, "two windows");
    assert!(walk(&bench, one).same(&walk(&bench, two)));

    // A staggered cut by "Die cut", whose layer the file has off: with no walk held, beside the same
    // window's gauge, and in a second window that shows the layer beside the first's gauge.
    let faces = |bench: &Bench| -> Vec<String> {
        let open = bench.session.documents.values().next().expect("open");
        assert!(!open.dies.is_empty(), "the die is read");
        (open.dies.iter().map(|die| format!("{:?}", die.read))).collect()
    };
    let stagger = |bench: &mut Bench, window| {
        bench.run_in(window, "repeat.on", json!({}));
        let cut = json!({ "on": true, "ink": "Die cut" });
        bench.run_in(window, "repeat.stagger", cut);
        settle(bench);
        let view = bench.session.view(window).expect("a view");
        let cut = view.repetition().and_then(|repeat| repeat.cut);
        assert!(cut.is_some(), "the cut in effect");
    };
    let mut bench = shown(&staggered_pdf());
    let window = bench.window;
    stagger(&mut bench, window);
    let alone = faces(&bench);
    assert_eq!(started(&bench), 1, "the die's own walk");

    let mut bench = shown(&staggered_pdf());
    let window = bench.window;
    bench.run("tool.pick", gauge.clone());
    settle(&mut bench);
    stagger(&mut bench, window);
    assert_eq!(started(&bench), 1, "the gauge's walk serves the die");
    assert_eq!(faces(&bench), alone);

    let mut bench = shown(&staggered_pdf());
    let (one, two) = (bench.window, twin(&mut bench));
    bench.window = two;
    on_layer(&mut bench, "layer.visible", "Die line", Some(true)).expect("the layer");
    bench.window = one;
    bench.run_in(one, "tool.pick", gauge);
    settle(&mut bench);
    let layers = [one, two].map(|window| bench.session.view(window).map(|v| v.drawn().layers));
    assert_ne!(layers[0], layers[1], "the layer is off in one window alone");
    stagger(&mut bench, two);
    assert_eq!(started(&bench), 1, "a walk under other layers serves it");
    assert_eq!(faces(&bench), alone);

    // A drawing, drawn one sample to a pixel, measured.
    let lines = b"10 10 m 60 40 l S 10 40 m 60 10 l S".to_vec();
    let pdf = pages_pdf(72.0, 72.0, &[(String::from("<< >>"), lines)]);
    let mut bench = shown(&pdf);
    let made = MadeOf {
        id: String::from("test.lines"),
        format: String::from("Lines"),
        bytes: 1,
        hash: [0; 32],
        hash_time: Duration::ZERO,
        time: Duration::ZERO,
        lines: true,
    };
    let document = Document::open_made(pdf, made).expect("the drawing opens");
    let open = bench.session.documents.values_mut().next().expect("open");
    open.kept = Kept::with_cut_pages(&document, KEPT_BYTES, CUT_PAGE_BYTES);
    open.document = document;
    let window = bench.window;
    bench.session.with_view(window, |view| view.lines = true);
    bench.run("tool.pick", json!({ "id": crate::TAPE }));
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    settle(&mut bench);
    let held = walk(&bench, window).painted().bytes();
    assert!(held > 0, "measured");
    let open = bench.session.documents.values().next().expect("open");
    assert_eq!(open.kept.held() - open.kept.store_held(), held, "once");
    assert_eq!(started(&bench), 1, "the tiles and the tape");
}

/// The place snapped to from `by` pixels beside `meant`, both shown points.
fn snap(bench: &Bench, meant: [f64; 2], by: [f64; 2]) -> Option<[f64; 2]> {
    let px = pixel(bench);
    let at = [meant[0] + by[0] * px, meant[1] + by[1] * px];
    let place = bench.session.snap_place(bench.window, at, None);
    place.map(|place| place.at)
}

#[track_caller]
fn stands(found: Option<[f64; 2]>, meant: [f64; 2], what: &str) {
    let found = found.unwrap_or_else(|| panic!("{what}: caught"));
    let off = (found[0] - meant[0]).hypot(found[1] - meant[1]);
    assert!(off <= 0.005, "{what}: {found:?} for {meant:?}");
}


#[test]
fn places_of_a_measure() {
    let folder = Folder::new("snap-places");
    let mut bench = opened(&folder, &snaps_pdf());
    let [w, h] = SNAPS_PAGE;
    let ([one, two], _) = SNAPS_UPRIGHT;
    // Shown points, y down.
    let crease = h - SNAPS_CREASE.1;
    let crossing = [one, crease];
    let [left, top, right, bottom] = SNAPS_INSET;
    let trim = [[left, top], [w - right, h - bottom]];
    let page = [w, h];

    stands(
        snap(&bench, crossing, [4.0, -4.0]),
        crossing,
        "the crossing",
    );
    // The dashes begin at 17 and go on by 10: 63 to 67 is a gap, 57 the start of a dash.
    let gap = [65.0, crease];
    stands(snap(&bench, gap, [0.0, 4.0]), gap, "the crease in a gap");
    let beside = [57.0 + 3.0 * pixel(&bench), crease];
    stands(snap(&bench, beside, [0.0, 0.5]), beside, "no dash's end");
    // Away from the crease the two upright lines, by their middles from either side.
    let at = |x: f64, by: f64| snap(&bench, [x, 80.0], [by, 0.0]).expect("an upright line");
    let apart = at(two, -3.0)[0] - at(one, 4.0)[0];
    assert!((apart / MM - 40.0).abs() <= 0.01, "{apart}");
    let ([_, end], y, wide) = SNAPS_WIDE;
    let side = h - y - wide / 2.0;
    let on = [100.0, side];
    stands(snap(&bench, on, [0.0, -4.0]), on, "a wide stroke's side");
    let corner = [end, side];
    stands(snap(&bench, corner, [3.0, -3.0]), corner, "its corner");
    let ([cx, cy], r) = SNAPS_DISC;
    let first = [cx + r, h - cy];
    let found = snap(&bench, first, [2.0, 3.0]).expect("the disc");
    let off = (found[0] - cx).hypot(found[1] - (h - cy));
    assert!((off - r).abs() <= 0.02, "on the disc: {off}");
    let along = (found[1] - first[1]) / pixel(&bench);
    assert!((2.0..4.0).contains(&along), "not its first point: {along}");

    // The boxes shown and not; the page's own edge always.
    let corners = |bench: &Bench, shown: bool, what: &str| {
        for (corner, by) in trim.into_iter().zip([[3.0, 3.0], [-3.0, -3.0]]) {
            let found = snap(bench, corner, by);
            if shown {
                stands(found, corner, what);
            } else {
                assert_eq!(found, None, "{what}: a box not shown");
            }
        }
        stands(snap(bench, page, [-3.0, -3.0]), page, what);
    };
    corners(&bench, false, "plain");
    bench.run("view.boxes", json!({}));
    assert!(bench.view().boxes_shown());
    corners(&bench, true, "the boxes shown");

    // The view turned, and mirrored: the same shown points.
    bench.run("view.turn.clockwise", json!({}));
    for what in ["turned", "turned and mirrored"] {
        corners(&bench, true, what);
        stands(snap(&bench, crossing, [4.0, -4.0]), crossing, what);
        bench.run("view.mirror", json!({}));
    }
    bench.run("view.turn.counterclockwise", json!({}));

    // The upright lines' ink hidden: the crease alone.
    bench.run("ink.visible", json!({ "ink": "Magenta", "on": false }));
    settle(&mut bench);
    let on = [one + 4.0 * pixel(&bench), crease];
    stands(snap(&bench, on, [0.0, -4.0]), on, "no crossing");
}

/// Before the page's walk is done its edge and its boxes answer alone, an end's question and a line's;
/// the page's edge after a strip given up too. No side past the stage is caught.
#[test]
fn boxes_before_the_walk() {
    let folder = Folder::new("snap-before-the-walk");
    let mut bench = opened(&folder, &snaps_pdf());
    let px = pixel(&bench);
    let foot = [100.0, SNAPS_PAGE[1] - 3.0 * px];
    let given_up = (bench.session).edge_within(bench.window, foot, 0.0, &mut 0);
    near(given_up, SNAPS_PAGE[1], 1e-9, "no work left");
    bench.run("view.boxes", json!({}));
    bench.session.with_view(bench.window, |view| {
        view.geometry = Default::default();
    });
    let [w, h] = SNAPS_PAGE;
    let [left, top, ..] = SNAPS_INSET;
    let trim = [left, top];
    stands(snap(&bench, trim, [3.0, 3.0]), trim, "the trim box");
    stands(snap(&bench, [w, h], [-3.0, -3.0]), [w, h], "the page");
    let crossing = [SNAPS_UPRIGHT.0[0], h - SNAPS_CREASE.1];
    assert_eq!(snap(&bench, crossing, [4.0, -4.0]), None, "no lines yet");

    let edge = |bench: &Bench, at, angle| bench.session.gauge_edge(bench.window, at, angle);
    let (below, beside) = ([100.0, top + 3.0 * px], [left - 3.0 * px, 80.0]);
    near(edge(&bench, below, 0.0), top, 1e-9, "the trim box, level");
    near(
        edge(&bench, beside, 90.0),
        left,
        1e-9,
        "the trim box, upright",
    );
    near(edge(&bench, foot, 0.0), h, 1e-9, "the page's edge");
    bench.run("view.boxes", json!({}));
    assert_eq!(edge(&bench, below, 0.0), None, "the boxes hidden");
    near(edge(&bench, foot, 0.0), h, 1e-9, "the page's edge still");
    bench.run("repeat.on", json!({ "on": true }));
    assert!(bench.view().repetition().is_some());
    assert_eq!(edge(&bench, foot, 0.0), None, "the page repeated");

    // The MediaBox reaches 30 points past the page shown: over its left, for the page is turned.
    let mut bench = opened(&folder, &crop_rotated_pdf());
    bench.run("view.boxes", json!({}));
    let px = pixel(&bench);
    let page = [0.0, 100.0];
    near(edge(&bench, page, 90.0), 0.0, 1e-9, "the page's edge");
    let media = shown(&bench, [150.0, 0.0]);
    assert!(media[0] < -20.0, "{media:?}");
    let at = [media[0] + 3.0 * px, media[1]];
    assert_eq!(edge(&bench, at, 90.0), None, "a side past the stage");

    // The engine gives a page's size in `f32`, so a side of the page stands past the stage: an A4's
    // top, an A4's top and right, and by two roundings the right of a sheet of 4.6 m whose shown box
    // does not begin at 0.
    let a4 = |w, h| format!("/MediaBox [0 0 {w} {h}]");
    let sheet = "/MediaBox [0 0 13176.4331 700] /CropBox [136.063 136.063 13175.4331 641.8898]";
    for (boxes, sides, past) in [
        (a4(595.32, 841.92), [true, false], 1e-5),
        (a4(595.2756, 841.8898), [true, true], 1e-5),
        (sheet.to_string(), [false, true], SHOWN_EPSILON),
    ] {
        let page = (boxes.clone(), "<< >>".to_string(), Vec::new());
        let bench = opened(&folder, &boxed_pages_pdf(&[page]));
        let view = bench.view();
        let [w, h] = view.size.expect("a page");
        let Some(Ok(PageBoxes { crop, .. })) = &view.boxes else {
            panic!("{boxes}: its boxes");
        };
        let over = [-crop.rect.top, crop.rect.right - w];
        assert_eq!(over.map(|over| over > past), sides, "{boxes}: {over:?}");
        let off = 3.0 * pixel(&bench);
        for (at, angle, meant, what) in [
            ([100.0, off], 0.0, 0.0, "the top"),
            ([100.0, h - off], 0.0, h, "the bottom"),
            ([off, 100.0], 90.0, 0.0, "the left"),
            ([w - off, 100.0], 90.0, w, "the right"),
        ] {
            near(
                edge(&bench, at, angle),
                meant,
                1e-3,
                &format!("{boxes}: {what}"),
            );
        }
        for (place, by, what) in [
            ([100.0, 0.0], [0.0, 3.0], "the top"),
            ([w, 100.0], [-3.0, 0.0], "the right"),
            ([w, 0.0], [-3.0, 3.0], "the corner"),
        ] {
            stands(
                snap(&bench, place, by),
                place,
                &format!("{boxes}: {what}, for an end"),
            );
        }
    }
}

/// a line the frame cuts at the seam has no end there.
#[test]
fn no_end_at_the_seam() {
    let folder = Folder::new("snap-seam");
    let mut bench = opened(&folder, &seamless_pdf());
    bench.run("repeat.on", json!({}));
    // A frame of its own, 5 mm inside the trim box at the left and the right and 5 mm over its top:
    // the solid's top side goes on over the seam, cut there in both copies.
    let height = f64::from(SEAMLESS_PAGE[1]) * MM;
    let [left, top, right, _] = SEAMLESS_TRIM.map(|mm| f64::from(mm) * MM);
    let (inside, seam) = (left + 5.0 * MM, right - 5.0 * MM);
    let own = json!({ "page": 1, "left": inside, "bottom": height - (top + 30.0 * MM),
        "right": seam, "top": height - (top - 5.0 * MM) });
    bench.run("repeat.own", json!({ "rect": own }));
    settle(&mut bench);
    assert_eq!(
        bench.view().frame().map(|[_, _, right, _]| right),
        Some(seam)
    );
    let px = pixel(&bench);
    for by in [-3.0, 3.0] {
        let on = [seam + by * px, top];
        stands(snap(&bench, on, [0.0, -2.0]), on, "the line, no end");
    }
}
