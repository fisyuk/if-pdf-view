//! Linked windows show the same inks: what an ink command in one does
//! in the others.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use ifpdf_view_document::testing::{inks_pdf, objects_pages_pdf, separation};
use ifpdf_view_drawing::{EngineRender, InkKind, Render};
use serde_json::{Value, json};

use super::breaks::settle;
use super::{A4, Bench, Folder, Stub, release_in_turn};
use crate::layers::ViewLayers;
use crate::{Inks, WindowId};

/// The ink both files have, and the one that each alone has.
const BOTH: &str = "Gold";
const OWN: [&str; 2] = ["Orange", "Violet"];

/// Two pages, each with a square of [`BOTH`], one of `own` and one on a layer.
fn file(own: &str) -> Vec<u8> {
    let resources = format!(
        "<< /ColorSpace << /B {} /O {} >> /Properties << /L 3 0 R >> >>",
        separation(BOTH, [0.0, 0.2, 0.8, 0.0]),
        separation(own, [0.0, 0.8, 0.2, 0.0])
    );
    let content = "/B cs 1 scn 10 10 40 40 re f /O cs 1 scn 60 10 40 40 re f \
                   /OC /L BDC 110 10 40 40 re f EMC";
    let page = [String::new(), resources, content.to_string()];
    let catalog = "/OCProperties << /OCGs [3 0 R] /D << /Order [3 0 R] >> >>";
    let layer = b"<< /Type /OCG /Name (Art) >>".to_vec();
    objects_pages_pdf(catalog, vec![layer], &[page.clone(), page])
}

impl Bench {
    /// `file` open in `window`, drawn.
    fn file_in(&mut self, window: WindowId, folder: &Folder, name: &str, file: &[u8]) {
        self.session.set_area(window, 300.0, 200.0, 1.0);
        let path = folder.file(name, file);
        self.run_in(window, "file.open", json!({ "path": path }));
        settle(self);
    }

    fn link(&mut self, window: WindowId, other: WindowId) {
        self.run_in(window, "view.link", json!({ "window": other.0 }));
    }

    fn inks_of(&self, window: WindowId) -> &Inks {
        &self.session.view(window).expect("the window").inks
    }

    /// The inks whose eyes are open in `window`.
    fn eyes(&self, window: WindowId) -> Vec<&str> {
        let inks = self.inks_of(window);
        let names = inks.list().iter().map(|ink| ink.name.as_str());
        names.filter(|ink| inks.is_shown(ink)).collect()
    }

    /// How often the composites of `window` were begun anew.
    fn composed(&self, window: WindowId) -> u64 {
        let view = self.session.view(window).expect("the window");
        view.composite_generation
    }

    fn layers_in(&self, window: WindowId) -> ViewLayers {
        let view = self.session.view(window).expect("the window");
        view.layers.clone()
    }

    fn eye(&mut self, window: WindowId, ink: &str, on: bool) {
        self.run_in(window, "ink.visible", json!({ "ink": ink, "on": on }));
    }

    fn alone(&mut self, window: WindowId, ink: &str) {
        self.run_in(window, "ink.alone", json!({ "ink": ink }));
    }

    /// A turn to `tab` that is on the screen.
    fn turned(&mut self, tab: WindowId) {
        assert!(self.session.turn(tab));
        self.session.refreshed();
    }

    fn all(&mut self, window: WindowId) {
        self.run_in(window, "ink.all", json!({}));
    }

    /// Whether the picture of `window` has no color on it.
    fn empty(&self, window: WindowId) -> bool {
        let view = self.session.view(window).expect("the window");
        let picture = view.shown().expect("a picture");
        picture.rgba.iter().all(|sample| *sample == 255)
    }
}

/// Two windows, each with the file of its [`OWN`] ink, not linked yet.
fn two(folder: &Folder) -> (Bench, [WindowId; 2]) {
    let render: Arc<dyn Render> = Arc::new(EngineRender);
    let mut bench = Bench::new(render, 2);
    let windows = [bench.window, bench.session.open_window()];
    for (window, own) in windows.into_iter().zip(OWN) {
        bench.file_in(window, folder, &format!("{own}.pdf"), &file(own));
    }
    (bench, windows)
}

/// Every command that changes which inks show, from either window, with the ink only the other has
/// first shown, then hidden by hand.
#[test]
fn an_ink_command_reaches_the_linked_window() {
    for by in [0, 1] {
        let folder = Folder::new("linked-inks");
        let (mut bench, windows) = two(&folder);
        let (led, other) = (windows[by], windows[1 - by]);
        let (own, theirs) = (OWN[by], OWN[1 - by]);
        bench.link(windows[0], windows[1]);
        for hidden in [false, true] {
            if hidden {
                bench.eye(other, theirs, false);
                assert_eq!(bench.eyes(led), [BOTH, own], "an ink it does not have");
            }
            let at_first: Vec<&str> = [BOTH, theirs][..if hidden { 1 } else { 2 }].to_vec();
            let less_both = at_first[1..].to_vec();

            bench.alone(led, BOTH);
            assert_eq!(bench.eyes(other), [BOTH]);
            bench.alone(led, BOTH);
            assert_eq!(bench.eyes(other), at_first, "as it was before");

            bench.eye(led, BOTH, false);
            assert_eq!(bench.eyes(other), less_both);
            bench.eye(led, BOTH, true);
            assert_eq!(bench.eyes(other), at_first);

            // From none alone through the inks of the page to none again.
            for step in ["ink.alone.next", "ink.alone.previous"] {
                let mut met = Vec::new();
                loop {
                    bench.run_in(led, step, json!({}));
                    let alone = bench.inks_of(led).alone().map(str::to_string);
                    assert_eq!(bench.inks_of(other).alone(), alone.as_deref(), "{step}");
                    let Some(alone) = alone else { break };
                    let shows = if alone == BOTH { &[BOTH][..] } else { &[] };
                    assert_eq!(bench.eyes(other), shows, "{step}: {alone}");
                    met.push(alone);
                }
                assert_eq!(met.len(), 2, "{step}: {met:?}");
                assert_eq!(bench.eyes(other), at_first, "{step}");
            }

            for on in [true, false] {
                bench.run_in(led, "ink.black", json!({ "on": on }));
                assert_eq!(bench.inks_of(other).black(), on);
                assert_eq!(bench.eyes(other), at_first, "black {on}");
            }

            bench.eye(led, BOTH, false);
            bench.all(led);
            assert_eq!(bench.eyes(other), [BOTH, theirs], "those only it has too");
        }
    }
}

/// An eye in one window while an ink is alone in both: the ink alone becomes the hidden set it stands
/// for in both, so an ink only the other has stays hidden.
#[test]
fn an_eye_while_an_ink_is_alone_in_both() {
    let folder = Folder::new("linked-inks-eye");
    let (mut bench, [a, b]) = two(&folder);
    bench.link(a, b);
    bench.alone(a, BOTH);
    bench.eye(a, OWN[0], true);
    assert_eq!(bench.eyes(a), [BOTH, OWN[0]]);
    assert_eq!(bench.inks_of(b).alone(), None);
    assert_eq!(bench.eyes(b), [BOTH]);
    bench.eye(b, OWN[1], true);
    assert_eq!(bench.eyes(b), [BOTH, OWN[1]]);
    assert_eq!(bench.eyes(a), [BOTH, OWN[0]]);
}

/// The ink alone is not in the other window's file: that window shows an empty page, on the next page
/// too, until an eye there, the same ink again, or all inks.
#[test]
fn an_ink_alone_that_the_other_file_does_not_have() {
    let folder = Folder::new("linked-inks-absent");
    let (mut bench, [a, b]) = two(&folder);
    bench.link(a, b);
    assert!(!bench.empty(b));
    bench.alone(a, OWN[0]);
    settle(&mut bench);
    assert!(bench.eyes(b).is_empty() && bench.empty(b));
    assert!(!bench.empty(a));
    bench.run_in(a, "view.page.next", json!({}));
    settle(&mut bench);
    assert_eq!(bench.session.view(b).map(crate::View::page), Some(2));
    assert!(bench.eyes(b).is_empty() && bench.empty(b), "page 2");

    bench.alone(a, OWN[0]);
    assert_eq!(bench.eyes(b), [BOTH, OWN[1]], "the second right click");

    bench.alone(a, OWN[0]);
    bench.eye(b, OWN[1], true);
    settle(&mut bench);
    assert_eq!(bench.eyes(b), [OWN[1]]);
    assert!(!bench.empty(b));
    assert_eq!(bench.eyes(a), [OWN[0]], "what only it has stays");
    bench.all(a);
    assert_eq!(bench.eyes(b), [BOTH, OWN[1]]);
    assert_eq!(bench.eyes(a), [BOTH, OWN[0]]);
}

/// A window that moves alone neither gives its inks nor takes any; linked again, nothing changes
/// until the next command, which makes the inks both have alike.
#[test]
fn a_window_that_moves_alone_keeps_its_inks() {
    let folder = Folder::new("linked-inks-alone");
    let (mut bench, [a, b]) = two(&folder);
    bench.link(a, b);
    bench.run_in(b, "view.link.alone", json!({ "on": true }));
    bench.eye(a, BOTH, false);
    assert_eq!(bench.eyes(b), [BOTH, OWN[1]]);
    bench.run_in(b, "ink.black", json!({ "on": true }));
    assert!(!bench.inks_of(a).black());

    bench.run_in(b, "view.link.alone", json!({ "on": false }));
    assert_eq!(bench.eyes(a), [OWN[0]]);
    assert_eq!(bench.eyes(b), [BOTH, OWN[1]]);
    assert_eq!([a, b].map(|of| bench.inks_of(of).black()), [false, true]);

    // Not the ink clicked alone.
    bench.eye(a, OWN[0], false);
    assert_eq!(bench.eyes(b), [OWN[1]]);
    assert!(!bench.inks_of(b).black());
}

/// The colors, the kinds and the layers stay each window's own, and a command that changes nothing in
/// the other window begins no composite there.
#[test]
fn what_an_ink_is_stays_the_windows_own() {
    let folder = Folder::new("linked-inks-own");
    let (mut bench, [a, b]) = two(&folder);
    bench.link(a, b);
    let (composed, layers) = (bench.composed(b), bench.layers_in(b));
    let color = json!({ "ink": BOTH, "r": 10, "g": 200, "b": 30 });
    let own: [(&str, Value); 5] = [
        ("ink.color.rgb", color),
        ("ink.kind", json!({ "ink": BOTH, "kind": "opaque" })),
        ("layer.visible", json!({ "layer": "3 0", "on": false })),
        ("ink.all", json!({})),
        ("ink.visible", json!({ "ink": OWN[0], "on": false })),
    ];
    for (id, settings) in own {
        bench.run_in(a, id, settings);
        assert_eq!(bench.composed(b), composed, "{id}");
    }
    assert_ne!(bench.layers_in(a), layers);
    // With what does carry over, too.
    bench.eye(a, BOTH, false);
    assert!(bench.composed(b) > composed);
    let inks = bench.inks_of(b);
    assert_eq!((inks.color(BOTH), inks.kind(BOTH)), (None, InkKind::Normal));
    assert_eq!(bench.layers_in(b), layers);
}

/// Three windows: the command of the last reaches both others once, moves none and makes no leader,
/// and its own picture is composed first.
#[test]
fn three_linked_windows_and_the_one_in_hand_first() {
    let folder = Folder::new("linked-inks-three");
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let windows = [
        bench.window,
        bench.session.open_window(),
        bench.session.open_window(),
    ];
    for (window, name) in windows.into_iter().zip(["a.pdf", "b.pdf", "c.pdf"]) {
        bench.file_in(window, &folder, name, &inks_pdf());
    }
    let [a, b, c] = windows;
    bench.link(a, b);
    bench.link(b, c);
    bench.run_in(a, "view.zoom.set", json!({ "scale": 1.5 }));
    bench.drain(&stub);
    assert_eq!(bench.session.followed(c), Some(a));

    let spot = |bench: &Bench, of: WindowId| bench.session.view(of).expect("the window").spot();
    let stood = windows.map(|of| spot(&bench, of));
    let composed = windows.map(|of| bench.composed(of));
    stub.composites_gated.store(true, Ordering::SeqCst);
    bench.alone(c, "Magenta");
    assert_eq!(windows.map(|of| spot(&bench, of)), stood);
    assert_eq!(bench.session.followed(c), Some(a), "no leader by an ink");
    for (of, composed) in windows.into_iter().zip(composed) {
        assert_eq!(bench.eyes(of), ["Magenta"]);
        assert_eq!(bench.composed(of), composed + 1, "once");
    }

    let composing = |bench: &Bench, of: WindowId| {
        let view = bench.session.view(of).expect("the window");
        view.composing.is_some()
    };
    let start = crate::hang_tests::start();
    loop {
        bench.session.poll(&bench.jobs);
        let begun = [a, b].map(|of| composing(&bench, of));
        if begun != [false; 2] {
            assert_eq!(begun, [true; 2], "in one poll");
            assert!(bench.session.on_screen(c), "the window in hand first");
            break;
        }
        assert!(composing(&bench, c), "its composites are at their gate");
        let said = [a, b].map(|of| bench.session.view(of).expect("the window").draw_status());
        assert_eq!(said, [Some("status-drawing"); 2]);
        stub.open_composites();
        start.check("the window in hand");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    stub.release();
    bench.drain(&stub);
    assert!(windows.iter().all(|of| bench.session.on_screen(*of)));
}

/// The other window waits for the composites of the one in hand, not for its engine's call: it takes
/// the inks while that call is under way, and shows a change of its own.
#[test]
fn a_long_drawing_holds_no_inks_of_the_other_window() {
    let folder = Folder::new("linked-inks-long");
    let stub = Stub::new(A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    let [a, b] = [bench.window, bench.session.open_window()];
    for (window, name) in [(a, "a.pdf"), (b, "b.pdf")] {
        bench.session.set_area(window, 300.0, 200.0, 1.0);
        let path = folder.file(name, &inks_pdf());
        bench.run_in(window, "file.open", json!({ "path": path }));
        bench.poll_until(|s| s.view(window).and_then(|view| view.document()).is_some());
        bench.drain(&stub);
    }
    let from = stub.calls();
    bench.run_in(a, "view.zoom.set", json!({ "scale": 6.0 }));
    // The quick picture is there, the sharp pass at its gate.
    let sharp = |stub: &Stub, call: usize| !stub.rough(call) && stub.max_k(call) > 1;
    let call = release_in_turn(&mut bench, &stub, from, sharp);
    bench.poll_until(|s| s.view(a).expect("the window").composing.is_none());
    bench.link(a, b);

    let composing = |bench: &Bench, of: WindowId| {
        let view = bench.session.view(of).expect("the window");
        view.composing.is_some()
    };
    bench.alone(a, "Magenta");
    bench.session.poll(&bench.jobs);
    assert!(composing(&bench, a), "the window in hand first");
    bench.poll_until(|s| s.view(a).expect("the window").composing.is_none());
    assert!(composing(&bench, b), "in the poll that ends them");
    bench.poll_until(|s| s.on_screen(b));

    let color = json!({ "ink": "Magenta", "r": 10, "g": 200, "b": 30 });
    bench.run_in(b, "ink.color.rgb", color);
    assert!(!bench.session.on_screen(b));
    bench.session.poll(&bench.jobs);
    assert!(composing(&bench, b), "its own change waits for nobody");
    bench.poll_until(|s| s.on_screen(b));
    assert!(stub.shut(call), "the call is under way all the time");
    stub.release();
    bench.drain(&stub);
}

/// Two tabs of one window: the hidden one takes the inks and asks for no drawing; turned to, it shows
/// them.
#[test]
fn a_hidden_tab_takes_the_inks() {
    let folder = Folder::new("linked-inks-tab");
    let render: Arc<dyn Render> = Arc::new(EngineRender);
    let mut bench = Bench::new(render, 2);
    let a = bench.window;
    bench.file_in(a, &folder, "a.pdf", &file(OWN[0]));
    let b = bench.session.open_tab(a);
    bench.file_in(b, &folder, "b.pdf", &file(OWN[1]));
    bench.turned(b);
    settle(&mut bench);
    assert!(!bench.empty(b));
    bench.turned(a);
    settle(&mut bench);
    bench.link(a, b);

    bench.alone(a, OWN[0]);
    let start = crate::hang_tests::start();
    loop {
        bench.session.poll(&bench.jobs);
        let mut running = bench.session.running.iter();
        assert!(running.all(|job| job.window != b), "a hidden tab draws");
        if bench.session.on_screen(a) && !bench.session.busy() {
            break;
        }
        start.check("the tab shown");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(bench.eyes(b).is_empty());
    assert!(!bench.empty(b), "the picture it had");
    bench.turned(b);
    settle(&mut bench);
    assert!(bench.empty(b));
}
