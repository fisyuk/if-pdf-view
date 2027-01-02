//! what a question gets whose work is not done in its move.

use std::time::{Duration, Instant};

use ifpdf_view_document::Tilt;
use ifpdf_view_document::testing::{EDGES_PAGE, EDGES_PANEL, EDGES_X, edges_pdf};
use ifpdf_view_qc::{BUDGET, LATE_BUDGET};
use serde_json::json;

use super::super::super::{Bench, Folder};
use super::settle;
use super::{level, near, opened, pixel, shown};
use crate::CatchWork::{Frame, Kept, Later};
use crate::jobs::JobError;
use crate::session::Kind;
use crate::{CatchWork, PointerEvent, PointerKind, SurfacePoint};

/// A move at the shown point `at` is given to a tool that asks as `asks` does: its answers, and whether
/// a question is open.
fn gives<T>(
    bench: &Bench,
    work: CatchWork,
    at: [f64; 2],
    now: Instant,
    asks: impl FnOnce() -> T,
) -> (T, bool) {
    let [x, y] = bench.view().area_point(at).expect("shown");
    let event = PointerEvent {
        kind: PointerKind::Move,
        button: None,
        mods: Default::default(),
        surface: SurfacePoint { x, y },
        page: None,
    };
    bench.session.catch_tells(bench.window, work, &event, now);
    let answers = asks();
    (answers, bench.session.catch_told())
}

/// Another view, and back.
type Change<'a> = &'a dyn Fn(&mut Bench, bool);

/// Such a move whose one question is the edge across a level line through its point.
fn lines(bench: &Bench, work: CatchWork, at: [f64; 2]) -> (Option<f64>, bool) {
    gives(bench, work, at, Instant::now(), || level(bench, at))
}

/// Polls until the newest move waits for its answers alone.
fn comes(bench: &mut Bench) {
    let start = Instant::now();
    loop {
        bench.session.poll(&bench.jobs);
        let waits = bench.session.catch_waits(bench.window);
        if waits.is_some_and(|(_, work)| work == Kept) {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "no answer comes");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The number of the question whose job runs in the window.
fn flies(bench: &Bench) -> Option<u64> {
    let mut running = bench.session.running.iter();
    let job = running.find(|job| job.kind == Kind::Catch);
    job.map(|job| job.generation)
}

/// Nothing waits and no poll starts a job: until one told to stop has ended, and in three polls more.
#[track_caller]
fn rests(bench: &mut Bench, what: &str) {
    let jobs = bench.session.catch_counts().jobs;
    let start = Instant::now();
    let mut idle = 0;
    while idle < 3 {
        bench.session.poll(&bench.jobs);
        assert_eq!(bench.session.catch_waits(bench.window), None, "{what}");
        assert_eq!(bench.session.catch_counts().jobs, jobs, "{what}");
        if flies(bench).is_none() {
            idle += 1;
            continue;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "{what}: it ends");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_late_catch() {
    let folder = Folder::new("late-catch");
    let mut bench = opened(&folder, &edges_pdf());
    let px = pixel(&bench);
    let [x, y] = shown(&bench, EDGES_X);
    let beside = |by: f64| [x + 1.7, y + by * px];
    // No frame has work: every answer is the job's.
    bench.session.set_catch_work(0, LATE_BUDGET);

    // Nothing at first, then what a question in place finds.
    assert_eq!(lines(&bench, Frame, beside(4.0)), (None, true), "no work");
    comes(&mut bench);
    let (found, open) = lines(&bench, Kept, beside(4.0));
    assert!(!open);
    near(found, y, 0.01, "the x, late");
    rests(&mut bench, "answered");
    let window = bench.window;
    let snap = |bench: &Bench, at| {
        bench
            .session
            .snap_place(window, at, None)
            .map(|place| place.at)
    };
    let places = |bench: &Bench, work, at| {
        let asks = || snap(bench, at);
        gives(bench, work, at, Instant::now(), asks)
    };
    let foot = [x + 2.0 * px, y + 2.0 * px];
    let meant = snap(&bench, foot);
    assert!(meant.is_some(), "a place of the x");
    assert_eq!(places(&bench, Frame, foot), (None, true));
    comes(&mut bench);
    assert_eq!(places(&bench, Kept, foot), (meant, false));

    // Beside the page's edge, where nothing is painted: that edge with no work, and after a job
    // that gave up, which no poll starts again.
    bench.session.set_catch_work(0, 0);
    let side = [3.0 * px, shown(&bench, [0.0, 0.5 * (150.0 + 170.0)])[1]];
    let edge = Some([0.0, side[1]]);
    assert!(side[1] < EDGES_PAGE[1]);
    assert_eq!(places(&bench, Frame, side), (edge, true), "no work");
    comes(&mut bench);
    assert_eq!(places(&bench, Kept, side), (edge, false), "given up");
    rests(&mut bench, "given up");
    bench.session.set_catch_work(0, LATE_BUDGET);

    // A flies, then the pointer moves on: A's job goes on, and its place holds the line near it
    // until the move's own answers come.
    assert_eq!(lines(&bench, Frame, beside(4.0)), (None, true));
    bench.session.poll(&bench.jobs);
    let first = flies(&bench).expect("A's job");
    let [left, _, _, top] = EDGES_PANEL;
    let panel = shown(&bench, [left + 60.0, top]);
    let asks = |bench: &Bench, work| {
        let at = beside(2.0);
        let three = || {
            let far = [panel[0], panel[1] + 3.0 * px];
            [at, beside(10.0), far].map(|at| level(bench, at))
        };
        gives(bench, work, at, Instant::now(), three)
    };
    assert_eq!(asks(&bench, Frame), ([None; 3], true), "A has not ended");
    assert_eq!(flies(&bench), Some(first), "A's job goes on");
    let start = Instant::now();
    while flies(&bench) == Some(first) {
        assert!(start.elapsed() < Duration::from_secs(10), "A's job ends");
        std::thread::sleep(Duration::from_millis(1));
        bench.session.poll(&bench.jobs);
    }
    let ([held, far, other], open) = asks(&bench, Later);
    assert!(open);
    near(held, y, 0.01, "2 pixels from A's place");
    assert_eq!((far, other), (None, None), "out of reach of it");
    assert_eq!(asks(&bench, Frame).0, [held, None, None]);
    comes(&mut bench);
    let (own, open) = asks(&bench, Kept);
    assert!(!open);
    let full = [
        level(&bench, beside(2.0)),
        level(&bench, beside(10.0)),
        level(&bench, [panel[0], panel[1] + 3.0 * px]),
    ];
    assert_eq!(own, full, "its own answers");
    near(own[2], panel[1], px / 2.0, "the panel's top edge");

    // A flies far off, and B is answered in its frame before A ends: B's place holds, not A's.
    let far = [panel[0], panel[1] + 3.0 * px];
    assert!(lines(&bench, Frame, far).1);
    bench.session.poll(&bench.jobs);
    assert!(flies(&bench).is_some(), "A's job");
    bench.session.set_catch_work(BUDGET, LATE_BUDGET);
    assert!(!lines(&bench, Frame, beside(4.0)).1, "B in its frame");
    bench.session.set_catch_work(0, LATE_BUDGET);
    rests(&mut bench, "B answered");
    let (held, open) = lines(&bench, Later, beside(2.0));
    assert!(open);
    near(held, y, 0.01, "2 pixels from B's place");
    bench.session.catch_dropped(window);

    // Another view: nothing holds, and nothing is known of a move that flew.
    let changes: [(&str, Change); 3] = [
        ("a zoom", &|bench, on| {
            let scale = if on { 2.0 } else { 300.0 / 72.0 };
            bench.run("view.zoom.set", json!({ "scale": scale }));
        }),
        ("an ink's eye", &|bench, on| {
            bench.run("ink.visible", json!({ "ink": "Yellow", "on": !on }));
        }),
        ("a page turned", &|bench, on| {
            let to = if on {
                "view.page.next"
            } else {
                "view.page.previous"
            };
            bench.run(to, json!({}));
        }),
    ];
    let at = beside(2.0);
    for (what, change) in changes {
        for flying in [false, true] {
            lines(&bench, Frame, at);
            comes(&mut bench);
            near(lines(&bench, Kept, at).0, y, 0.01, what);
            if flying {
                assert!(lines(&bench, Frame, at).1);
                bench.session.poll(&bench.jobs);
                assert!(flies(&bench).is_some(), "{what}");
            }
            change(&mut bench, true);
            if flying {
                assert_eq!(bench.session.catch_waits(window), None, "{what}");
                rests(&mut bench, what);
            } else {
                assert_eq!(lines(&bench, Later, at).0, None, "{what}: held");
                bench.session.catch_dropped(window);
            }
            settle(&mut bench);
            change(&mut bench, false);
            settle(&mut bench);
        }
    }

    // An upright line between the panel's left side and the page's, 5 pixels apart and both in reach:
    // with no work it stays on the panel's while that is the nearer.
    let zoom = |bench: &mut Bench, scale: f64| {
        bench.run("view.zoom.set", json!({ "scale": scale }));
        settle(bench);
    };
    zoom(&mut bench, 0.5);
    let wide = pixel(&bench);
    let middle = shown(&bench, [left, f64::midpoint(EDGES_PANEL[1], top)]);
    let upright = |bench: &Bench, work, off: f64| {
        let at = [middle[0] - off * wide, middle[1]];
        let asks = || bench.session.gauge_edge(window, at, 90.0);
        gives(bench, work, at, Instant::now(), asks)
    };
    upright(&bench, Frame, 1.0);
    comes(&mut bench);
    let (found, open) = upright(&bench, Kept, 1.0);
    assert!(!open);
    near(found, left, 0.25 * wide, "the panel's side");
    for (off, meant) in [(1.5, found), (2.0, found), (3.0, Some(0.0))] {
        let held = upright(&bench, Later, off);
        assert_eq!(held, (meant, true), "{off} pixels off the panel");
    }
    bench.session.catch_dropped(window);

    // An end there, the two sides 10 pixels apart: it keeps the panel's corner though the page's side
    // is nearer, for a point goes before a line; of the two sides, and of all that lies on a ray, the
    // nearer.
    zoom(&mut bench, 1.0);
    assert_eq!(pixel(&bench), 1.0);
    let corner = shown(&bench, [left, top]);
    let below = corner[1] + 5.0;
    for (y, along, far) in [
        (below, None, 0.0),
        (below, Some(0.0), 0.0),
        (corner[1], None, left),
        (corner[1], Some(0.0), 0.0),
    ] {
        let place = |bench: &Bench, off: f64| {
            (bench.session.snap_place(window, [left - off, y], along)).map(|place| place.at)
        };
        let end = |bench: &Bench, work, off: f64| {
            let at = [left - off, y];
            gives(bench, work, at, Instant::now(), || place(bench, off))
        };
        end(&bench, Frame, 4.0);
        comes(&mut bench);
        assert!(!end(&bench, Kept, 4.0).1);
        for (off, meant) in [(4.5, left), (5.5, far)] {
            let what = format!("{off} pixels off the panel at {y}, along {along:?}");
            let full = place(&bench, off).expect("a place in reach");
            super::stands(Some(full), [meant, y], &what);
            let (held, open) = end(&bench, Later, off);
            assert!(open, "{what}");
            super::stands(held, full, &what);
        }
        bench.session.catch_dropped(window);
    }
    zoom(&mut bench, 300.0 / 72.0);

    // The user's stop while it flies closes the question; the job itself may have ended before it.
    assert!(lines(&bench, Frame, at).1);
    bench.session.poll(&bench.jobs);
    let flew = flies(&bench).expect("its job");
    let jobs = bench.session.catch_counts().jobs;
    bench.session.stop_drawing(window);
    (bench.session.running).retain(|job| job.kind != Kind::Catch);
    (bench.session).apply_catch(window, flew, Err(JobError::Stopped));
    comes(&mut bench);
    assert_eq!(lines(&bench, Kept, at), (None, false));
    assert_eq!(bench.session.catch_counts().jobs, jobs, "no other job");
    rests(&mut bench, "stopped");

    // A purse for one question: two rounds with no redraw between share it.
    let mut left = BUDGET;
    let found = bench.session.edge_within(window, at, 0.0, &mut left);
    near(found, y, 0.01, "in place");
    bench.session.set_catch_work(BUDGET - left, LATE_BUDGET);
    let now = Instant::now();
    let after = |ms: u64| now + Duration::from_millis(ms);
    let asks = |bench: &Bench, now| gives(bench, Frame, at, now, || level(bench, at)).1;
    bench.session.fill_purse(now);
    assert!(!asks(&bench, now), "the first round's");
    assert!(asks(&bench, after(15)), "the second has none left");
    bench.session.fill_purse(after(15));
    assert!(!asks(&bench, after(15)), "after a redraw");
    assert!(asks(&bench, after(30)));
    assert!(!asks(&bench, after(31)), "16 ms after the last fill");
}

/// the answer held for a place of the screen is of the angle it was
/// asked at; after a step of the angle it is asked anew. Defect: the edge caught where it was.
#[test]
fn a_step_of_the_angle_asks_again() {
    let folder = Folder::new("late-catch-askew");
    let mut bench = opened(&folder, &edges_pdf());
    let lean = |bench: &mut Bench, thousandths: i32| {
        let tilt = Tilt::of(thousandths).expect("within 45 degrees");
        (bench.session).look(bench.window, None, |orientation, _| (orientation, tilt));
        settle(bench);
    };
    lean(&mut bench, 1_000);
    bench.session.set_catch_work(0, LATE_BUDGET);
    let [x, y] = shown(&bench, EDGES_X);
    let at = [x + 1.7, y + 4.0 * pixel(&bench)];
    lines(&bench, Frame, at);
    comes(&mut bench);
    let (first, open) = lines(&bench, Kept, at);
    assert!(first.is_some() && !open);
    assert_eq!(lines(&bench, Later, at), (first, true), "held");

    lean(&mut bench, 1_500);
    assert_eq!(lines(&bench, Later, at), (None, true), "asked anew");
}
