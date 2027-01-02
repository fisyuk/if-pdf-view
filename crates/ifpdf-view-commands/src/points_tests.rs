//! Linked files aligned by points: where the two stand,
//! who turns, what Back does, what ends the points and the limits the two have in common; and the tool
//! that sets them. And of files shown at an angle: each place of a file is told
//! of its page as it stands upright.

use std::sync::Arc;
use std::time::Duration;

use ifpdf_view_document::testing::boxed_pages_pdf;
use ifpdf_view_drawing::EngineRender;
use serde_json::{Value, json};

use super::super::breaks::settle;
use super::super::{A4, Bench, Folder, STUB_BOXES, Stub, pdf};
use crate::extension::{Button, PointerEvent, PointerKind, Reply, SurfacePoint, Tool, ToolContext};
use crate::history::Spot;
use crate::keys::{Key, Mods};
use crate::link::Stand;
use crate::points::Off;
use crate::view::{Orientation, View, Zoom};
use crate::{Content, Invocation, KeyEvent, WindowId};

/// Logical pixels a point: each page is larger than the window along both axes.
const SCALE: f64 = 3.0;
const UPRIGHT: Orientation = Orientation::UPRIGHT;
/// The middle of each page.
const MIDDLE: [f64; 2] = [297.5, 421.0];

/// Files in the tabs of one window, each with pages of A4, one more than the file before it.
struct Files {
    bench: Bench,
    stub: Arc<Stub>,
    folder: Folder,
    tabs: Vec<WindowId>,
}

impl Files {
    /// The files at `centers` of their first pages, none linked.
    fn new(name: &str, centers: &[[f64; 2]]) -> Files {
        let folder = Folder::new(name);
        let stub = Stub::new(A4, false);
        let mut bench = Bench::new(stub.clone(), 2);
        bench.session.set_rest(Duration::ZERO);
        let first = bench.window;
        bench.session.set_area(first, 500.0, 700.0, 1.0);
        let mut tabs = vec![first];
        for at in 1..centers.len() {
            tabs.push(bench.session.open_tab(tabs[at - 1]));
        }
        for (at, tab) in tabs.iter().enumerate() {
            let path = folder.file(&format!("{at}.pdf"), &pdf(&vec![[595, 842]; at + 2]));
            bench.run_in(*tab, "file.open", json!({ "path": path }));
        }
        bench.drain(&stub);
        let mut files = Files {
            bench,
            stub,
            folder,
            tabs,
        };
        for (at, center) in centers.iter().enumerate() {
            files.stand(files.tabs[at], *center);
        }
        files.settle();
        files
    }

    /// Two files at their middles but for `shift` of the second, linked as they stand.
    fn linked(name: &str, [x, y]: [f64; 2]) -> (Files, [WindowId; 2]) {
        let mut files = Files::new(name, &[MIDDLE, [MIDDLE[0] + x, MIDDLE[1] + y]]);
        let [a, b] = files.both();
        files.run(a, "view.link", json!({ "window": b.0 }));
        (files, [a, b])
    }

    /// a file for each of `files`, pages of these sides, in the tabs of a window of `area`, all at
    /// Fit and linked. The crop box of every page but the first file's begins at [`CROP`], and each
    /// page is shown whole.
    fn at_fit(name: &str, area: [f64; 2], files: &[&[[f64; 2]]]) -> Files {
        let folder = Folder::new(name);
        let mut bench = Bench::new(Arc::new(EngineRender), 2);
        bench.session.set_rest(Duration::ZERO);
        let first = bench.window;
        bench.session.set_area(first, area[0], area[1], 1.0);
        let mut tabs = vec![first];
        for at in 1..files.len() {
            tabs.push(bench.session.open_tab(tabs[at - 1]));
        }
        for (at, (tab, sides)) in tabs.iter().zip(files).enumerate() {
            let [left, top] = if at == 0 { [0.0; 2] } else { CROP };
            let page = |[width, height]: &[f64; 2]| {
                let boxes = format!(
                    "/MediaBox [0 0 {width} {height}] /CropBox [{left} 0 {width} {}]",
                    height - top
                );
                (boxes, "<< >>".to_string(), b"40 40 30 30 re f".to_vec())
            };
            let pages: Vec<_> = sides.iter().map(page).collect();
            let path = folder.file(&format!("{at}.pdf"), &boxed_pages_pdf(&pages));
            bench.run_in(*tab, "file.open", json!({ "path": path }));
        }
        settle(&mut bench);
        for tab in &tabs {
            bench.run_in(*tab, "view.media", json!({ "shown": true }));
        }
        settle(&mut bench);
        for tab in &tabs[1..] {
            bench.run_in(first, "view.link", json!({ "window": tab.0 }));
        }
        let mut files = Files {
            bench,
            stub: Stub::new(A4, false),
            folder,
            tabs,
        };
        files.settle();
        files
    }

    fn both(&self) -> [WindowId; 2] {
        [self.tabs[0], self.tabs[1]]
    }

    fn run(&mut self, tab: WindowId, id: &str, settings: Value) {
        self.bench.run_in(tab, id, settings);
    }

    fn view(&self, tab: WindowId) -> &View {
        self.bench.session.view(tab).expect("a view")
    }

    fn spot(&self, tab: WindowId) -> Spot {
        self.view(tab).spot().expect("a page")
    }

    fn orientation(&self, tab: WindowId) -> Orientation {
        self.view(tab).orientation()
    }

    /// The scale, and the page's point at the window's middle.
    fn stand(&mut self, tab: WindowId, at: [f64; 2]) {
        self.run(tab, "view.zoom.set", json!({ "scale": SCALE }));
        let ([x, y], [middle, level]) = (self.at(tab, at), self.view(tab).center());
        (self.bench.session).pan(tab, middle - x, level - y);
    }

    /// The next move of any file is a step of its own.
    fn settle(&mut self) {
        for tab in self.tabs.clone() {
            (self.bench.session).with_view(tab, |view| view.history.settle());
        }
    }

    /// The places behind the one shown, the last one first.
    fn behind(&self, tab: WindowId) -> Vec<Spot> {
        let (mut history, mut here) = (self.view(tab).history.clone(), self.spot(tab));
        let mut behind = Vec::new();
        while let Some(to) = history.step(here, true) {
            behind.push(to);
            here = to;
        }
        behind
    }

    fn steps(&self, tab: WindowId) -> usize {
        self.behind(tab).len()
    }

    /// Where a place of the page shown lies in the window.
    fn at(&self, tab: WindowId, at: [f64; 2]) -> [f64; 2] {
        let view = self.view(tab);
        let at = view.untold(view.tilt().turn(at));
        view.area_point(at).expect("a page")
    }

    fn turn_to(&mut self, tab: WindowId, degrees: f64) {
        self.run(tab, "view.turn.to", json!({ "degrees": degrees }));
    }

    /// The angle of each file under its quarter turns.
    fn tilts(&self) -> Vec<f64> {
        let tilts = self.tabs.iter().map(|tab| self.view(*tab).tilt().degrees());
        tilts.collect()
    }

    /// The place of the page in the middle of the window.
    fn middle(&self, tab: WindowId) -> [f64; 2] {
        let spot = self.spot(tab);
        spot.tilt.back().turn(spot.center.expect("a page"))
    }

    /// Two whole points by clicks that miss by `error`.
    fn align(&mut self, places: &[[(WindowId, [f64; 2]); 2]], error: f64) {
        for place in places {
            for (tab, at) in place {
                self.point_by(*tab, None, *at, error);
            }
        }
    }

    /// What the points of two files leave.
    fn off(&self, own: WindowId, other: WindowId) -> Option<Off> {
        let points = self.bench.session.linked.points.between(own, other);
        points.expect("points").off()
    }

    /// A click on a corner.
    fn click(&mut self, tab: WindowId, at: [f64; 2]) {
        self.point(tab, None, at);
    }

    fn point(&mut self, tab: WindowId, letter: Option<&str>, at: [f64; 2]) {
        self.point_by(tab, letter, at, 0.02);
    }

    fn point_by(&mut self, tab: WindowId, letter: Option<&str>, at: [f64; 2], error: f64) {
        let (page, at) = (self.view(tab).page(), self.view(tab).tilt().turn(at));
        let point = json!({ "letter": letter, "page": page, "at": at, "error": error });
        self.run(tab, "view.link.point", point);
    }

    /// How `own` stands to `other`, and whether by a person's hand.
    fn link(&self, own: WindowId, other: WindowId) -> (Stand, bool) {
        let links = &self.bench.session.linked.links;
        let stand = links.between(own, other).expect("linked");
        (stand, links.by_hand(own, other).is_some())
    }

    /// By how many points the two are aligned; none where they are not linked.
    fn count(&self, own: WindowId, other: WindowId) -> Option<u8> {
        let link = self.bench.session.wire_link(own)?;
        let other = link.windows.iter().find(|of| of.window == other.0)?;
        Some(other.pair.points)
    }

    /// The places lie on one point of the window.
    fn lie(&self, places: &[(WindowId, [f64; 2])], what: &str) {
        let at = |(tab, at): &(WindowId, [f64; 2])| self.at(*tab, *at);
        for place in &places[1..] {
            let (one, other) = (at(&places[0]), at(place));
            assert!(near(one, other, 1e-6), "{what}: {one:?} and {other:?}");
        }
    }
}

fn near(a: [f64; 2], b: [f64; 2], by: f64) -> bool {
    a.into_iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

fn same(a: &Stand, b: &Stand) -> bool {
    (a.page, a.turn, a.look) == (b.page, b.turn, b.look)
        && near(a.shift, b.shift, 1e-6)
        && near([a.size, a.zoom], [b.size, b.zoom], 1e-9)
}

fn plus([x, y]: [f64; 2], [dx, dy]: [f64; 2]) -> [f64; 2] {
    [x + dx, y + dy]
}

/// The place of the second file that is `at` of the first, where its artwork was turned by `turn`
/// about the middle of the page and moved.
fn of_second(turn: Orientation, [x, y]: [f64; 2]) -> [f64; 2] {
    let way = turn.way([x - MIDDLE[0], y - MIDDLE[1]]);
    plus(plus(MIDDLE, way), [12.0, -9.0])
}

/// the file clicked last stays, the other comes to it by a step of its own, and Back leaves the
/// points on each other. The mark of a hand comes with the first point and goes with it.
#[test]
fn the_other_file_comes_to_the_one_clicked_last() {
    let (in_a, in_b) = ([280.0, 410.0], [335.0, 395.0]);
    for first in [0, 1] {
        let (mut files, [a, b]) = Files::linked("points-come", [20.0, -15.0]);
        let (link, hand) = files.link(a, b);
        assert!(!hand);
        let clicks = [(a, in_a), (b, in_b)];
        let ((one, at_one), (last, at_last)) = (clicks[first], clicks[1 - first]);
        let were = [one, last].map(|tab| (files.spot(tab), files.steps(tab)));
        files.click(one, at_one);
        files.run(one, "window.tab.swap", json!({}));
        assert_eq!(files.count(a, b), Some(0), "half a point");
        files.click(last, at_last);
        let what = format!("clicked first: {first}");
        assert_eq!((files.spot(last), files.steps(last)), were[1], "{what}");
        assert_eq!(files.steps(one), were[0].1 + 1, "{what}");
        files.lie(&clicks, &what);
        assert!(files.link(a, b).1, "{what}");

        files.run(one, "view.place.previous", json!({}));
        let (was, is) = (were[0].0.center, files.spot(one).center);
        assert!(near(was.expect("one"), is.expect("one"), 1e-6), "{what}");
        assert_ne!(files.spot(last), were[1].0, "{what}");
        files.lie(&clicks, &what);

        // A second alignment, then none: as before the first.
        files.point(a, Some("a"), plus(in_a, [7.0, 3.0]));
        files.lie(&[(a, plus(in_a, [7.0, 3.0])), (b, in_b)], &what);
        files.run(last, "view.link.points.clear", json!({}));
        let (now, hand) = files.link(a, b);
        assert!(same(&now, &link) && !hand, "{what}: {now:?}");
        assert_eq!(files.count(a, b), Some(0), "{what}");
    }

    // A pair that had the mark keeps it.
    let (mut files, [a, b]) = Files::linked("points-come", [0.0, 0.0]);
    let pair = json!({ "page": 0, "shift": [4.0, 5.0], "zoom": 1.0, "turn": 0, "mirror": false });
    files.run(a, "view.link", json!({ "window": b.0, "pair": pair }));
    files.click(a, in_a);
    files.click(b, in_b);
    files.run(a, "view.link.points.clear", json!({}));
    let (now, hand) = files.link(a, b);
    assert!(hand && near(now.shift, [4.0, 5.0], 1e-6), "{now:?}");
}

/// Two places of the first file, 250 points apart.
const AB: [[f64; 2]; 2] = [[180.0, 380.0], [420.0, 450.0]];

/// The place of another file that is `at` of the first, where its artwork was turned by `degrees`
/// clockwise about the middle of the page, mirrored before or not, and moved.
fn askew(degrees: f64, mirrored: bool, [x, y]: [f64; 2]) -> [f64; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let [x, y] = [x - MIDDLE[0], y - MIDDLE[1]];
    let x = if mirrored { -x } else { x };
    plus(
        plus(MIDDLE, [x * cos - y * sin, x * sin + y * cos]),
        [12.0, -9.0],
    )
}

/// A and B in the first file and in the other, whose artwork is turned so.
fn two(a: WindowId, b: WindowId, degrees: f64, mirrored: bool) -> [[(WindowId, [f64; 2]); 2]; 2] {
    AB.map(|at| [(a, at), (b, askew(degrees, mirrored, at))])
}

/// Both points lie, and hold.
fn hold(files: &Files, places: &[[(WindowId, [f64; 2]); 2]], what: &str) {
    for place in places {
        files.lie(place, what);
    }
    let [(a, _), (b, _)] = places[0];
    assert_eq!(files.count(a, b), Some(2), "{what}");
    assert_eq!(files.off(a, b), None, "{what}");
}

/// files linked as they stand, by a pair and by a pane keep their angles, and go on together.
#[test]
fn linked_files_keep_their_angles() {
    for what in ["as they stand", "by a pair", "by a pane"] {
        let centers = [MIDDLE, plus(MIDDLE, [20.0, -15.0])];
        let mut files = Files::new("turned-linked", &centers);
        let [a, b] = files.both();
        files.settle();
        files.turn_to(a, 10.0);
        files.turn_to(b, -20.0);
        files.settle();
        let seen = |files: &Files| {
            let of = |tab| AB.map(|at| files.at(tab, at));
            [of(a), of(b)]
        };
        let was = seen(&files);
        // The middles of the two pages on each other, but for 4 and 5 points.
        let [[wide, high], [other_wide, other_high]] =
            [a, b].map(|tab| files.view(tab).page_size().expect("a page"));
        let shift = [
            (wide - other_wide) / 2.0 + 4.0,
            (high - other_high) / 2.0 + 5.0,
        ];
        let pair = json!({ "page": 0, "shift": shift, "zoom": 1.0, "turn": 0, "mirror": false });
        match what {
            "as they stand" => files.run(a, "view.link", json!({ "window": b.0 })),
            "by a pair" => files.run(a, "view.link", json!({ "window": b.0, "pair": pair })),
            _ => assert!(files.bench.session.set_panes(a, 2)),
        }
        assert_eq!(files.tilts(), [10.0, -20.0], "{what}");
        let trim = STUB_BOXES.trim.rect;
        match what {
            "as they stand" => assert_eq!(seen(&files), was, "{what}"),
            "by a pair" => {
                // A pair is told by the corners of the pages as they are shown.
                let corner = |tab| files.view(tab).area_point([0.0; 2]).expect("a page");
                let [one, other] = [corner(a), corner(b)];
                let moved = plus(one, shift.map(|by| by * SCALE));
                assert!(near(moved, other, 1e-6), "{what}: {moved:?}, {other:?}");
            }
            _ => {
                let [one, other] = [a, b].map(|tab| files.at(tab, [trim.left, trim.top]));
                assert!(near(one, other, 1e-6), "{what}: {one:?}, {other:?}");
            }
        }
        let before = seen(&files);
        files.run(a, "view.pan", json!({ "dx": 21.0, "dy": -34.0 }));
        for (was, now) in before.iter().flatten().zip(seen(&files).iter().flatten()) {
            assert!(near(plus(*was, [21.0, -34.0]), *now, 1e-6), "{what}");
        }
        assert_eq!(files.tilts(), [10.0, -20.0], "{what}");
        // Before they were linked each stood upright in its history.
        files.settle();
        let steps = files.steps(b);
        assert!(steps > 1, "{what}: {steps}");
        for _ in 0..steps {
            files.bench.session.step_view(b, true);
            assert_eq!(files.tilts(), [10.0, -20.0], "{what}");
        }
    }
}

/// the points of artwork askew by 0.3 degrees give the second file an angle, whichever way;
/// its history goes with it and brings no other; and what the strip and the field say.
#[test]
fn the_second_file_takes_the_angle() {
    for degrees in [0.3, -0.3] {
        let what = format!("askew by {degrees}");
        let (mut files, [a, b]) = Files::linked("points-angle", [4.0, 6.0]);
        for (dx, dy) in [(15.0, -20.0), (-40.0, 10.0)] {
            files.run(b, "view.link.alone", json!({}));
            files.run(b, "view.pan", json!({ "dx": dx, "dy": dy }));
            files.run(b, "view.link.alone", json!({}));
            files.settle();
        }
        let was = files.behind(b);
        assert!(was.len() > 1, "{what}");
        let places = two(a, b, degrees, false);
        files.align(&places, 0.02);
        assert_eq!(files.tilts(), [0.0, -degrees], "{what}");
        hold(&files, &places, &what);

        // The strip has no sign, the field of the second file has.
        let told = files.bench.session.points_told(a).points.expect("points");
        assert_eq!(told.turned_by(), "0.3", "{what}");
        let field = crate::viewing::angle(&files.bench.session, b);
        let Some(Content::Stepped { amount, .. }) = field else {
            panic!("{what}: {field:?}");
        };
        let Content::Amount { value, enabled, .. } = *amount else {
            panic!("{what}: no amount");
        };
        assert!(enabled && value == -degrees, "{what}: {value}");

        // Each place kept shows the artwork it did.
        let now = files.behind(b);
        let kept = &now[now.len() - was.len()..];
        for (was, now) in was.iter().zip(kept) {
            assert_eq!(now.tilt.degrees(), -degrees, "{what}");
            let (was, now) = (was.center.expect("a page"), now.center.expect("a page"));
            assert!(near(now, files.view(b).tilt().turn(was), 1e-6), "{what}");
        }
        for _ in 0..2 {
            let was = files.middle(b);
            files.run(b, "view.place.previous", json!({}));
            assert!(!near(files.middle(b), was, 0.1), "{what}: a place back");
            assert_eq!(files.tilts(), [0.0, -degrees], "{what}, Back");
            hold(&files, &places, &format!("{what}, Back"));
        }

        // B dragged, and back.
        let (_, in_b) = places[1][1];
        files.point(b, Some("b"), plus(in_b, [2.0, 9.0]));
        assert_ne!(files.tilts(), [0.0, -degrees], "{what}");
        files.point(b, Some("b"), in_b);
        assert_eq!(files.tilts(), [0.0, -degrees], "{what}, dragged back");
        hold(&files, &places, &what);
    }
}

/// an angle typed in the second file turns it alone, about the middle of its window or about
/// A, and the first one is asked for nothing.
#[test]
fn an_angle_typed_turns_one_file() {
    for pointed in [false, true] {
        let what = format!("with both points: {pointed}");
        let (mut files, [a, b]) = Files::linked("points-typed", [4.0, 6.0]);
        let places = two(a, b, 0.3, false);
        if pointed {
            files.align(&places, 0.02);
        }
        files.settle();
        for tab in [a, b] {
            files.bench.session.turn(tab);
            files.bench.drain(&files.stub.clone());
        }
        let (stays, asked) = ((files.spot(a), files.steps(a)), files.stub.calls());
        let pivot = match pointed {
            true => places[0][1].1,
            false => files.middle(b),
        };
        let stood = files.at(b, pivot);
        files.turn_to(b, 2.0);
        assert_eq!(files.tilts(), [0.0, 2.0], "{what}");
        assert!(near(files.at(b, pivot), stood, 1e-6), "{what}");
        assert_eq!((files.spot(a), files.steps(a)), stays, "{what}");
        files.bench.drain(&files.stub.clone());
        files.bench.session.turn(a);
        files.bench.drain(&files.stub.clone());
        let calls = files.stub.calls.lock().expect("the calls");
        let mut tilts = calls[asked..].iter().map(|call| call.tilts[0].degrees());
        let turned = tilts.len() > 0 && tilts.all(|of| of == 2.0);
        assert!(turned, "{what}: the tiles of the second alone");
        drop(calls);
        if pointed {
            files.lie(&places[0], &what);
            assert!(matches!(files.off(a, b), Some(Off::ByA(_))), "{what}");
            files.point(b, Some("b"), places[1][1].1);
            assert_eq!(files.tilts(), [0.0, -0.3], "{what}: B set anew");
            hold(&files, &places, &what);
        }
    }

    // One that moves alone is turned by itself, and alone still.
    let (mut files, [a, b]) = Files::linked("points-typed", [4.0, 6.0]);
    files.run(b, "view.link.alone", json!({}));
    let was = files.spot(a);
    files.turn_to(b, 2.0);
    assert_eq!(files.tilts(), [0.0, 2.0]);
    assert!(files.bench.session.linked_alone(b));
    assert_eq!(files.spot(a), was);
    // Into a pane it comes at that angle, the corners of the trim boxes on each other.
    assert!(files.bench.session.set_panes(a, 2));
    assert_eq!(files.tilts(), [0.0, 2.0]);
    let trim = STUB_BOXES.trim.rect;
    files.lie(&[a, b].map(|tab| (tab, [trim.left, trim.top])), "in a pane");
}

/// a file turned while it moves alone takes its points, and shows them, at the angle it
/// has now and not at the one it was left at.
#[test]
fn a_file_turned_alone_has_its_points_where_they_are_seen() {
    for second_first in [false, true] {
        let what = format!("the second clicked first: {second_first}");
        let (mut files, [a, b]) = Files::linked("points-alone-turned", [4.0, 6.0]);
        let places = two(a, b, 0.3, false);
        let clicks = places.map(|[one, other]| match second_first {
            true => [other, one],
            false => [one, other],
        });
        files.run(b, "view.link.alone", json!({}));
        files.turn_to(b, 2.0);
        files.align(&clicks[..1], 0.02);
        files.lie(&places[0], &what);
        files.align(&clicks[1..], 0.02);
        assert_eq!(files.tilts(), [0.0, -0.3], "{what}");
        hold(&files, &places, &what);

        files.run(b, "view.link.alone", json!({}));
        files.run(b, "view.orientation.reset", json!({}));
        assert_eq!(files.tilts(), [0.0, 0.0], "{what}");
        assert!(files.bench.session.linked_alone(b), "{what}");
        let shown = files.bench.session.points_shown(b);
        assert_eq!(shown.len(), 2, "{what}");
        for (point, [_, (_, corner)]) in shown.iter().zip(places) {
            // Told of the page as it is shown, and that stands upright.
            assert!(near(point.at, corner, 1e-6), "{what}: {:?}", point.at);
        }
    }
}

/// an angle typed within what the free clicks leave open stays as it is typed, after a nudge of B
/// that agrees with it too.
#[test]
fn an_angle_typed_within_the_clicks_stays() {
    let (mut files, [a, b]) = Files::linked("points-within", [4.0, 6.0]);
    let places = two(a, b, 1.0, false);
    // Two tenths of a degree by the four clicks.
    let error = 250.0 * 0.2_f64.to_radians() / 4.0;
    files.align(&places, error);
    assert_eq!(files.tilts(), [0.0, -1.0]);
    files.turn_to(b, -0.9);
    assert_eq!(
        (files.tilts(), files.count(a, b)),
        (vec![0.0, -0.9], Some(2))
    );
    let (_, in_b) = places[1][1];
    files.point_by(b, Some("b"), plus(in_b, [0.1, 0.05]), error);
    assert_eq!(
        (files.tilts(), files.count(a, b)),
        (vec![0.0, -0.9], Some(2))
    );
}

/// Remove Points gives back how the two stood, the angle between them too, at the angle the first
/// one has by now.
#[test]
fn points_removed_leave_the_angle_of_before() {
    let mut files = Files::new("points-removed", &[MIDDLE, [310.0, 415.0]]);
    let [a, b] = files.both();
    files.turn_to(b, 3.0);
    files.run(a, "view.link", json!({ "window": b.0 }));
    // The place of the second under one of the first.
    let under = |files: &Files| {
        let (stand, _) = files.link(a, b);
        AB.map(|at| {
            let shown = files.view(a).tilt().turn(at);
            let under = stand.laid().inverse().at(shown);
            files.view(b).tilt().back().turn(under)
        })
    };
    let was = under(&files);
    files.align(&two(a, b, -1.0, false), 0.02);
    assert_eq!(files.tilts(), [0.0, 1.0]);
    files.turn_to(a, 5.0);
    files.run(b, "view.link.points.clear", json!({}));
    assert_eq!(files.tilts(), [5.0, 8.0]);
    for (was, now) in was.into_iter().zip(under(&files)) {
        assert!(near(was, now, 1e-6), "{now:?} for {was:?}");
    }
}

/// Reset Orientation takes the angle of the file away, and what two points tie to it turns with it.
#[test]
fn reset_orientation_turns_what_is_tied() {
    for mirrored in [false, true] {
        let what = format!("mirrored: {mirrored}");
        let (mut files, [a, b]) = Files::linked("points-reset", [4.0, 6.0]);
        let places = two(a, b, if mirrored { -0.3 } else { 0.3 }, mirrored);
        files.align(&places, 0.02);
        let tilt = files.tilts()[1];
        assert!(tilt.abs() == 0.3, "{what}: {tilt}");
        files.run(b, "view.orientation.reset", json!({}));
        let first = if mirrored { tilt } else { -tilt };
        assert_eq!(files.tilts(), [first, 0.0], "{what}");
        assert_eq!(files.orientation(b), UPRIGHT, "{what}");
        hold(&files, &places, &what);
    }

    // The first repeats its page, and is turned by nothing.
    let (mut files, [a, b]) = Files::linked("points-reset", [4.0, 6.0]);
    files.align(&two(a, b, 0.3, false), 0.02);
    files.run(a, "repeat.on", json!({ "on": true }));
    files.run(b, "view.orientation.reset", json!({}));
    assert_eq!(files.tilts(), [0.0, 0.0]);

    // Nothing ties the first one: what was typed in the second is undone there.
    for pointed in [false, true] {
        let what = format!("with A: {pointed}");
        let (mut files, [a, b]) = Files::linked("points-reset", [4.0, 6.0]);
        if pointed {
            files.align(&two(a, b, 0.0, false)[..1], 0.02);
        }
        let was = files.spot(a);
        files.turn_to(b, 10.0);
        assert_eq!(files.tilts(), [0.0, 10.0], "{what}");
        files.run(b, "view.orientation.reset", json!({}));
        assert_eq!(files.tilts(), [0.0, 0.0], "{what}");
        assert!(files.spot(a).near(&was, 1e-6), "{what}");
    }
}

/// a file whose angle leaves the range takes a quarter turn, and its history with it.
#[test]
fn a_file_turned_past_its_range_keeps_its_history() {
    let mut files = Files::new("points-range", &[MIDDLE, [310.0, 415.0]]);
    let [a, b] = files.both();
    files.turn_to(a, 30.0);
    files.run(a, "view.link", json!({ "window": b.0 }));
    files.align(&two(a, b, 50.0, false), 0.02);
    assert_eq!(files.tilts(), [30.0, -20.0]);
    files.settle();
    files.run(a, "view.pan", json!({ "dx": 40.0, "dy": 25.0 }));
    files.settle();
    let seen = |files: &Files| {
        let view = files.view(a);
        let look = view.orientation();
        view.tilt().told(look.turns(), look.mirrored())
    };
    files.run(b, "view.orientation.reset", json!({}));
    assert_eq!(
        (seen(&files), files.tilts()),
        ("50".to_string(), vec![-40.0, 0.0])
    );
    let was = files.middle(a);
    files.run(a, "view.place.previous", json!({}));
    assert!(!near(files.middle(a), was, 0.1), "a place back");
    assert_eq!(seen(&files), "50");
}

/// a third file tied to the second turns with it, one with no points stays; one that cannot
/// be turned stands as it did and tells what is left.
#[test]
fn files_aligned_with_the_second_turn_with_it() {
    for repeats in [false, true] {
        let what = format!("the third repeats its page: {repeats}");
        let centers = [MIDDLE, [305.0, 425.0], [290.0, 415.0], [300.0, 410.0]];
        let mut files = Files::new("points-tied", &centers);
        let [a, b, c, d] = [0, 1, 2, 3].map(|at| files.tabs[at]);
        for other in [b, c, d] {
            files.run(a, "view.link", json!({ "window": other.0 }));
        }
        let places = two(a, b, 0.3, false);
        // The artwork of the third as in the second.
        let tied = places.map(|[_, (_, at)]| [(c, plus(at, [3.0, 5.0])), (b, at)]);
        files.align(&tied, 0.02);
        if repeats {
            // That is shown whole, and all of them with it.
            files.run(c, "repeat.on", json!({ "on": true }));
            files.stand(a, MIDDLE);
        }
        // By A the first one comes; from then on the fourth is to stay on it.
        files.align(&places[..1], 0.02);
        let was = files.link(a, d).0;
        files.align(&places[1..], 0.02);
        hold(&files, &places, &what);
        assert!(same(&files.link(a, d).0, &was), "{what}");
        let third = if repeats { 0.0 } else { -0.3 };
        assert_eq!(files.tilts(), [0.0, -0.3, third, 0.0], "{what}");
        assert_eq!(files.count(b, c), Some(2), "{what}");
        if repeats {
            let off = files.off(b, c);
            assert!(
                matches!(off, Some(Off::Askew { degrees, .. }) if (degrees - 0.3).abs() < 1e-3),
                "{what}: {off:?}"
            );
        } else {
            hold(&files, &tied, &what);
        }
    }


    let (mut files, [a, b]) = Files::linked("points-tied", [4.0, 6.0]);
    files.run(b, "repeat.on", json!({ "on": true }));
    files.align(&two(a, b, 0.3, false), 0.02);
    assert_eq!(files.tilts(), [0.0, 0.0]);
    assert!(matches!(files.off(a, b), Some(Off::Askew { .. })));
}

/// points go with the place they gave, and with nothing else.
#[test]
fn points_live_as_long_as_they_are_true() {
    type Act = fn(&mut Files, [WindowId; 2]);
    let acts: [(&str, Act, Option<u8>); 6] = [
        (
            "Unlink",
            |files, [a, _]| files.run(a, "view.unlink", json!({})),
            None,
        ),
        (
            "another document",
            |files, [_, b]| {
                let path = files.folder.file("other.pdf", &pdf(&[[595, 842]; 7]));
                files.run(b, "file.open", json!({ "path": path }));
                files.bench.drain(&files.stub.clone());
            },
            None,
        ),
        (
            "a pair of an extension",
            |files, [a, b]| {
                let pair = json!({
                    "page": 0, "shift": [1.0, 2.0], "zoom": 1.0, "turn": 0, "mirror": false,
                    "points": 2
                });
                files.run(a, "view.link", json!({ "window": b.0, "pair": pair }));
            },
            Some(0),
        ),
        (
            "moved alone",
            |files, [a, _]| {
                files.run(a, "view.link.alone", json!({}));
                files.run(a, "view.pan", json!({ "dx": 9.0, "dy": 0.0 }));
                files.run(a, "view.link.alone", json!({}));
            },
            Some(0),
        ),
        (
            "alone and again",
            |files, [a, _]| {
                files.run(a, "view.link.alone", json!({}));
                files.run(a, "view.link.alone", json!({}));
            },
            Some(1),
        ),
        (
            "a new version",
            |files, [_, b]| {
                let was = files.view(b).document();
                let mut version = pdf(&[[595, 842]; 3]);
                version.extend_from_slice(b"\n% another one\n");
                files.folder.file("1.pdf", &version);
                files.run(b, "file.reload", json!({}));
                files.bench.drain(&files.stub.clone());
                assert_ne!(files.view(b).document(), was, "it is reloaded");
            },
            Some(1),
        ),
    ];
    for (what, act, count) in acts {
        let (mut files, [a, b]) = Files::linked("points-true", [20.0, -15.0]);
        files.click(a, [280.0, 410.0]);
        files.click(b, [335.0, 395.0]);
        assert_eq!(files.count(a, b), Some(1), "{what}");
        act(&mut files, [a, b]);
        assert_eq!(files.count(a, b), count, "{what}");
        if count == Some(1) {
            files.lie(&[(a, [280.0, 410.0]), (b, [335.0, 395.0])], what);
        }
    }
}

/// on another page a click begins an A anew, and the former points stay till it is
/// whole.
#[test]
fn points_are_of_one_pair_of_pages() {
    let (mut files, [a, b]) = Files::linked("points-pages", [20.0, -15.0]);
    for (in_a, in_b) in [
        ([280.0, 410.0], [335.0, 395.0]),
        ([350.0, 450.0], [405.0, 435.0]),
    ] {
        files.click(a, in_a);
        files.click(b, in_b);
    }
    assert_eq!(files.count(a, b), Some(2));
    let (link, _) = files.link(a, b);
    files.click(a, [300.0, 400.0]);
    files.click(b, [300.0, 400.0]);
    assert!(same(&files.link(a, b).0, &link), "no third point");

    files.run(a, "view.page.go", json!({ "page": 2 }));
    assert_eq!(files.view(b).page(), 2);
    files.click(a, [280.0, 410.0]);
    assert_eq!(files.count(a, b), Some(2), "half a point");
    files.click(b, [290.0, 440.0]);
    assert_eq!(files.count(a, b), Some(1), "an A anew");
    files.lie(&[(a, [280.0, 410.0]), (b, [290.0, 440.0])], "on page 2");

    // Half a point goes with the link: a click after it is the first again.
    files.run(a, "view.page.go", json!({ "page": 1 }));
    files.click(a, [280.0, 410.0]);
    files.run(a, "view.unlink", json!({}));
    files.run(a, "view.link", json!({ "window": b.0 }));
    files.click(b, [290.0, 440.0]);
    assert_eq!(files.count(a, b), Some(0));
    files.click(a, [280.0, 410.0]);
    files.lie(&[(a, [280.0, 410.0]), (b, [290.0, 440.0])], "linked anew");
}

/// a third file aligned with one that is aligned already, whichever is clicked last.
#[test]
fn three_files_lie_on_one_place() {
    for last in [1, 2] {
        let centers = [MIDDLE, [310.0, 410.0], [280.0, 440.0]];
        let mut files = Files::new("points-three", &centers);
        let [a, b, c] = [files.tabs[0], files.tabs[1], files.tabs[2]];
        for other in [b, c] {
            files.run(a, "view.link", json!({ "window": other.0 }));
        }
        let places = [
            (a, [280.0, 410.0]),
            (b, [330.0, 395.0]),
            (c, [262.0, 447.0]),
        ];
        files.click(a, places[0].1);
        files.click(b, places[1].1);
        files.click(files.tabs[3 - last], places[3 - last].1);
        let was = files.spot(files.tabs[last]);
        files.click(files.tabs[last], places[last].1);
        let what = format!("clicked last: {last}");
        assert_eq!(files.spot(files.tabs[last]), was, "{what}");
        let counts = [(a, b), (b, c), (a, c)].map(|(one, two)| files.count(one, two));
        assert_eq!(counts, [Some(1), Some(1), Some(0)], "{what}");
        files.lie(&places, &what);
    }
}

/// the second file takes the turn and the mirror, whichever was clicked last, and no
/// Back takes them from it.
#[test]
fn the_second_file_turns() {
    let turn = UPRIGHT.mirror().turned(1);
    let (in_a, along) = ([270.0, 400.0], [85.0, 53.0]);
    let points = [in_a, plus(in_a, along)].map(|at| [at, of_second(turn, at)]);
    for last in [1, 0] {
        let (mut files, [a, b]) = Files::linked("points-turn", [5.0, 8.0]);
        files.run(b, "view.link.alone", json!({}));
        files.run(b, "view.pan", json!({ "dx": 15.0, "dy": -20.0 }));
        files.run(b, "view.link.alone", json!({}));
        files.settle();
        let tabs = [a, b];
        for point in points {
            files.click(tabs[1 - last], point[1 - last]);
            let was = files.at(tabs[last], point[last]);
            files.click(tabs[last], point[last]);
            let now = files.at(tabs[last], point[last]);
            assert!(near(was, now, 1e-6), "clicked last: {last}");
        }
        let looks = |files: &Files| tabs.map(|tab| files.orientation(tab));
        let stand = |files: &Files, what: &str| {
            assert_eq!(looks(files), [UPRIGHT, turn.undone()], "{what}");
            for [in_a, in_b] in points {
                files.lie(&[(a, in_a), (b, in_b)], what);
            }
        };
        stand(&files, &format!("clicked last: {last}"));
        for back in [1, 2] {
            let was = files.spot(b);
            files.run(b, "view.place.previous", json!({}));
            let now = files.spot(b);
            assert!(now.center != was.center && now.scale == SCALE, "{back}");
            stand(&files, &format!("clicked last: {last}, Back {back}"));
        }
    }
}

/// a third file turns with the second where it has points with it, and no Back in it
/// mirrors the first.
#[test]
fn a_third_file_turns_only_by_its_points() {
    let turn = UPRIGHT.mirror();
    let (in_a, along) = ([270.0, 400.0], [85.0, 53.0]);
    for aligned in [false, true] {
        let centers = [MIDDLE, [305.0, 425.0], [290.0, 415.0]];
        let mut files = Files::new("points-third", &centers);
        let [a, b, c] = [files.tabs[0], files.tabs[1], files.tabs[2]];
        for other in [b, c] {
            files.run(a, "view.link", json!({ "window": other.0 }));
        }
        if aligned {
            files.click(c, [300.0, 430.0]);
            files.click(b, [310.0, 420.0]);
        }
        files.settle();
        for at in [in_a, plus(in_a, along)] {
            files.click(a, at);
            files.click(b, of_second(turn, at));
        }
        let what = format!("aligned: {aligned}");
        let third = if aligned { turn } else { UPRIGHT };
        let looks = |files: &Files| [a, b, c].map(|tab| files.orientation(tab));
        assert_eq!(looks(&files), [UPRIGHT, turn, third], "{what}");
        assert_eq!(files.count(b, c), Some(u8::from(aligned)), "{what}");
        let was = files.spot(c).center;
        files.run(c, "view.place.previous", json!({}));
        assert_ne!(files.spot(c).center, was, "{what}");
        assert_eq!(looks(&files), [UPRIGHT, turn, third], "{what}, Back");
    }
}

/// one file turned by hand, about the middle of its window or about A; the other one
/// stays and has no step, and the two go on together.
#[test]
fn one_file_is_turned_by_hand() {
    let (in_a, in_b) = ([280.0, 410.0], [310.0, 400.0]);
    for (pointed, turned) in [(false, 1), (true, 1), (true, 0), (false, 0)] {
        let what = format!("with A: {pointed}, turned: {turned}");
        let mut files = Files::new("points-by-hand", &[MIDDLE, [310.0, 415.0]]);
        let [a, b] = files.both();
        // The first is turned beside a second that is mirrored.
        if turned == 0 {
            files.run(b, "view.mirror", json!({}));
        }
        files.run(a, "view.link", json!({ "window": b.0 }));
        let (first, _) = files.link(b, a);
        if pointed {
            files.click(a, in_a);
            files.click(b, in_b);
        }
        files.settle();
        let (own, other) = (files.both()[turned], files.both()[1 - turned]);
        let pivot = match pointed {
            true => [in_a, in_b][turned],
            false => files.spot(own).center.expect("a page"),
        };
        let (stood, was) = (files.at(own, pivot), files.orientation(own));
        let stays = (files.spot(other), files.steps(other));
        files.run(own, "view.link.turn", json!({ "quarters": 1 }));
        assert_eq!(files.orientation(own), was.turned(1), "{what}");
        assert!(near(files.at(own, pivot), stood, 1e-6), "{what}");
        assert_eq!((files.spot(other), files.steps(other)), stays, "{what}");
        assert_eq!(files.link(b, a).1, pointed, "{what}");
        if pointed {
            files.lie(&[(a, in_a), (b, in_b)], &what);
        }

        // A pan moves the artwork alike.
        let seen = |files: &Files| [a, b].map(|tab| files.at(tab, MIDDLE));
        let before = seen(&files);
        files.run(a, "view.pan", json!({ "dx": 21.0, "dy": -34.0 }));
        for (was, now) in before.into_iter().zip(seen(&files)) {
            assert!(near(plus(was, [21.0, -34.0]), now, 1e-6), "{what}");
        }

        // View's own Rotate turns both, and the points know nothing of it.
        let looks = [a, b].map(|tab| files.orientation(tab).turned(1));
        files.run(own, "view.turn.clockwise", json!({}));
        assert_eq!([a, b].map(|tab| files.orientation(tab)), looks, "{what}");
        if pointed {
            // The turn made since the point goes with it.
            files.run(other, "view.link.points.clear", json!({}));
            let (now, hand) = files.link(b, a);
            assert!(!hand && same(&now, &first), "{what}: {now:?}");
        }
    }
}

/// with both points there what was done last holds.
#[test]
fn a_turn_by_hand_and_the_points() {
    let places = [
        ([250.0, 420.0], [262.0, 411.0]),
        ([340.0, 420.0], [352.0, 411.0]),
    ];
    let (mut files, [a, b]) = Files::linked("points-last", [4.0, 6.0]);
    for (in_a, in_b) in places {
        files.click(a, in_a);
        files.click(b, in_b);
    }
    let lie = |files: &Files, what: &str| {
        assert_eq!(files.count(a, b), Some(2), "{what}");
        for (in_a, in_b) in places {
            files.lie(&[(a, in_a), (b, in_b)], what);
        }
    };
    lie(&files, "both");

    files.run(b, "view.link.turn", json!({ "quarters": 1 }));
    assert_eq!(files.count(a, b), Some(1));
    files.lie(&[(a, places[0].0), (b, places[0].1)], "A");
    // B turned by a quarter about A, 90 points away.
    let [one, two] = [files.at(a, places[1].0), files.at(b, places[1].1)];
    let off = (one[0] - two[0]).hypot(one[1] - two[1]);
    assert!((off - 90.0 * 2.0_f64.sqrt() * SCALE).abs() < 1e-6, "{off}");
    files.point(b, Some("b"), places[1].1);
    assert_eq!(files.orientation(b), UPRIGHT);
    lie(&files, "B set anew");

    let was = (files.spot(a), files.steps(a));
    files.run(b, "view.link.mirror", json!({}));
    assert!(files.orientation(b).mirrored() && !files.orientation(a).mirrored());
    assert_eq!((files.spot(a), files.steps(a)), was);
    lie(&files, "mirrored");
    let look = files.orientation(b);
    files.run(b, "view.link.mirror", json!({ "mirrored": true }));
    assert_eq!(files.orientation(b), look, "mirrored already");
}

/// a file that moves alone is linked again where it stands before it turns, and the
/// mark its pan gave it stays.
#[test]
fn a_file_alone_turns_where_it_stands() {
    let (mut files, [a, b]) = Files::linked("points-alone", [4.0, 6.0]);
    files.run(b, "view.link.alone", json!({}));
    files.run(b, "view.pan", json!({ "dx": 30.0, "dy": 45.0 }));
    let (at, still) = (files.spot(b).center.expect("a page"), files.spot(a));
    files.run(b, "view.link.turn", json!({ "quarters": -1 }));
    assert!(!files.bench.session.linked_alone(b));
    assert_eq!(files.orientation(b), UPRIGHT.turned(3));
    assert!(near(files.spot(b).center.expect("a page"), at, 1e-6));
    assert_eq!(files.spot(a), still);
    assert!(files.link(a, b).1, "the mark of a hand");
}



#[test]
fn one_document_turned_to_itself() {
    for pages in [[1, 2], [1, 1]] {
        let pointed = pages[0] != pages[1];
        let mut files = Files::new("points-itself", &[MIDDLE]);
        let a = files.tabs[0];
        let b = files.bench.session.open_window();
        files.bench.session.set_area(b, 500.0, 700.0, 1.0);
        let path = files.folder.file("0.pdf", &pdf(&[[595, 842]; 2]));
        files.run(b, "file.open", json!({ "path": path }));
        files.bench.drain(&files.stub.clone());
        files.run(b, "view.page.go", json!({ "page": pages[1] }));
        files.tabs.push(b);
        files.stand(b, [310.0, 430.0]);
        files.settle();
        files.run(a, "view.link", json!({ "window": b.0 }));
        let places = [(a, [290.0, 400.0]), (b, [305.0, 418.0])];
        if pointed {
            for (tab, at) in places {
                files.click(tab, at);
            }
        }
        files.run(b, "view.link.turn", json!({ "quarters": 1 }));
        let (was, _) = files.link(a, b);
        assert_eq!(was.turn != UPRIGHT, pointed, "the same place, or as seen");
        for _ in 0..2 {
            files.run(b, "view.link.alone", json!({}));
        }
        let (now, _) = files.link(a, b);
        assert!(same(&now, &was), "{pages:?}: {now:?} for {was:?}");
        assert_eq!(files.count(a, b), Some(u8::from(pointed)), "{pages:?}");
        if pointed {
            files.lie(&places, "turned with A");
        }
    }
}

/// of one document in two windows a quarter turn keeps the place where the two stand at one
/// angle, and the middle of the window where they do not.
#[test]
fn one_document_at_two_angles() {
    for other in [5.0, 8.0] {
        let what = format!("at 5 and {other}");
        let mut files = Files::new("points-angles", &[MIDDLE]);
        let a = files.tabs[0];
        let b = files.bench.session.open_window();
        files.bench.session.set_area(b, 500.0, 700.0, 1.0);
        let path = files.folder.file("0.pdf", &pdf(&[[595, 842]; 2]));
        files.run(b, "file.open", json!({ "path": path }));
        files.bench.drain(&files.stub.clone());
        files.tabs.push(b);
        files.stand(b, [310.0, 430.0]);
        files.turn_to(a, 5.0);
        files.turn_to(b, other);
        files.settle();
        files.run(a, "view.link", json!({ "window": b.0 }));
        let ((was, _), middle) = (files.link(a, b), files.middle(b));
        files.run(b, "view.link.turn", json!({ "quarters": 1 }));
        let (now, _) = files.link(a, b);
        assert!(near(files.middle(b), middle, 1e-6), "{what}");
        if other == 5.0 {
            assert!(
                now.turn == UPRIGHT && near(now.shift, was.shift, 1e-6),
                "{what}"
            );
        } else {
            assert_eq!(now.turn, was.turn.turned(1), "{what}");
        }
    }
}

/// Where the crop box begins on the pages of [`Files::at_fit`], from the page's corner.
const CROP: [f64; 2] = [15.0, 10.0];


const FIRST: [[f64; 2]; 2] = [[100.0, 100.0], [80.0, 150.0]];
const SECOND: [[f64; 2]; 2] = [[140.0, 120.0], [130.0, 90.0]];
const APART: [f64; 2] = [33.0, 7.0];

/// The place of the second file that is `at` of the first, each told from its crop box's corner.
fn apart([x, y]: [f64; 2]) -> [f64; 2] {
    [x + APART[0] - CROP[0], y + APART[1] - CROP[1]]
}

/// two aligned files lie on each other wherever the window centers a page or holds it.
#[test]
fn aligned_files_lie_on_each_other_at_every_scale() {
    type Map = fn([f64; 2]) -> [f64; 2];
    let places = [[20.0, 30.0], [75.0, 62.0]];
    let maps: [(&str, Map, usize); 3] = [
        ("moved", apart, 1),
        ("125 %", |[x, y]| apart([1.25 * x, 1.25 * y]), 2),
        (
            "turned and mirrored",
            |[x, y]| {
                let way = UPRIGHT.mirror().turned(1).way([x - 50.0, y - 50.0]);
                plus(way, [48.0, 61.0])
            },
            2,
        ),
    ];
    for (name, map, count) in maps {
        let mut files = Files::at_fit("points-limits", [400.0; 2], &[&FIRST, &SECOND]);
        let [a, b] = files.both();
        for at in &places[..count] {
            files.click(a, *at);
            files.click(b, map(*at));
        }
        let lie = |files: &Files, what: &str| {
            for at in places {
                files.lie(&[(a, at), (b, map(at))], &format!("{name}, {what}"));
            }
            assert_eq!(files.count(a, b), Some(count as u8), "{name}, {what}");
        };
        lie(&files, "at Fit");
        for _ in 0..2 {
            files.run(b, "view.link.alone", json!({}));
        }
        lie(&files, "alone and again");
        assert_eq!(files.view(b).zoom(), Zoom::Fit, "{name}");

        // The first page alone fits 400, the second does not.
        files.run(a, "view.zoom.set", json!({ "scale": 3.5 }));
        lie(&files, "one page fits");
        files.run(b, "view.zoom.set", json!({ "scale": 4.0 }));
        for [dx, dy] in [[1e4, 1e4], [-1e4, 0.0], [0.0, -1e4]] {
            for tab in [a, b] {
                files.run(tab, "view.pan", json!({ "dx": dx, "dy": dy }));
                lie(&files, "panned to the end");
            }
        }
        for [width, height] in [[450.0, 300.0], [700.0, 650.0], [400.0, 400.0]] {
            files.bench.session.set_area(a, width, height, 1.0);
            lie(&files, "another area");
        }
        for page in [2, 1] {
            files.run(a, "view.page.go", json!({ "page": page }));
            lie(&files, "another page");
        }
        files.run(a, "view.zoom.fit", json!({}));
        for page in [2, 1] {
            files.run(b, "view.page.go", json!({ "page": page }));
            lie(&files, "another page at Fit");
        }

        // The tab Differences shows the second page, and as its file does.
        files.run(b, "window.tab.differences", json!({ "on": true }));
        let tab = files.bench.session.shown_tab(a).expect("a tab");
        assert!(files.bench.session.is_differences(tab), "{name}");
        for at in places.map(map) {
            files.lie(&[(b, at), (tab, at)], &format!("{name}, Differences"));
        }
        files.run(tab, "window.tab.differences", json!({ "on": false }));

        // Side by side, the same in each.
        assert!(files.bench.session.set_panes(a, 2));
        for tab in [a, b] {
            files.bench.session.set_area(tab, 300.0, 350.0, 1.0);
        }
        lie(&files, "in panes");
    }
}

/// two pages of one size with the artwork moved sideways, in a window wider than they need: the
/// scale of Fit stays, the place is the common middle, and the file clicked last has no step of it.
#[test]
fn a_click_at_fit_goes_to_the_common_middle() {
    let page: &[[f64; 2]] = &[[100.0, 100.0]];
    let mut files = Files::at_fit("points-sideways", [600.0, 400.0], &[page, page]);
    let [a, b] = files.both();
    let middle = |files: &Files| files.at(a, [50.0, 50.0]);
    let was = (files.view(a).scale(), files.steps(b));
    assert_eq!((was.0, middle(&files)), (4.0, [300.0, 200.0]));
    let (in_a, in_b) = ([50.0, 50.0], [50.0 + 20.0 - CROP[0], 50.0 - CROP[1]]);
    files.click(a, in_a);
    files.click(b, in_b);
    for tab in [a, b] {
        let view = files.view(tab);
        assert_eq!((view.scale(), view.zoom()), (4.0, Zoom::Fit));
    }
    // The second page begins 20 points left of the first.
    assert!(near(middle(&files), [340.0, 200.0], 1e-6));
    files.lie(&[(a, in_a), (b, in_b)], "at Fit");
    assert_eq!(files.steps(b), was.1);

    files.run(a, "view.link.points.clear", json!({}));
    assert!(near(middle(&files), [300.0, 200.0], 1e-6));
}

/// files linked with no points stand at Fit by their own pages.
#[test]
fn a_link_with_no_points_has_no_common_limits() {
    let files = Files::at_fit("points-none", [400.0; 2], &[&FIRST, &SECOND]);
    for (tab, [width, height]) in files.both().into_iter().zip([FIRST[0], SECOND[0]]) {
        let view = files.view(tab);
        let middle = view.area_point([width / 2.0, height / 2.0]);
        assert!(near(middle.expect("a page"), [200.0, 200.0], 1e-6));
        assert!(view.bounds() == view.stage());
    }
}

/// a file that moves alone changes nothing for the other, and its points stay as long as it
/// comes back to where it was; else each stands by its own page again.
#[test]
fn a_file_alone_leaves_the_common_limits_as_they_are() {
    let places = ([20.0, 30.0], apart([20.0, 30.0]));
    let aligned = |pages: &[&[[f64; 2]]]| {
        let mut files = Files::at_fit("points-left", [400.0; 2], pages);
        let [a, b] = files.both();
        files.click(a, places.0);
        files.click(b, places.1);
        (files, [a, b])
    };
    let middle = |files: &Files, tab: WindowId| {
        let view = files.view(tab);
        let [width, height] = view.page_size().expect("a page");
        let middle = view.area_point([width / 2.0, height / 2.0]);
        middle.expect("a page")
    };
    // The third has no points: led by the other, it has all limits written anew meanwhile.
    for own in [0, 1] {
        let (mut files, tabs) = aligned(&[&FIRST, &SECOND, &SECOND]);
        let (own, other) = (tabs[own], tabs[1 - own]);
        let was = files.spot(other);
        files.run(own, "view.link.alone", json!({}));
        files.run(own, "view.page.go", json!({ "page": 2 }));
        assert!(near(middle(&files, own), [200.0; 2], 1e-6), "its own page");
        assert_eq!(files.spot(other), was);
        for page in [2, 1] {
            files.run(other, "view.page.go", json!({ "page": page }));
        }
        assert_eq!(files.spot(other), was);
        files.run(own, "view.page.go", json!({ "page": 1 }));
        files.run(own, "view.link.alone", json!({}));
        let now = (files.spot(other), files.count(own, other));
        assert_eq!(now, (was, Some(1)));
        files.lie(&[(tabs[0], places.0), (tabs[1], places.1)], "linked again");
    }

    // Left elsewhere, it stays there, past the end of its own page too; the other keeps its scale
    // and stands in the middle of its own page.
    for own in [1, 0] {
        let (mut files, tabs) = aligned(&[&FIRST, &SECOND]);
        let (own, other) = (tabs[own], tabs[1 - own]);
        let scale = files.view(other).scale();
        files.run(own, "view.link.alone", json!({}));
        files.run(own, "view.zoom.set", json!({ "scale": 9.0 }));
        let view = files.view(own);
        let [left, top] = view.area_point([0.0; 2]).expect("a page");
        let pan = json!({ "dx": 150.0 - left, "dy": -40.0 - top });
        files.run(own, "view.pan", pan);
        let was = files.spot(own);
        files.run(own, "view.link.alone", json!({}));
        assert_eq!(files.count(own, other), Some(0));
        let now = files.spot(own);
        assert!(now.scale == was.scale, "{now:?}");
        let (now, was) = (now.center.expect("a page"), was.center.expect("a page"));
        assert!(near(now, was, 1e-6), "{now:?} for {was:?}");
        assert!(near(middle(&files, other), [200.0; 2], 1e-6));
        assert_eq!(files.view(other).scale(), scale);
    }
}

/// The tool of the points in the hand of a window, driven by the pointer.
struct InHand {
    files: Files,
    tool: Box<dyn Tool>,
}

impl InHand {
    fn event(&mut self, tab: WindowId, kind: PointerKind, at: [f64; 2], mods: Mods) -> Reply {
        let session = &mut self.files.bench.session;
        let [x, y] = at;
        let event = PointerEvent {
            kind,
            button: Some(Button::Primary),
            mods,
            surface: SurfacePoint { x, y },
            page: session.view(tab).and_then(|view| view.user_point(at)),
        };
        session.pointer(tab, &event);
        self.tool
            .pointer(&mut ToolContext::new(session, tab), &event)
    }

    /// A press at `from` and a release at `to`, and the command it gives.
    fn press(
        &mut self,
        tab: WindowId,
        from: [f64; 2],
        to: [f64; 2],
        mods: Mods,
    ) -> Option<Invocation> {
        self.event(tab, PointerKind::Move, from, mods);
        self.event(tab, PointerKind::Down, from, mods);
        self.event(tab, PointerKind::Move, to, mods);
        match self.event(tab, PointerKind::Up, to, mods) {
            Reply::Run(run) => Some(run),
            _ => None,
        }
    }

    /// The same with no snap, and its command run; the letter it was for.
    fn free(&mut self, tab: WindowId, from: [f64; 2], to: [f64; 2]) -> Option<Value> {
        let run = self.press(tab, from, to, Mods::PRIMARY).expect("a command");
        let letter = run.settings.get("letter").cloned();
        self.files.run(tab, &run.id, run.settings);
        letter
    }

    fn escape(&mut self, tab: WindowId) -> bool {
        let key = KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
            text: String::new(),
        };
        let mut cx = ToolContext::new(&self.files.bench.session, tab);
        match self.tool.key(&mut cx, &key) {
            Reply::Run(run) => {
                self.files.run(tab, &run.id, run.settings);
                true
            }
            _ => false,
        }
    }

    /// Where the points a file shows lie in its window, and whether each is whole.
    fn shown(&self, tab: WindowId) -> Vec<([f64; 2], bool)> {
        let points = self.files.bench.session.points_shown(tab).into_iter();
        points
            .map(|of| (self.files.at(tab, of.at), of.whole))
            .collect()
    }
}

/// what the tool asks of a click, a drag, an arrow and Esc, and what it snaps to.
#[test]
fn the_tool_sets_and_moves_the_points() {
    let page: &[[f64; 2]] = &[[100.0, 100.0]];
    let mut files = Files::at_fit("points-tool", [600.0, 600.0], &[page, page]);
    let [a, b] = files.both();
    let (registrar, session) = (&files.bench.registrar, &mut files.bench.session);
    registrar.give_points(session).expect("the points hold");
    files.run(a, "view.link.points", json!({}));
    let id = crate::LINK_POINTS.as_str();
    assert_eq!(files.bench.session.tool(a), Some(id), "in hand");
    settle(&mut files.bench);
    let tool = files.bench.registrar.make_tool(id).expect("the tool");
    let mut hand = InHand { files, tool };
    // A corner of the artwork, 40 from the left and the bottom of the page, and a place beside it.
    let corner = [40.0, 60.0];
    let pixel = 1.0 / hand.files.view(a).scale();
    let beside = plus(hand.files.at(a, corner), [-3.0, 2.0]);
    let put = |run: Option<Invocation>| {
        let settings = run.expect("a command").settings;
        let number = |value: &Value| value.as_f64().expect("a number");
        let at = [number(&settings["at"][0]), number(&settings["at"][1])];
        (at, number(&settings["error"]))
    };
    let (at, error) = put(hand.press(a, beside, beside, Mods::NONE));
    assert!(
        near(at, corner, 0.01) && error < pixel / 2.0,
        "a caught corner: {at:?}"
    );
    let (at, error) = put(hand.press(a, beside, beside, Mods::PRIMARY));
    let off = [-3.0 * pixel, 2.0 * pixel];
    assert!(
        near(at, plus(corner, off), 1e-6),
        "no snap with Primary: {at:?}"
    );
    assert!(
        (error - pixel).abs() < 1e-9,
        "a free click is off by a pixel: {error}"
    );
    hand.files.run(a, id, json!({ "snap": false }));
    assert_eq!(
        hand.files.bench.session.tool(a),
        Some(id),
        "the switch alone puts nothing away"
    );
    let (at, _) = put(hand.press(a, beside, beside, Mods::NONE));
    assert!(
        near(at, plus(corner, off), 1e-6),
        "no snap with the switch off: {at:?}"
    );

    // Half a point, moved by another click in the same file and taken away by Esc.
    for at in [beside, plus(beside, [40.0, 40.0])] {
        assert_eq!(hand.free(a, at, at), None);
        let shown = hand.shown(a);
        assert!(
            matches!(shown[..], [(of, false)] if near(of, at, 1e-6)),
            "{shown:?}"
        );
    }
    assert!(
        hand.escape(a) && hand.shown(a).is_empty(),
        "Esc takes the half point"
    );
    assert!(!hand.escape(a), "Esc has nothing to take");

    // A whole one: Esc leaves it. A press five pixels off takes it, one of seven sets another.
    let first = hand.files.at(a, [20.0, 20.0]);
    hand.free(a, first, first);
    hand.files.run(a, "window.tab.swap", json!({}));
    let second = hand.files.at(b, [25.0, 30.0]);
    hand.free(b, second, second);
    let together = |hand: &InHand, count: usize| {
        let (one, other) = (hand.shown(a), hand.shown(b));
        assert_eq!((one.len(), other.len()), (count, count));
        for ((one, whole), (other, _)) in one.iter().zip(&other) {
            assert!(*whole && near(*one, *other, 0.5), "{one:?} and {other:?}");
        }
    };
    together(&hand, 1);
    assert!(!hand.escape(b), "Esc takes no whole point");
    let (stood, _) = hand.shown(b)[0];
    let grip = plus(stood, [5.0, 0.0]);
    assert_eq!(
        hand.press(b, grip, plus(grip, [2.0, 0.0]), Mods::PRIMARY),
        None,
        "a click on it"
    );
    let outside = plus(stood, [7.0, 0.0]);
    let set = hand
        .press(b, outside, outside, Mods::PRIMARY)
        .expect("a point");
    assert_eq!(set.settings.get("letter"), None, "a press off it sets one");
    let to = plus(stood, [60.0, 30.0]);
    let told = {
        let view = hand.files.view(b);
        view.told(view.page_point(to).expect("a page"))
    };
    assert_eq!(
        hand.free(b, grip, to),
        Some(json!("a")),
        "a drag moves the point it took"
    );
    assert!(near(
        hand.files.bench.session.points_shown(b)[0].at,
        told,
        1e-6
    ));
    together(&hand, 1);

    // An arrow: the point goes by the step, the other file with it.
    let (stood, _) = hand.shown(b)[0];
    let before = hand.files.bench.session.points_shown(b)[0].at;
    let step = PointerKind::Nudge {
        dx: 1.0,
        dy: 0.0,
        takes: true,
    };
    let Reply::Nudged { at, run: Some(run) } = hand.event(b, step, stood, Mods::NONE) else {
        panic!("an arrow moves the point");
    };
    assert!(near(at, plus(stood, [1.0, 0.0]), 1e-9));
    let pixel = 1.0 / hand.files.view(b).scale();
    hand.files.run(b, &run.id, run.settings);
    let after = hand.files.bench.session.points_shown(b)[0].at;
    assert!(
        near(after, plus(before, [pixel, 0.0]), 1e-6),
        "{before:?}, {after:?}"
    );
    together(&hand, 1);

    // B dropped onto A stays where it was.
    let at = hand.files.at(b, [80.0, 80.0]);
    for tab in [b, a] {
        assert_eq!(hand.free(tab, at, at), None);
    }
    together(&hand, 2);
    let shown = hand.shown(a);
    let [(on, _), (from, _)] = shown[..] else {
        panic!("two points: {shown:?}");
    };
    assert_eq!(hand.free(a, from, plus(on, [1.0, 0.0])), Some(json!("b")));
    assert_eq!(hand.shown(a), shown, "B stays");
    together(&hand, 2);
}
