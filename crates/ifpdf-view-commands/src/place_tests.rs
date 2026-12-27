



use serde_json::json;

use super::{A4, Bench, Folder, Stub, pdf, to_corner};
use crate::{Orientation, Zoom};

const AREA: [f64; 2] = [1600.0, 900.0];
/// A wheel's or a trackpad's step of one logical pixel (`viewing.rs`, `WHEEL_ZOOM`).
const STEP: f64 = 1.005;

/// The cases that did not hold, each with its numbers, so that one run names them all.
#[derive(Default)]
struct Off(Vec<String>);

impl Off {
    fn check(&mut self, holds: bool, what: impl FnOnce() -> String) {
        if !holds {
            self.0.push(what());
        }
    }

    fn place(&mut self, is: [f64; 2], should: [f64; 2], what: &str) {
        let near = is.iter().zip(should).all(|(a, b)| (a - b).abs() < 1e-6);
        self.check(near, || {
            format!(
                "{what}: at {:.1}, {:.1}, not {:.1}, {:.1}",
                is[0], is[1], should[0], should[1]
            )
        });
    }

    fn none(self) {
        assert!(self.0.is_empty(), "\n{}\n", self.0.join("\n"));
    }
}

/// Two A4 pages in a window at each display scale, `scene` run on both sides of each axis: the
/// near edges, then the far ones.
fn both_sides(name: &str, scene: impl Fn(&mut Bench, bool, &mut Off)) {
    let mut off = Off::default();
    for display in [1.0, 1.5] {
        for far in [false, true] {
            let folder = Folder::new(name);
            let stub = Stub::new(A4, false);
            let mut bench = Bench::new(stub.clone(), 2);
            let [width, height] = AREA;
            bench.session.set_area(bench.window, width, height, display);
            bench.open(&folder.file("a4.pdf", &pdf(&[[595, 842], [595, 842]])));
            bench.drain(&stub);
            let from = off.0.len();
            scene(&mut bench, far, &mut off);
            let side = if far { "far" } else { "near" };
            for line in &mut off.0[from..] {
                *line = format!("display {display}, {side}: {line}");
            }
        }
    }
    off.none();
}

fn area(bench: &mut Bench, [width, height]: [f64; 2]) {
    let display = bench.view().area().scale;
    bench.session.set_area(bench.window, width, height, display);
}

fn zoom(bench: &mut Bench, scale: f64, at: Option<[f64; 2]>) {
    bench.session.set_zoom(bench.window, Zoom::Scale(scale), at);
}

/// The gray beside the page, across and down, before it and after it.
fn gray(bench: &Bench) -> [[f64; 2]; 2] {
    let view = bench.view();
    let [left, top, right, bottom] = view.shown_stage().expect("a page");
    let (scale, [x, y], area) = (view.scale(), view.origin(), view.area());
    let axis = |low: f64, high: f64, area: f64, origin: f64| {
        [origin + low * scale, area - origin - high * scale].map(|side| side.max(0.0))
    };
    [
        axis(left, right, area.width, x),
        axis(top, bottom, area.height, y),
    ]
}

/// Pans until the page's near or far edges stand `gray` past the area's, across and down.
fn past(bench: &mut Bench, far: bool, gray: [f64; 2]) {
    to_corner(&mut bench.session, bench.window, [far, far]);
    let [dx, dy] = gray.map(|by| if far { -by } else { by });
    bench.session.pan(bench.window, dx, dy);
}

/// Pans as far as the limits let it: the page's near or far edges to the area's middle.
fn edge(bench: &mut Bench, far: bool) {
    let by = if far { -1.0e6 } else { 1.0e6 };
    bench.session.pan(bench.window, by, by);
}

/// Scene 1: a panel opened and closed, and a zoom there and back about one point, give the place
/// back; a pan that moves nothing on the way, by 0 or of a page that fits, changes nothing in it.
#[test]
fn there_and_back_gives_the_place_back() {
    both_sides("125-back", |bench, far, off| {
        for start in ["the edge in the middle", "the corner in the area's"] {
            let stand = |bench: &mut Bench, sides: [f64; 2]| {
                area(bench, sides);
                zoom(bench, 4.0, None);
                if start.starts_with("the edge") {
                    edge(bench, far);
                } else {
                    past(bench, far, [0.0, 0.0]);
                }
                bench.view().origin()
            };
            for (wide, narrow) in [
                ([1860.0, 900.0], [1600.0, 900.0]),
                ([1600.0, 900.0], [1860.0, 900.0]),
                ([1600.0, 900.0], [1600.0, 640.0]),
                ([1600.0, 640.0], [1600.0, 900.0]),
            ] {
                let place = stand(bench, wide);
                area(bench, narrow);
                bench.session.pan(bench.window, 0.0, 0.0);
                area(bench, wide);
                let what = format!("{start}, the area {wide:?} to {narrow:?} and back");
                off.place(bench.view().origin(), place, &what);
            }
            for at in [None, Some([300.0, 200.0]), Some([1500.0, 800.0])] {
                for to in [8.0_f64, 3.0, 1.5, 0.9] {
                    let place = stand(bench, [1860.0, 900.0]);
                    zoom(bench, (4.0 * to).sqrt(), at);
                    zoom(bench, to, at);
                    // At 0.9 the page fits both ways.
                    let by = if to < 1.0 { 40.0 } else { 0.0 };
                    bench.session.pan(bench.window, by, by);
                    zoom(bench, 4.0, at);
                    let what = format!("{start}, scale 4 to {to} and back about {at:?}");
                    off.place(bench.view().origin(), place, &what);
                }
            }
        }
    });
}

/// Scene 2: from the edge in the middle, chosen where the page is 1.25 areas or more, no zoom out
/// by a step moves the page more than 20 px past what the zoom itself does; the steps end at Fit's
/// place.
#[test]
fn a_zoom_out_by_steps_never_jumps() {
    both_sides("125-steps", |bench, far, off| {
        let w = bench.window;
        bench.session.set_zoom(w, Zoom::Fit, None);
        let (fit, place) = (bench.view().scale(), bench.view().origin());
        // 1.25 areas down, then across, then a page much larger than the area.
        for start in [1.337, 3.362, 4.0, 8.0] {
            zoom(bench, start, None);
            edge(bench, far);
            let mut worst = (0.0_f64, start, 0.0);
            while bench.view().scale() > fit {
                let (from, before) = (bench.view().scale(), bench.view().origin());
                zoom(bench, (from / STEP).max(fit), None);
                let (view, middle) = (bench.view(), bench.view().center());
                let by = view.scale() / from;
                for ((is, was), middle) in view.origin().iter().zip(before).zip(middle) {
                    let more = (is - (middle - (middle - was) * by)).abs();
                    if more > worst.0 {
                        worst = (more, from, view.scale());
                    }
                }
            }
            let (more, from, to) = worst;
            off.check(more <= 20.0, || {
                format!("from {start}: the step {from:.4} to {to:.4} moves {more:.1} px more")
            });
            off.place(bench.view().origin(), place, "the steps' end");
        }
    });
}

/// Scene 3: a point past the page's edge chosen at a deep zoom stays in the middle through a zoom
/// out, while the page is far larger than the window.
#[test]
fn a_chosen_point_stays_at_a_deep_zoom() {
    both_sides("125-deep", |bench, far, off| {
        zoom(bench, 8.0, None);
        past(bench, far, [300.0, 200.0]);
        let middle = bench.view().center();
        let chosen = bench.view().page_point(middle).expect("a page");
        zoom(bench, 6.4, None);
        let now = bench.view().area_point(chosen).expect("a page");
        off.place(now, middle, "the chosen point, scale 8 to 6.4");
    });
}

/// Scene 4: a zoom in about a point over the gray beside a page that fits leaves no gray where
/// the page came to be larger than the window: nobody took its edge there.
#[test]
fn a_zoom_in_from_the_gray_leaves_none() {
    both_sides("125-beside", |bench, far, off| {
        let w = bench.window;
        // Beside the page at Fit there is gray across, then down.
        for (sides, axis) in [([1600.0, 900.0], 0), ([900.0, 1600.0], 1)] {
            for by_steps in [false, true] {
                area(bench, sides);
                bench.session.set_zoom(w, Zoom::Fit, None);
                let mut at = [sides[0] / 2.0, sides[1] / 2.0];
                at[axis] = if far { sides[axis] - 60.0 } else { 60.0 };
                while by_steps && bench.view().scale() < 4.0 / STEP {
                    let to = bench.view().scale() * STEP;
                    zoom(bench, to, Some(at));
                }
                zoom(bench, 4.0, Some(at));
                let beside = gray(bench)[axis];
                off.check(beside.iter().all(|side| *side < 1e-6), || {
                    format!(
                        "{sides:?}, by steps {by_steps}: gray {:.1} before, {:.1} after",
                        beside[0], beside[1]
                    )
                });
            }
        }
    });
}

/// A zoom in goes on from the place shown, so that the page point seen under the pointer stays
/// there: from Fit about a point beside the page to scale 4, then to 8, and from the page's corner
/// in the area's in an area made larger since, a zoom made before that or none. From 8 out until
/// the page fits along the axis and in again, the place is the same.
#[test]
fn a_zoom_in_keeps_the_point_seen() {
    both_sides("125-seen", |bench, far, off| {
        let w = bench.window;
        // Beside the page at Fit there is gray across, then down.
        for (sides, axis) in [([1600.0, 900.0], 0), ([900.0, 1600.0], 1)] {
            area(bench, sides);
            bench.session.set_zoom(w, Zoom::Fit, None);
            let mut at = sides.map(|side| side / 2.0);
            at[axis] = if far { sides[axis] - 100.0 } else { 100.0 };
            zoom(bench, 4.0, Some(at));
            let seen = bench.view().page_point(at).expect("a page");
            zoom(bench, 8.0, Some(at));
            let now = bench.view().area_point(seen).expect("a page");
            off.place(now, at, &format!("{sides:?}: the point seen, scale 4 to 8"));
            let place = bench.view().origin();
            // Deeper than Fit; along the axis the page still fits.
            zoom(bench, 1.6, Some(at));
            zoom(bench, 8.0, Some(at));
            let what = format!("{sides:?}: scale 8 to 1.6 and back");
            off.place(bench.view().origin(), place, &what);
        }
        // The page put by a pan, then zoomed about the middle too before the area grows.
        for before in [None, Some(4.4)] {
            area(bench, AREA);
            zoom(bench, 4.0, None);
            past(bench, far, [0.0, 0.0]);
            if let Some(scale) = before {
                zoom(bench, scale, None);
            }
            area(bench, [1860.0, 1100.0]);
            let middle = bench.view().center();
            let seen = bench.view().page_point(middle).expect("a page");
            zoom(bench, 8.0, None);
            let now = bench.view().area_point(seen).expect("a page");
            let what = format!("the point seen in a larger area, zoomed to {before:?} before");
            off.place(now, middle, &what);
        }
    });
}

/// a turn of the wheel from Fit to scale 8 about a point of the page, the hand 2 px
/// aside at every second step, ends with the point that was under the pointer at its start there
/// again, though the page stayed centered while it fitted; the same steps back end at Fit's place.
/// On a page turned by a quarter too, where a mix-up of the axes shows. A pointer moved 10 px, or a
/// first zoom 2 px off the area's middle after a pan, is about the point seen there.
#[test]
fn a_turn_of_the_wheel_keeps_the_point_it_began_at() {
    both_sides("147-turn", |bench, far, off| {
        let w = bench.window;
        let upright = Orientation::default();
        for (name, orientation) in [("upright", upright), ("turned", upright.turned(1))] {
            bench.session.orient(w, |_| orientation);
            bench.session.set_zoom(w, Zoom::Fit, None);
            let (fit, place) = (bench.view().scale(), bench.view().origin());
            let at = if far { [930.0, 640.0] } else { [700.0, 250.0] };
            let aside = |step: usize| {
                let by = if step % 2 == 1 { 2.0 } else { 0.0 };
                Some([at[0] + by, at[1] - by])
            };
            let start = bench.view().page_point(at).expect("a page");
            let mut scales = vec![fit];
            while scales[scales.len() - 1] < 8.0 {
                scales.push((scales[scales.len() - 1] * 1.25).min(8.0));
            }
            for (step, scale) in scales[1..].iter().enumerate() {
                zoom(bench, *scale, aside(step));
            }
            let now = bench.view().area_point(start).expect("a page");
            off.place(now, at, &format!("{name}: the start's point at scale 8"));
            for (step, scale) in scales.iter().rev().skip(1).enumerate() {
                zoom(bench, *scale, aside(step));
            }
            off.place(
                bench.view().origin(),
                place,
                &format!("{name}: back at Fit"),
            );

            zoom(bench, 5.0, Some(at));
            let moved = [at[0] + 10.0, at[1]];
            let seen = bench.view().page_point(moved).expect("a page");
            zoom(bench, 8.0, Some(moved));
            let now = bench.view().area_point(seen).expect("a page");
            off.place(now, moved, &format!("{name}: the pointer moved 10 px"));

            zoom(bench, 4.0, None);
            bench.session.pan(w, -40.0, 30.0);
            let [middle, level] = bench.view().center();
            let beside = [middle + 2.0, level];
            let seen = bench.view().page_point(beside).expect("a page");
            zoom(bench, 8.0, Some(beside));
            let now = bench.view().area_point(seen).expect("a page");
            off.place(
                now,
                beside,
                &format!("{name}: beside the middle after a pan"),
            );
        }
    });
}

/// The kept place on a page upright, turned, mirrored and both: a zoom there and back gives it
/// back, and a zoom about a second point keeps the page point seen there.
#[test]
fn a_turned_page_keeps_its_place() {
    both_sides("125-turned", |bench, far, off| {
        let (upright, turned) = (Orientation::default(), Orientation::default().turned(1));
        for (name, orientation) in [
            ("upright", upright),
            ("turned", turned),
            ("mirrored", upright.mirror()),
            ("turned and mirrored", turned.mirror()),
        ] {
            bench.session.orient(bench.window, |_| orientation);
            zoom(bench, 4.0, None);
            edge(bench, far);
            let place = bench.view().origin();
            let first = Some([300.0, 200.0]);
            for at in [None, first] {
                zoom(bench, 0.9, at);
                zoom(bench, 4.0, at);
                let what = format!("{name}: scale 4 to 0.9 and back about {at:?}");
                off.place(bench.view().origin(), place, &what);
            }
            zoom(bench, 0.9, first);
            let second = [850.0, 500.0];
            let seen = bench.view().page_point(second).expect("a page");
            zoom(bench, 6.0, Some(second));
            let now = bench.view().area_point(seen).expect("a page");
            off.place(now, second, &format!("{name}: the second point"));
        }
    });
}

/// A command that puts a place in the middle chooses it as a pan does, its gray included; a turn and
/// a mirror carry the kept place: a zoom to a rectangle about the page's corner, a zoom out until
/// the page fits, turned or mirrored there, and back.
#[test]
fn a_place_put_in_the_middle_turns_with_the_page() {
    both_sides("125-put", |bench, far, off| {
        let w = bench.window;
        for (name, turn) in [
            ("as it was", None),
            (
                "mirrored",
                Some(Orientation::mirror as fn(Orientation) -> _),
            ),
            ("turned", Some(|as_was: Orientation| as_was.turned(1))),
        ] {
            bench.session.orient(w, |_| Orientation::default());
            zoom(bench, 2.0, None);
            past(bench, far, [0.0, 0.0]);
            let [x, y] = if far { AREA } else { [0.0, 0.0] };
            // A quarter of the area each way: to scale 8.
            let rect = [x - 200.0, y - 112.5, x + 200.0, y + 112.5];
            bench.session.zoom_rect(w, rect);
            let middle = bench.view().center();
            let corner = if far { A4 } else { [0.0, 0.0] };
            let is = |bench: &Bench| bench.view().area_point(corner).expect("a page");
            off.place(is(bench), middle, &format!("{name}: the corner put"));
            zoom(bench, 0.9, None);
            if let Some(turn) = turn {
                bench.session.orient(w, turn);
            }
            zoom(bench, 8.0, None);
            off.place(
                is(bench),
                middle,
                &format!("{name}: the corner, there and back"),
            );
        }
    });
}

/// Scene 5: with Simulate Seamless Print a page change at a fixed zoom shows no gray beside copies
/// that are together larger than the window. An opening comes at Fit, never at a fixed zoom.
#[test]
fn a_repeat_comes_without_gray() {
    both_sides("125-repeat", |bench, back, off| {
        let w = bench.window;
        bench.run("repeat.on", json!({}));
        // Three copies of either page, upright and level: larger than the area across, then down.
        for (scale, axis) in [(0.94, 0), (0.52, 1)] {
            bench.session.go_to_page(w, |_, _| if back { 2 } else { 1 });
            zoom(bench, scale, None);
            bench.session.go_to_page(w, |_, _| if back { 1 } else { 2 });
            let view = bench.view();
            assert_eq!((view.repeats(), view.zoom()), (true, Zoom::Scale(scale)));
            assert!(view.moves()[axis], "the copies are larger than the area");
            let [before, after] = gray(bench)[axis];
            off.check(before.max(after) < 1e-6, || {
                format!("scale {scale}, axis {axis}: gray {before:.1} before, {after:.1} after")
            });
        }
    });
}

/// Pans until the shown point `at` of the page stands in the area's middle.
fn center_on(bench: &mut Bench, at: [f64; 2]) {
    let [x, y] = bench.view().area_point(at).expect("a page");
    let [middle, level] = bench.view().center();
    bench.session.pan(bench.window, middle - x, level - y);
}

/// The settings of `repeat.own` for a frame of page 1, left, top, right and bottom from its top
/// left.
fn own([left, top, right, bottom]: [f64; 4]) -> serde_json::Value {
    let [bottom, top] = [bottom, top].map(|y| A4[1] - y);
    json!({ "rect": { "page": 1, "left": left, "bottom": bottom, "right": right, "top": top } })
}

/// a new frame at a fixed zoom shows no gray where nobody took it, and the frame of
/// before gives the place back.
#[test]
fn a_new_frame_keeps_the_place() {
    both_sides("258-frame", |bench, far, off| {
        let middle = A4.map(|side| side / 2.0);
        let [x, y] = if far {
            A4.map(|side| side - 300.0)
        } else {
            [0.0; 2]
        };
        bench.run("repeat.on", json!({}));
        for scale in [2.0, 1.2] {
            bench.run("repeat.by", json!({ "frame": "media" }));
            zoom(bench, scale, None);
            center_on(bench, middle);
            bench.run("repeat.own", own([x, y, x + 300.0, y + 300.0]));
            if scale > 1.9 {
                let sides = gray(bench);
                off.check(sides.as_flattened().iter().all(|side| *side < 1e-6), || {
                    format!("gray beside the new frame's copies: {sides:.1?}")
                });
            }
            bench.run("repeat.by", json!({ "frame": "media" }));
            let is = bench.view().page_point(bench.view().center());
            off.place(is.expect("a page"), middle, &format!("scale {scale}, back"));
        }
    });
}

/// a side of the own frame dragged and let go shows no gray either.
#[test]
fn a_side_let_go_shows_no_gray() {
    both_sides("258-side", |bench, far, off| {
        let w = bench.window;
        bench.run("repeat.on", json!({}));
        bench.run("repeat.own", own([0.0, 0.0, A4[0], A4[1]]));
        zoom(bench, 2.0, None);
        let (side, by) = if far { (A4[0], -295.0) } else { (0.0, 295.0) };
        center_on(bench, [side, A4[1] / 2.0]);
        let [x, y] = bench.view().center();
        assert!(bench.session.side_press(w, [x, y]), "the side taken");
        bench.session.side_move(w, [x + by * 2.0, y]);
        let run = bench.session.side_release(w).expect("the frame moved");
        bench.run(&run.id, run.settings);
        let frame = bench.view().frame().expect("a frame");
        assert!((frame[2] - frame[0] - 300.0).abs() < 1e-6, "{frame:?}");
        let sides = gray(bench)[0];
        off.check(sides.iter().all(|side| *side < 1e-6), || {
            format!("gray after the drag: {sides:.1?}")
        });
    });
}
