//! Files side by side in one window: whom the window tells
//! what, one Fit for the linked panes, which files link by themselves, X and blinking.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ifpdf_view_document::testing::{boxed_pages_pdf, inks_pdf, separation};
use ifpdf_view_drawing::EngineRender;
use serde_json::json;

use super::super::breaks::settle;
use super::super::{Bench, Folder, Stub, pdf};
use super::two;
use crate::extension::PageRect;
use crate::history::Spot;
use crate::{COVERAGE, WindowId, Zoom};

/// A window of as many tabs as `files`, which the engine draws, the first shown.
fn engine(folder: &Folder, files: &[Vec<u8>]) -> (Bench, Vec<WindowId>) {
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    bench.session.set_rest(Duration::ZERO);
    let shown = bench.window;
    bench.session.set_area(shown, 400.0, 400.0, 1.0);
    let mut tabs = vec![shown];
    for _ in 1..files.len() {
        let last = tabs[tabs.len() - 1];
        tabs.push(bench.session.open_tab(last));
    }
    for (at, (tab, file)) in tabs.iter().zip(files).enumerate() {
        let path = folder.file(&format!("{at}.pdf"), file);
        bench.run_in(*tab, "file.open", json!({ "path": path }));
    }
    settle(&mut bench);
    (bench, tabs)
}

/// Pages of these sizes, each with a trim box half as large in its corner.
fn pages(sizes: &[[f64; 2]]) -> Vec<u8> {
    let page = |[width, height]: &[f64; 2]| {
        let boxes = format!(
            "/MediaBox [0 0 {width} {height}] /TrimBox [0 0 {} {}]",
            width / 2.0,
            height / 2.0
        );
        (boxes, "<< >>".to_string(), Vec::new())
    };
    boxed_pages_pdf(&sizes.iter().map(page).collect::<Vec<_>>())
}

fn scale(bench: &Bench, tab: WindowId) -> f64 {
    bench.session.view(tab).expect("a view").scale()
}

fn spot(bench: &Bench, tab: WindowId) -> Spot {
    let view = bench.session.view(tab);
    view.and_then(super::super::View::spot).expect("a page")
}

fn link(bench: &mut Bench, tab: WindowId, with: WindowId) {
    bench.run_in(tab, "view.link", json!({ "window": with.0 }));
}

/// a press in the other pane stops no work and asks for none; the display, whether the window is
/// seen and the check are of both panes, the area of the one it is told of.
#[test]
fn a_window_tells_each_pane_what_is_its() {
    let folder = Folder::new("panes-told");
    let stub = Stub::inks();
    let (mut bench, [a, b]) = two(&stub, &folder, &inks_pdf());
    let c = bench.session.open_tab(b);
    bench.run_in(
        c,
        "file.open",
        json!({ "path": folder.file("c.pdf", &inks_pdf()) }),
    );
    bench.drain(&stub);
    assert!(bench.session.set_panes(a, 2));
    assert_eq!(bench.session.panes(a), [a, b]);
    bench.session.refreshed();
    bench.drain(&stub);

    // A frame that blinks round a place of the pane not active wakes the window, and goes out.
    bench.session.set_reduced_motion(|| false);
    let at = PageRect {
        page: 1,
        left: 100.0,
        bottom: 600.0,
        right: 200.0,
        top: 700.0,
    };
    let row = crate::Invocation {
        id: "acme.show".to_string(),
        settings: json!({ "row": 1 }),
    };
    bench.session.show_place(b, None, at, row);
    assert!(bench.session.brought_wake().is_some());
    let past = Instant::now().checked_sub(Duration::from_secs(60));
    let view = bench.session.views.get_mut(&b).expect("a view");
    (view.brought.as_mut().expect("shown")).clicked_at(past.expect("a time"));
    let mut overlay = crate::Overlay::default();
    bench.session.brought_overlay(b, &mut overlay);
    assert!(overlay.marks.is_empty() && bench.session.brought_wake().is_none());

    (bench.registrar.give_points(&mut bench.session)).expect("View's points");
    bench.run_in(a, "check.pick", json!({ "id": COVERAGE, "on": true }));
    let checks = [a, b].map(|tab| bench.session.view(tab).and_then(|view| view.check()));
    assert_eq!(checks, [Some(COVERAGE); 2]);
    bench.drain(&stub);

    bench.session.set_area(b, 300.0, 600.0, 1.0);
    let width = |bench: &Bench, tab| bench.session.view(tab).map(|view| view.area().width);
    assert_eq!(
        [a, b].map(|tab| width(&bench, tab)),
        [Some(800.0), Some(300.0)]
    );
    let display = crate::display::Display {
        name: "Left".to_string(),
        ..crate::display::Display::default()
    };
    bench.session.set_display(b, Some(display.clone()));
    for tab in [a, b] {
        assert_eq!(
            bench.session.view(tab).and_then(|view| view.display()),
            Some(&display)
        );
    }

    bench.session.set_seen(a, false);
    bench.session.turn(b);
    bench.session.turn(c);
    assert_eq!(bench.session.panes(a), [a, c]);
    bench.session.set_seen(c, true);
    let unseen = &bench.session.files.unseen;
    assert!(!unseen.contains(&a) && !unseen.contains(&c) && unseen.contains(&b));

    // One tab is shown in the list of the next start.
    let list = bench.session.windows_to_reopen(0);
    let list = serde_json::to_value(&list).expect("a list");
    assert_eq!(list.to_string().matches("\"shown\":true").count(), 1);
}

/// the call of a pane goes on when another becomes the active one, which is in front then.
#[test]
fn a_press_in_another_pane_begins_no_drawing_anew() {
    let folder = Folder::new("panes-press");
    let stub = Stub::new(super::A4, true);
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_rest(Duration::ZERO);
    let a = bench.window;
    bench.session.set_area(a, 400.0, 600.0, 1.0);
    let b = bench.session.open_tab(a);
    for (tab, name) in [(a, "a.pdf"), (b, "b.pdf")] {
        let path = folder.file(name, &pdf(&[[595, 842]]));
        bench.run_in(tab, "file.open", json!({ "path": path }));
    }
    assert!(bench.session.set_panes(a, 2));
    bench.session.refreshed();
    bench.poll_until(|session| {
        let open = |tab| {
            session
                .view(tab)
                .is_some_and(|view| view.document().is_some())
        };
        // The call of each pane: the second may come some polls after the first.
        open(a) && open(b) && stub.calls() > 1
    });
    let calls = stub.calls();
    assert!(bench.turn(b));
    bench.session.poll(&bench.jobs);
    assert!((0..calls).all(|call| !stub.canceled(call)));
    assert_eq!(stub.calls(), calls);
    assert_eq!(bench.session.windows_by_front(), [a, b]);
    stub.release();
    bench.drain(&stub);
}



struct Fits {
    bench: Bench,
    a: WindowId,
    b: WindowId,
    c: WindowId,
}

impl Fits {
    fn new(folder: &Folder, page: usize) -> Fits {
        let square = pages(&[[100.0, 100.0]; 3]);
        let wide = pages(&[[100.0, 100.0], [200.0, 100.0]]);
        let (mut bench, tabs) = engine(folder, &[square.clone(), wide, square]);
        let [a, b, c] = tabs[..] else {
            panic!("three tabs")
        };
        link(&mut bench, a, b);
        link(&mut bench, a, c);
        bench.session.set_panes(a, 2);
        assert_eq!(bench.session.panes(a), [a, b]);
        bench.run_in(a, "view.page.go", json!({ "page": page }));
        bench.run_in(a, "view.zoom.fit", json!({}));
        Fits { bench, a, b, c }
    }

    fn area(&mut self, tab: WindowId, side: f64) {
        self.bench.session.set_area(tab, side, side, 1.0);
    }

    fn scales(&self) -> [f64; 3] {
        [self.a, self.b, self.c].map(|tab| scale(&self.bench, tab))
    }

    #[track_caller]
    fn stand(&self, scales: [f64; 3], fit: [bool; 2]) {
        assert_eq!(self.scales(), scales);
        let fits = [self.a, self.b].map(|tab| {
            let view = self.bench.session.view(tab).expect("a view");
            view.zoom() == Zoom::Fit
        });
        assert_eq!(fits, fit);
    }
}

/// Fit in panes linked is the scale at which the page of each fits its own, whatever moved them.
/// A page of 100 points alone fits 400 at 4, one of 200 at 2.
#[test]
fn linked_panes_have_one_fit() {
    let folder = Folder::new("panes-fit");
    let both = [true; 2];
    let mut fits = Fits::new(&folder, 1);
    fits.stand([4.0; 3], both);
    let a = fits.a;
    (fits.bench).run_in(a, "view.page.go", json!({ "page": 2 }));
    fits.stand([2.0; 3], both);
    (fits.bench).run_in(a, "view.page.go", json!({ "page": 1 }));
    fits.stand([4.0; 3], both);
    (fits.bench).run_in(a, "view.page.go", json!({ "page": 2 }));
    for (tab, side, scale) in [
        (fits.a, 200.0, 2.0),
        (fits.b, 200.0, 1.0),
        (fits.a, 400.0, 1.0),
        (fits.b, 400.0, 2.0),
    ] {
        fits.area(tab, side);
        fits.stand([scale; 3], both);
    }

    // A plain scale is nobody's Fit, and Fit in one is both's.
    let mut fits = Fits::new(&folder, 2);
    (fits.bench).run_in(fits.b, "view.zoom.set", json!({ "scale": 3.0 }));
    fits.area(fits.a, 300.0);
    fits.stand([3.0; 3], [false; 2]);
    fits.area(fits.a, 400.0);
    (fits.bench).run_in(fits.a, "view.zoom.fit", json!({}));
    fits.stand([2.0; 3], both);
    // The frame of a repeat is the trim box, half a page: 1.5 of it fit.
    for tab in [fits.a, fits.b] {
        fits.bench.run_in(tab, "repeat.on", json!({ "on": true }));
    }
    let [one, other, _] = fits.scales();
    assert!(one > 2.0 && one == other, "{one} {other}");

    // The pane goes and comes again.
    let mut fits = Fits::new(&folder, 2);
    assert!(fits.bench.session.close_pane(fits.b));
    assert_eq!(fits.scales(), [4.0; 3]);
    assert!(fits.bench.session.set_panes(fits.a, 2));
    if fits.bench.session.panes(fits.a) != [fits.a, fits.b] {
        panic!("the one shown last comes");
    }
    fits.stand([2.0; 3], both);
}

/// what moves nothing moves nothing, and gives Fit up where it would.
#[test]
fn a_link_changed_by_hand_keeps_the_scales() {
    let folder = Folder::new("panes-fit-links");
    let mut fits = Fits::new(&folder, 2);
    let (a, b, c) = (fits.a, fits.b, fits.c);
    for _ in 0..2 {
        fits.bench.run_in(b, "view.link.alone", json!({}));
        fits.stand([2.0; 3], [false, true]);
    }
    let link_of = fits.bench.session.wire_link(b).expect("linked");
    let with_a = link_of.windows.iter().find(|with| with.window == a.0);
    assert_eq!(with_a.map(|with| with.pair.zoom), Some(1.0));

    let mut fits = Fits::new(&folder, 2);
    fits.bench.run_in(b, "view.unlink", json!({}));
    fits.stand([4.0, 2.0, 4.0], [true; 2]);
    // Linked as they stand, B zoomed in.
    (fits.bench).run_in(b, "view.zoom.set", json!({ "scale": 3.0 }));
    link(&mut fits.bench, b, a);
    fits.stand([4.0, 3.0, 4.0], [false, false]);

    // Half the scale of the other: Fit keeps the ratio, in whichever it is asked.
    let mut fits = Fits::new(&folder, 1);
    let half = json!({ "window": a.0, "pair":
        { "page": 0, "shift": [0.0, 0.0], "zoom": 0.5, "turn": 0, "mirror": false } });
    fits.bench.run_in(b, "view.link", half);
    fits.bench.run_in(a, "view.zoom.fit", json!({}));
    assert_eq!(fits.scales(), [4.0, 2.0, 4.0]);
    for tab in [a, b] {
        fits.area(tab, 200.0);
    }
    assert_eq!(fits.scales(), [2.0, 1.0, 2.0]);
    fits.bench
        .run_in(b, "view.zoom.set", json!({ "scale": 3.0 }));
    fits.bench.run_in(b, "view.zoom.fit", json!({}));
    assert_eq!(fits.scales(), [2.0, 1.0, 2.0]);

    // A by itself beside two linked: whichever is active, each keeps its Fit.
    let mut fits = Fits::new(&folder, 2);
    fits.bench.session.set_panes(a, 3);
    fits.bench.run_in(a, "view.unlink", json!({}));
    let stood = [4.0, 2.0, 2.0];
    assert_eq!(fits.scales(), stood);
    for tab in [b, c, a] {
        assert!(fits.bench.turn(tab));
        assert_eq!(fits.scales(), stood);
    }
    // The larger page led last, and A is active: the smaller one still bounds it.
    fits.bench.run_in(c, "view.zoom.fit", json!({}));
    for tab in [b, c] {
        fits.area(tab, 200.0);
    }
    assert_eq!(fits.scales(), [4.0, 1.0, 1.0]);

    // A page B has not: B stays, and Fit is still of both.
    let mut fits = Fits::new(&folder, 2);
    fits.bench.run_in(a, "view.page.go", json!({ "page": 3 }));
    for (side, scale) in [(200.0, 1.0), (400.0, 2.0)] {
        for tab in [a, b] {
            fits.area(tab, side);
        }
        let [one, other, _] = fits.scales();
        assert_eq!([one, other], [scale; 2]);
    }
    assert_eq!(spot(&fits.bench, b).page, 2);
}

/// Four files of alike pages in tabs of one window.
fn alike(folder: &Folder) -> (Bench, [WindowId; 4]) {
    let file = pages(&[[600.0, 600.0]; 2]);
    let (bench, tabs) = engine(folder, &vec![file; 4]);
    (bench, [tabs[0], tabs[1], tabs[2], tabs[3]])
}

/// `tab` zoomed in with the point `at` of its page in the middle.
fn zoom_in(bench: &mut Bench, tab: WindowId, page: usize, scale: f64, at: [f64; 2]) {
    bench.run_in(tab, "view.page.go", json!({ "page": page }));
    bench.run_in(tab, "view.zoom.set", json!({ "scale": scale }));
    let view = bench.session.view(tab).expect("a view");
    let ([x, y], [middle, level]) = (view.area_point(at).expect("a page"), view.center());
    bench.session.pan(tab, middle - x, level - y);
}

/// Where the middle of the area of `tab` is: its page, its scale and the page's point, whole.
fn middle(bench: &Bench, tab: WindowId) -> (usize, f64, [f64; 2]) {
    let spot = spot(bench, tab);
    let center = spot.center.expect("a place of its own");
    (spot.page, spot.scale, center.map(|at| at.round()))
}

/// who comes into a pane takes the place of the other active last, which stays with all others.
#[test]
fn a_file_that_comes_beside_another_is_linked_there() {
    let folder = Folder::new("panes-join");
    let (mut bench, [a, b, c, d]) = alike(&folder);
    zoom_in(&mut bench, a, 2, 3.0, [200.0, 250.0]);
    let stood = spot(&bench, a);
    bench.session.with_view(b, |view| view.area.width = 300.0);
    assert!(bench.session.set_panes(a, 2));
    assert_eq!(bench.session.linked_with(a), [b]);
    assert_eq!(middle(&bench, b), (2, 3.0, [200.0, 250.0]));
    assert_eq!(spot(&bench, a), stood);

    // D takes the pane of A, the active one, and the place of B beside it, not one of its own.
    zoom_in(&mut bench, b, 1, 4.0, [300.0, 200.0]);
    let stood = spot(&bench, b);
    assert!(bench.turn(d));
    assert_eq!(bench.session.panes(d), [d, b]);
    assert!(bench.session.linked_with(d).contains(&b));
    assert_eq!(middle(&bench, d), (1, 4.0, [300.0, 200.0]));
    assert_eq!(spot(&bench, b), stood);
    // Another document in the active pane, too: once it is open.
    let path = folder.file("another.pdf", &pages(&[[600.0, 600.0]; 2]));
    bench.run_in(d, "file.open", json!({ "path": path }));
    settle(&mut bench);
    assert!(bench.session.linked_with(d).contains(&b));
    assert_eq!(middle(&bench, d), (1, 4.0, [300.0, 200.0]));
    assert_eq!(spot(&bench, b), stood);

    // The person's word holds in the rounds after it.
    bench.run_in(d, "view.unlink", json!({}));
    for _ in 0..3 {
        bench.session.poll(&bench.jobs);
    }
    assert!(!bench.session.linked(d));

    // C comes third; active last and by itself, it is no partner while there is another one.
    assert!(bench.turn(b) && bench.session.set_panes(b, 3));
    let third = *(bench
        .session
        .panes(b)
        .iter()
        .find(|pane| ![b, d].contains(pane)))
    .expect("it");
    assert!([a, c].contains(&third));
    bench.turn(third);
    bench.run_in(third, "view.link.alone", json!({ "on": true }));
    bench.turn(d);
    let comer = if third == a { c } else { a };
    assert!(bench.turn(comer));
    assert!(bench.session.linked_alone(third));
    let session = &bench.session;
    assert!(session.linked_with(comer).contains(&b) && !session.linked_alone(comer));
}

/// a file that moved alone moves with the others from its coming into a pane on; one still being
/// opened joins once it is.
#[test]
fn a_file_joins_from_alone_and_from_its_opening() {
    let folder = Folder::new("panes-join-late");
    let (mut bench, [a, b, _, d]) = alike(&folder);
    link(&mut bench, a, b);
    bench.run_in(b, "view.link.alone", json!({ "on": true }));
    zoom_in(&mut bench, b, 2, 5.0, [400.0, 400.0]);
    zoom_in(&mut bench, a, 1, 3.0, [200.0, 250.0]);
    assert!(bench.session.set_panes(a, 2));
    assert_eq!(bench.session.panes(a), [a, b]);
    assert_eq!(middle(&bench, b), (1, 3.0, [200.0, 250.0]));
    assert!(![a, b].iter().any(|tab| bench.session.linked_alone(*tab)));

    for tab in [b, d] {
        assert!(bench.session.close_window(tab));
    }
    let c = bench.session.tabs(a)[1];
    assert!(bench.session.close_window(c));
    let late = bench.session.open_tab(a);
    let path = folder.file("late.pdf", &pages(&[[600.0, 600.0]; 2]));
    bench.run_in(late, "file.open", json!({ "path": path }));
    assert!(bench.session.set_panes(a, 2));
    bench.session.refreshed();
    assert!(!bench.session.linked(late));
    settle(&mut bench);
    assert_eq!(bench.session.linked_with(late), [a]);
    assert_eq!(middle(&bench, late), (1, 3.0, [200.0, 250.0]));
}



const SHEET: [f64; 2] = [300.0, 400.0];
const MARKS: f64 = 30.0;
const PAST: f64 = 20.0;

/// Two pages of [`SHEET`] with two inks: bare, or with marks around it and a media box past them.
fn sheet(marks: bool) -> Vec<u8> {
    let [width, height] = SHEET;
    let boxes = if marks {
        let [crop, trim] = [PAST, PAST + MARKS];
        let of = |from: f64, by: f64| format!("[{from} {from} {} {}]", width + by, height + by);
        format!(
            "/MediaBox {} /CropBox {} /TrimBox {}",
            of(0.0, 2.0 * trim),
            of(crop, 2.0 * trim - crop),
            of(trim, trim)
        )
    } else {
        format!("/MediaBox [0 0 {width} {height}]")
    };
    let resources = format!(
        "<< /ColorSpace << /G {} /V {} >> >>",
        separation("Gold", [0.0, 0.2, 0.8, 0.0]),
        separation("Violet", [0.6, 0.8, 0.0, 0.0])
    );
    let content = b"/G cs 1 scn 90 90 40 40 re f /V cs 1 scn 150 90 40 40 re f".to_vec();
    let page = (boxes, resources, content);
    boxed_pages_pdf(&[page.clone(), page])
}

/// Where the point `at` of the finished sheet lies in the area of `tab`, whose page has the sheet at
/// `past` from its corner.
fn lies(bench: &Bench, tab: WindowId, past: f64, at: [f64; 2]) -> [f64; 2] {
    let view = bench.session.view(tab).expect("a view");
    view.area_point(at.map(|at| at + past)).expect("a page")
}

#[track_caller]
fn assert_near(a: [f64; 2], b: [f64; 2]) {
    let near = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
    assert!(near, "{a:?} for {b:?}");
}

/// the same point of the finished sheet is in the middle of both, whichever has
/// marks round it, and Back gives the comer its own place again; the inks are the partner's; a link
/// of the comer's own is left, and whom it leaves stays.
#[test]
fn a_comer_stands_at_the_partners_place_of_the_sheet() {
    for marked in [true, false] {
        let folder = Folder::new("panes-sheet");
        let (mut bench, tabs) = engine(&folder, &[sheet(marked), sheet(!marked), sheet(false)]);
        let [a, b, third] = tabs[..] else {
            panic!("three tabs")
        };
        let past = |marks: bool| if marks { MARKS } else { 0.0 };
        bench.session.move_tab(third, None, None);
        bench.run_in(a, "ink.alone", json!({ "ink": "Gold" }));
        zoom_in(
            &mut bench,
            a,
            2,
            3.0,
            [120.0 + past(marked), 170.0 + past(marked)],
        );
        zoom_in(&mut bench, b, 1, 2.0, [160.0, 210.0]);
        (bench.session).with_view(b, |view| view.history.settle());
        link(&mut bench, b, third);
        let (own, stood) = (middle(&bench, b), spot(&bench, third));
        assert!(bench.session.set_panes(a, 2));
        assert_eq!(bench.session.panes(a), [a, b]);
        assert_eq!((spot(&bench, b).page, scale(&bench, b)), (2, 3.0));
        assert_near(lies(&bench, b, past(!marked), [120.0, 170.0]), [200.0; 2]);
        let inks = &bench.session.view(b).expect("a view").inks;
        assert_eq!(
            ["Gold", "Violet"].map(|ink| inks.is_shown(ink)),
            [true, false]
        );
        assert!(!bench.session.linked(third) && spot(&bench, third) == stood);
        bench.run_in(b, "view.place.previous", json!({}));
        assert_eq!(middle(&bench, b), own);
    }

    // A page that fits its window takes the comer from a corner, too.
    let folder = Folder::new("panes-sheet-fits");
    let (mut bench, tabs) = engine(&folder, &[sheet(false), sheet(true)]);
    let [a, b] = tabs[..] else { panic!("two tabs") };
    zoom_in(&mut bench, a, 1, 0.5, [150.0, 200.0]);
    zoom_in(&mut bench, b, 1, 6.0, [0.0, 0.0]);
    assert!(bench.session.set_panes(a, 2));
    for at in [[0.0, 0.0], SHEET] {
        assert_near(lies(&bench, b, MARKS, at), lies(&bench, a, 0.0, at));
    }
}

/// X beside a pane links nothing and moves nobody there, and so does its end.
#[test]
fn a_glance_links_no_pane() {
    let folder = Folder::new("panes-glance");
    let (mut bench, [a, b, c, d]) = alike(&folder);
    assert!(bench.session.close_window(b) && bench.session.set_panes(a, 2));
    assert_eq!(bench.session.panes(a), [a, c]);
    bench.run_in(c, "view.unlink", json!({}));
    link(&mut bench, a, d);
    zoom_in(&mut bench, c, 2, 2.0, [250.0, 300.0]);
    zoom_in(&mut bench, a, 1, 3.0, [200.0, 250.0]);
    let (stood, place) = (spot(&bench, c), middle(&bench, a));
    bench.run_in(a, "window.tab.swap", json!({}));
    let apart = |bench: &Bench, tab: WindowId| {
        assert_eq!(bench.session.panes(c), [tab, c]);
        assert_eq!(middle(bench, tab), place);
        assert!(spot(bench, c) == stood && !bench.session.linked(c));
    };
    apart(&bench, d);
    bench.session.refreshed();
    // Let go late, the window goes back.
    assert!(bench.session.glance(a));
    bench.session.poll(&bench.jobs);
    apart(&bench, a);
}

/// the pane of the other file is away while the two blink in the active one's, and stands where
/// it stood at the end.
#[test]
fn a_blinking_gives_the_panes_back() {
    let folder = Folder::new("panes-blink");
    let (mut bench, [a, b, c, _]) = alike(&folder);
    assert!(bench.session.set_panes(a, 3));
    assert_eq!(bench.session.panes(a), [a, b, c]);
    bench.turn(b);
    bench.turn(a);
    bench.session.set_area(b, 300.0, 400.0, 1.0);
    bench.session.set_area(a, 500.0, 400.0, 1.0);
    bench.run_in(a, "window.tab.blink", json!({ "on": true }));
    assert_eq!(bench.session.blinking(a), Some([a, b]));
    assert_eq!(bench.session.panes(a), [a, c]);
    let width = bench.session.view(b).map(|view| view.area().width);
    assert_eq!(width, Some(500.0));
    settle(&mut bench);
    let since = Instant::now();
    bench.session.beat(since, &[]);
    let every = Duration::from_millis(u64::from(bench.session.blink_every()));
    assert!(bench.session.beat(since + every, &[]));
    assert_eq!(bench.session.panes(a), [b, c]);
    bench.run_in(b, "window.tab.blink", json!({ "on": false }));
    assert_eq!(bench.session.panes(a), [a, b, c]);
    assert_eq!(bench.session.shown_tab(a), Some(b));
    assert!(![a, b, c].iter().any(|tab| bench.session.hidden(*tab)));
}
