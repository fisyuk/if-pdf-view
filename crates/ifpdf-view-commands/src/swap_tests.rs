//! The other of two files: which tab it is.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::json;

use super::{A4, Bench, Folder, RunContext, Stub, pdf};
use crate::{FileStatus, WindowId};

#[path = "points_tests.rs"]
mod points;

/// A row of three documents A, B, C, the one at `first` shown and nobody looked at another yet, and
/// a fourth document in a window of its own.
fn row(folder: &Folder, first: usize) -> (Bench, [WindowId; 4]) {
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let shown = bench.window;
    let mut tabs = [shown; 4];
    for at in (0..3).rev().filter(|at| *at != first) {
        tabs[at] = bench.session.open_tab(shown);
    }
    bench.session.move_tab(shown, Some(shown), Some(first));
    tabs[3] = bench.session.open_window();
    for (tab, name) in tabs.into_iter().zip(["a.pdf", "b.pdf", "c.pdf", "d.pdf"]) {
        let path = folder.file(name, &pdf(&[[595, 842]]));
        bench.run_in(tab, "file.open", json!({ "path": path }));
    }
    bench.drain(&stub);
    assert_eq!(bench.session.tabs(shown), &tabs[..3]);
    (bench, tabs)
}

/// the other file, over the links and what was shown before. With none linked in the window both
/// commands are unavailable, and run all the same they turn nothing and link nothing.
#[test]
fn the_other_file_is_the_one_seen_last_among_the_linked() {
    const A: usize = 0;
    const B: usize = 1;
    const C: usize = 2;
    const ELSEWHERE: usize = 3;
    // The tab shown first, those turned to after it, the links, the other file.
    type Case<'a> = (usize, &'a [usize], &'a [[usize; 2]], Option<usize>);
    let cases: [Case<'_>; 6] = [
        (A, &[B, A], &[[A, C]], Some(C)),
        (A, &[B, C, A], &[[A, B], [A, C]], Some(C)),
        (C, &[], &[[A, B], [A, C]], Some(A)),
        (B, &[], &[[B, ELSEWHERE]], None),
        (A, &[B, C, A], &[], None),
        (A, &[], &[[B, C]], None),
    ];
    let folder = Folder::new("other-file");
    for (at, (first, turns, links, other)) in cases.into_iter().enumerate() {
        let (mut bench, tabs) = row(&folder, first);
        for [one, two] in links {
            bench.run_in(tabs[*one], "view.link", json!({ "window": tabs[*two].0 }));
        }
        for tab in turns {
            assert!(bench.session.turn(tabs[*tab]));
        }
        let shown = *turns.last().unwrap_or(&first);
        let found = bench.session.other_of(tabs[shown]);
        assert_eq!(found, other.map(|tab| tabs[tab]), "row {at}");
        let both = ["window.tab.swap", "window.tab.blink"];
        let offered = both.map(|id| bench.session.command_available(tabs[shown], id));
        assert_eq!(offered, [other.is_some(); 2], "row {at}");
        if let Some(other) = found {
            bench.run_in(tabs[shown], "window.tab.swap", json!({}));
            assert_eq!(bench.session.shown_tab(other), Some(other), "row {at}");
            assert_eq!(bench.session.other_of(other), Some(tabs[shown]), "row {at}");
        } else {
            let links = |bench: &Bench| tabs.map(|tab| bench.session.linked_with(tab));
            let were = links(&bench);
            for id in both {
                bench.run_in(tabs[shown], id, json!({}));
            }
            assert_eq!(links(&bench), were, "row {at}");
            let session = &bench.session;
            assert_eq!(
                session.shown_tab(tabs[shown]),
                Some(tabs[shown]),
                "row {at}"
            );
            assert!(session.blinking(tabs[shown]).is_none(), "row {at}");
        }
    }
}

/// a tab that waits for its level is passed over, and a tab by itself has no other.
#[test]
fn a_tab_that_waits_is_not_the_other_file() {
    let folder = Folder::new("other-file-waits");
    let (mut bench, [a, b, c, alone]) = row(&folder, 2);
    assert_eq!(bench.session.other_of(alone), None);
    for tab in [a, b] {
        bench.run_in(c, "view.link", json!({ "window": tab.0 }));
    }
    let waits = Some(Instant::now());
    (bench.session).with_view(a, |view| view.prepare.waits = waits);
    assert_eq!(bench.session.other_of(c), Some(b));
}

/// Two linked files in the tabs of one window that blink, A of two pages shown and B of `pages` never
/// drawn yet; the time is given.
struct Beats {
    bench: Bench,
    stub: Arc<Stub>,
    folder: Folder,
    a: WindowId,
    b: WindowId,
    since: Instant,
}

impl Beats {
    fn new(name: &str, pages: usize) -> Beats {
        let folder = Folder::new(name);
        let stub = Stub::new(A4, true);
        let mut bench = Bench::new(stub.clone(), 2);
        (bench.registrar.give_points(&mut bench.session)).expect("View's points");
        bench.session.set_rest(Duration::ZERO);
        let a = bench.window;
        bench.session.set_area(a, 500.0, 700.0, 1.0);
        let b = bench.session.open_tab(a);
        for (tab, pages) in [(a, 2), (b, pages)] {
            let path = folder.file(&format!("{}.pdf", tab.0), &pdf(&vec![[595, 842]; pages]));
            bench.run_in(tab, "file.open", json!({ "path": path }));
        }
        bench.drain(&stub);
        bench.run_in(a, "view.link", json!({ "window": b.0 }));
        let since = Instant::now();
        Beats {
            bench,
            stub,
            folder,
            a,
            b,
            since,
        }
    }

    fn at(&self, ms: u64) -> Instant {
        self.since + Duration::from_millis(ms)
    }

    fn drain(&mut self) {
        self.bench.drain(&self.stub);
    }

    fn blink(&mut self) {
        (self.bench).run_in(self.a, "window.tab.blink", json!({}));
    }

    /// The file shown after a round at `ms`.
    fn beat(&mut self, ms: u64) -> WindowId {
        self.beat_held(ms, &[])
    }

    fn beat_held(&mut self, ms: u64, held: &[WindowId]) -> WindowId {
        let at = self.at(ms);
        self.bench.session.beat(at, held);
        self.bench.session.refreshed();
        self.bench.session.shown_tab(self.a).expect("a row")
    }

    fn draws(&self, tab: WindowId) -> bool {
        self.bench.session.draws(tab)
    }

    /// Polls, each call let go but those of `tab`, until one of `tab` is under way.
    fn begin(&mut self, tab: WindowId) {
        let start = crate::hang_tests::start();
        loop {
            self.bench.session.poll(&self.bench.jobs);
            if self.draws(tab) {
                return;
            }
            self.stub.open_all();
            start.check("its job begins");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// the file behind has the window's area and is drawn after the one shown, whoever led last; a
/// beat turns only while both stand sharp, and each file is shown for the whole period.
#[test]
fn two_files_blink_while_both_are_sharp() {
    let mut of = Beats::new("blink-beats", 2);
    let (a, b) = (of.a, of.b);
    (of.bench).run_in(a, "view.zoom.set", json!({ "scale": 3.0 }));
    let area = |of: &Beats, tab| of.bench.session.view(tab).expect("a tab").area;
    of.bench.session.set_area(b, 300.0, 300.0, 1.0);
    assert_ne!(area(&of, b), area(&of, a));
    let in_front = |of: &Beats| {
        let [a, b] = [a, b].map(|tab| of.bench.session.front_order(tab));
        if a > b { of.a } else { of.b }
    };
    of.blink();
    assert_eq!(area(&of, b), area(&of, a), "at the switch");
    assert_eq!(in_front(&of), a);
    super::polls(&mut of.bench);
    assert!(of.draws(a) && !of.draws(b), "the one shown first");
    of.begin(b);
    assert!(!of.draws(a));
    assert_eq!([0, 60_000].map(|ms| of.beat(ms)), [a; 2], "not sharp");
    of.drain();
    let turns = [60_100, 60_899, 60_900].map(|ms| of.beat(ms));
    assert_eq!(turns, [a, a, b], "a period after both are sharp");
    assert_eq!(in_front(&of), b);
    let late = [66_700, 67_499, 67_500].map(|ms| of.beat(ms));
    assert_eq!(late, [a, a, b], "one turn, then a full period");

    of.bench.session.pan(b, -400.0, -900.0);
    of.bench.session.poll(&of.bench.jobs);
    assert_eq!([68_300, 69_300].map(|ms| of.beat(ms)), [b; 2], "a pan");
    of.drain();
    assert_eq!([69_400, 70_199, 70_200].map(|ms| of.beat(ms)), [b, b, a]);

    let check = json!({ "id": crate::COVERAGE, "on": true });
    of.bench.run_in(a, "check.pick", check);
    let on = |tab: WindowId| of.bench.session.view(tab).and_then(super::View::check);
    assert_eq!([a, b].map(on), [Some(crate::COVERAGE); 2]);
    assert_eq!(of.beat(71_000), a, "the marks are not drawn");
    of.drain();
    assert_eq!([71_100, 71_899, 71_900].map(|ms| of.beat(ms)), [a, a, b]);

    // The window resized twice, and `b`, which led last, is behind: what it still composes at the
    // second holds no call of `a`. Without the check both have a picture of the whole page, over
    // which a file waits for its leader.
    assert_eq!(of.beat(72_700), a);
    let check = json!({ "id": crate::COVERAGE, "on": false });
    of.bench.run_in(a, "check.pick", check);
    of.drain();
    assert_eq!(of.bench.session.followed(a), Some(b));
    of.bench.session.set_area(a, 1100.0, 1500.0, 1.0);
    assert_eq!(area(&of, b), area(&of, a), "at a resize");
    of.begin(b);
    of.stub.composites_gated.store(true, Ordering::SeqCst);
    // Its look-up of the drawn tiles ends first: only its composite is left at work.
    let mut start = crate::hang_tests::start();
    while of.bench.session.view(b).expect("it").in_flight.is_some() || !of.bench.session.composes(b)
    {
        of.stub.open_all();
        of.bench.session.poll(&of.bench.jobs);
        start.polled(&of.bench.session, "it only composes");
        std::thread::sleep(Duration::from_millis(1));
    }
    of.bench.session.set_area(a, 1700.0, 2400.0, 1.0);
    of.bench.session.poll(&of.bench.jobs);
    let called = [a, b].map(|tab| of.bench.session.view(tab).expect("it").in_flight.is_some());
    assert_eq!(called, [true, false], "the one shown first");
    let waits = |of: &Beats| of.bench.session.view(a).expect("it").held_back;
    let (start, calls) = (crate::hang_tests::start(), of.stub.calls());
    while of.stub.calls() == calls && !waits(&of) {
        (0..calls).for_each(|call| of.stub.open(call));
        of.bench.session.poll(&of.bench.jobs);
        start.check("its next call");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(of.draws(b) && !waits(&of), "the one shown waits for none");
    of.stub.composites_gated.store(false, Ordering::SeqCst);
    assert_eq!([72_800, 73_600].map(|ms| of.beat(ms)), [a; 2], "a resize");
    of.drain();
    assert_eq!([73_700, 74_499, 74_500].map(|ms| of.beat(ms)), [a, a, b]);
}

/// a wait with nothing at work is said after 300 ms, and wakes nobody after that.
#[test]
fn a_blinking_that_waits_says_so_once() {
    let mut of = Beats::new("blink-waits", 1);
    let (a, b) = (of.a, of.b);
    of.bench.run_in(a, "view.page.go", json!({ "page": 2 }));
    of.blink();
    of.drain();
    let names = [(a, "a".to_string()), (b, "b".to_string())];
    let said = |of: &Beats| of.bench.session.blink_status(a, &names);
    assert_eq!(of.beat(0), a);
    assert_eq!(
        (of.bench.session.beat_wake(), said(&of)),
        (Some(of.at(300)), None)
    );
    assert_eq!(of.beat(300), a);
    let Some(crate::Text::Message { key, args }) = said(&of) else {
        panic!("the wait is said");
    };
    assert_eq!(key, crate::TextKey::message("status-blink-waits"));
    assert_eq!(args, [("name", "b".to_string())]);
    assert_eq!(of.bench.session.beat_wake(), None);
}

/// what ends the blinking hides the file behind and stops its drawing; the one seen stays.
#[test]
fn what_ends_a_blinking() {
    type End = fn(&mut Beats) -> Option<WindowId>;
    let ends: [(&str, End); 11] = [
        ("the switch", |of| {
            of.blink();
            None
        }),
        ("Esc", |of| {
            assert!(of.bench.session.stop_blinking(of.b));
            None
        }),
        ("a swap", |of| {
            of.bench.run_in(of.a, "window.tab.swap", json!({}));
            Some(of.b)
        }),
        ("a turn to a third", |of| {
            let third = of.bench.session.open_tab(of.b);
            assert!(of.bench.session.turn(third));
            Some(third)
        }),
        ("the other closed", |of| {
            assert!(of.bench.session.close_window(of.b));
            None
        }),
        ("the one shown closed", |of| {
            assert!(of.bench.session.close_window(of.a));
            Some(of.b)
        }),
        ("the other moved out", |of| {
            assert!(of.bench.session.move_tab(of.b, None, None));
            None
        }),
        ("all windows merged into another", |of| {
            let window = of.bench.session.open_window();
            assert!(of.bench.session.merge_windows(window));
            Some(window)
        }),
        ("another file in the other", |of| {
            let path = of.folder.file("new.pdf", &pdf(&[[595, 842]]));
            of.bench.run_in(of.b, "file.open", json!({ "path": path }));
            of.drain();
            None
        }),
        ("Unlink", |of| {
            of.bench.run_in(of.b, "view.unlink", json!({}));
            None
        }),
        ("a link with another window", |of| {
            let window = of.bench.session.open_window();
            let path = of.folder.file("third.pdf", &pdf(&[[595, 842]]));
            of.bench
                .run_in(window, "file.open", json!({ "path": path }));
            of.drain();
            (of.bench).run_in(of.b, "view.link", json!({ "window": window.0 }));
            None
        }),
    ];
    for (what, end) in ends {
        let mut of = Beats::new("blink-ends", 2);
        let (a, b) = (of.a, of.b);
        of.blink();
        of.begin(b);
        of.beat(0);
        let kept = json!(of.bench.session.windows_to_reopen(0));
        let kept = kept["windows"].as_array().expect("the windows");
        let shown = kept
            .iter()
            .filter(|kept| kept["tab"]["shown"] == json!(true));
        assert_eq!(
            (kept.len(), shown.count()),
            (2, 1),
            "{what}: at the next start"
        );
        let now = end(&mut of).unwrap_or(a);
        let session = &of.bench.session;
        assert_eq!(session.shown_tab(now), Some(now), "{what}");
        assert!(session.blinking(now).is_none(), "{what}");
        assert_eq!(session.beat_wake(), None, "{what}");
        let left = if now == b { a } else { b };
        let apart = session.row(left) != session.row(now);
        assert!(apart || session.hidden(left), "{what}: hidden");
        assert!(apart || !of.draws(left), "{what}: its job stops");
    }
}

/// what holds the beat makes the count begin anew after it.
#[test]
fn what_holds_a_beat() {
    let mut of = Beats::new("blink-holds", 2);
    let (a, b) = (of.a, of.b);
    of.blink();
    of.drain();
    assert_eq!(of.beat(0), a);
    assert_eq!(of.beat_held(700, &[a]), a);
    assert_eq!(of.bench.session.beat_wake(), None, "its end is an event");
    assert_eq!([900, 1_699, 1_700].map(|ms| of.beat(ms)), [a, a, b]);

    of.bench.session.set_seen(b, false);
    assert_eq!(of.beat(3_000), b);
    of.bench.session.set_seen(b, true);
    assert!(of.bench.session.hands_on_beat(&[]), "a round is due");
    assert_eq!([3_100, 3_899, 3_900].map(|ms| of.beat(ms)), [b, b, a]);

    // A new version of the file behind is read.
    of.bench.run_in(b, "file.reload", json!({}));
    let reads = of.bench.session.file_status(b);
    assert_eq!(reads, Some(FileStatus::Reloading));
    assert_eq!([4_000, 9_000].map(|ms| of.beat(ms)), [a; 2]);
    of.drain();
    assert_eq!([9_100, 9_899, 9_900].map(|ms| of.beat(ms)), [a, a, b]);

    // Between two rounds.
    assert!(!of.bench.session.hands_on_beat(&[b]));
    assert!(of.bench.session.hands_on_beat(&[]));
    assert_eq!([10_700, 11_499, 11_500].map(|ms| of.beat(ms)), [b, b, a]);
}

/// a period out of its bounds is refused; one within them turns nothing on.
#[test]
fn a_blink_speed_out_of_bounds_is_refused() {
    let mut of = Beats::new("blink-speed", 2);
    let mut run = |every: u32| {
        let settings = json!({ "every": every });
        let mut cx = RunContext::new(&mut of.bench.session, Some(of.a), &of.bench.jobs);
        let registry = of.bench.registrar.registry();
        let done = registry.run_json(&mut cx, "window.tab.blink", settings);
        done.is_ok()
    };
    assert_eq!(
        [299, 300, 2000, 2001].map(&mut run),
        [false, true, true, false]
    );
    assert_eq!(of.bench.session.blink_every(), 2000);
    assert!(of.bench.session.blinking(of.a).is_none());
}
