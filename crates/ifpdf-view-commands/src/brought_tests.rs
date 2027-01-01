//! the place an extension's command shows, the frame that blinks round it and the double
//! click that brings it nearer.

use std::time::{Duration, Instant};

use ifpdf_view_extension::Level;
use serde_json::json;

use super::{A4, Bench, Folder, Stub, pdf};
use crate::session::places::passing;
use crate::{Invocation, Overlay, PageRect, Shape, Style, Zoom};

/// A window of 800 × 600 on the first of two A4 pages, its top at the area's, 1 pixel a point.
fn bench(folder: &Folder) -> Bench {
    let stub = Stub::new(A4, false);
    let mut bench = Bench::new(stub.clone(), 2);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&folder.file("two.pdf", &pdf(&[[595, 842], [595, 842]])));
    bench.drain(&stub);
    start(&mut bench, 1, 1.0);
    bench
}

/// The top left corner of `page` at the area's, at `scale`, nothing in the history.
fn start(bench: &mut Bench, page: usize, scale: f64) {
    let w = bench.window;
    bench.session.go_to_page(w, |_, _| page);
    bench.session.set_zoom(w, Zoom::Scale(scale), None);
    super::to_corner(&mut bench.session, w, [false, false]);
    bench
        .session
        .with_view(w, |view| view.history = <_>::default());
}

fn row(at: usize) -> Invocation {
    Invocation {
        id: "acme.show".to_string(),
        settings: json!({ "row": at }),
    }
}

fn place(page: usize, [left, bottom, right, top]: [f64; 4]) -> PageRect {
    PageRect {
        page,
        left,
        bottom,
        right,
        top,
    }
}

type Stop = (usize, f64, [f64; 2]);

fn stop(bench: &Bench) -> Stop {
    let view = bench.view();
    (view.page(), view.scale(), view.origin())
}

#[track_caller]
fn stands(bench: &Bench, at: Stop, what: &str) {
    let here = stop(bench);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let same = here.0 == at.0
        && near(here.1, at.1)
        && near(here.2[0], at.2[0])
        && near(here.2[1], at.2[1]);
    assert!(same, "{what}: {here:?}, not {at:?}");
}

/// The bounds of `place` in the area: left, top, right, bottom.
fn in_area(bench: &Bench, place: PageRect) -> [f64; 4] {
    let view = bench.view();
    let at = |x, y| view.area_point([x, 842.0 - y]).expect("a page");
    let ([x0, y0], [x1, y1]) = (at(place.left, place.top), at(place.right, place.bottom));
    [x0, y0, x1, y1]
}





#[test]
fn a_place_is_shown_by_as_little_as_shows_it() {
    let folder = Folder::new("brought-moves");
    let mut bench = bench(&folder);
    let w = bench.window;
    // The stub has no boxes of page 2, so the way to another page is from it.
    for (what, page, scale, rect, zoom) in [
        ("whole", 1, 1.0, [100.0, 600.0, 200.0, 700.0], 0),
        ("past the edge", 1, 1.0, [100.0, 40.0, 200.0, 90.0], 0),
        ("small", 1, 1.0, [300.0, 500.0, 304.0, 504.0], 0),
        ("small past the edge", 1, 1.0, [300.0, 40.0, 304.0, 44.0], 0),
        ("small, another page", 2, 1.0, [300.0, 40.0, 304.0, 44.0], 0),
        ("larger", 1, 4.0, [50.0, 300.0, 550.0, 800.0], -1),
        ("another page", 2, 1.0, [100.0, 40.0, 200.0, 90.0], 0),
    ] {
        let place = place(1, rect);
        // Where Messages brings it.
        start(&mut bench, page, scale);
        bench.session.go_to_page(w, |_, _| 1);
        bench.session.bring_place(w, place);
        let there = stop(&bench);

        start(&mut bench, page, scale);
        let from = stop(&bench);
        bench.session.show_place(w, None, place, row(1));
        stands(&bench, there, what);
        let by = (bench.view().scale() - from.1).partial_cmp(&0.0);
        assert_eq!(by, Some(zoom.cmp(&0)), "{what}: the zoom");
        let [x0, y0, x1, y1] = in_area(&bench, place);
        assert!(
            x0 >= 0.0 && y0 >= 0.0 && x1 <= 800.0 && y1 <= 600.0,
            "{what}: whole in the window: {:?}",
            [x0, y0, x1, y1]
        );
        if ["whole", "small"].contains(&what) {
            stands(&bench, from, what);
            // A step, had there been one, would go to the place before this move.
            bench.session.pan(w, 0.0, -50.0);
        } else {
            assert_ne!(there, from, "{what}: moved");
        }
        bench.run("view.place.previous", json!({}));
        stands(&bench, from, &format!("{what}: back"));
        bench.run("view.place.previous", json!({}));
        stands(&bench, from, &format!("{what}: one step"));
    }
}

/// Point 3: the second press on the row whose command showed a place brings it to the middle, half
/// the area large, a step of its own, though made at once; on another row, or once the place is
/// taken away, it is a press as any other.
#[test]
fn a_second_press_brings_the_place_nearer() {
    let folder = Folder::new("brought-nearer");
    let mut bench = bench(&folder);
    let w = bench.window;
    let place = place(1, [100.0, 40.0, 200.0, 90.0]);
    let from = stop(&bench);
    assert!(!bench.session.bring_nearer(w, &row(1)), "nothing shown yet");
    bench.session.show_place(w, None, place, row(1));
    let shown = stop(&bench);
    assert!(!bench.session.bring_nearer(w, &row(2)), "another row");
    stands(&bench, shown, "another row");

    assert!(bench.session.bring_nearer(w, &row(1)));
    let [x0, y0, x1, y1] = in_area(&bench, place);
    let middle = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    assert!((middle[0] - 400.0).abs() < 1e-6 && (middle[1] - 300.0).abs() < 1e-6);
    let part = ((x1 - x0) / 800.0).max((y1 - y0) / 600.0);
    assert!((part - 0.5).abs() < 1e-6, "{part} of the area");
    bench.run("view.place.previous", json!({}));
    stands(&bench, shown, "back: where the click showed it");
    bench.run("view.place.previous", json!({}));
    stands(&bench, from, "back again: before the click");

    bench.session.show_place(w, None, place, row(1));
    bench.session.forget_brought(w);
    assert!(!bench.session.bring_nearer(w, &row(1)), "taken away");
}

/// The window at Fit on `page`, its place `near` brought nearer by the zoom button.
fn nearer(bench: &mut Bench, near: PageRect) {
    let w = bench.window;
    start(bench, near.page, 1.0);
    bench.session.set_zoom(w, Zoom::Fit, None);
    bench.session.zoom_place(w, near);
    assert!(bench.session.zoomed_in(w) && bench.view().zoom() != Zoom::Fit);
}

/// what keeps the way back of the zoom button, where the next press gives the
/// first zoom, and what ends it, where the next press zooms in. Defects: the zoom before lost on the
/// way; an old one returned later.
#[test]
fn the_way_back_of_the_zoom_button() {
    type Act = fn(&mut Bench, &Folder);
    fn made(bench: &mut Bench, folder: &Folder) {
        let path = folder.file("two.pdf", &pdf(&[[595, 842], [595, 842]]));
        let of = ifpdf_view_document::MadeOf {
            id: "drawing".to_string(),
            format: "Drawing".to_string(),
            bytes: 1,
            hash: [7; 32],
            hash_time: Duration::ZERO,
            time: Duration::ZERO,
            lines: false,
        };
        let bytes = std::fs::read(&path).expect("the file");
        let document = ifpdf_view_document::Document::open_made(bytes, of).expect("a PDF");
        let w = bench.window;
        let view = bench.session.views.get_mut(&w).expect("a view");
        view.opening_generation += 1;
        let generation = view.opening_generation;
        let anew = view.document.is_some() && view.zoomed_in.is_some();
        if anew {
            bench.session.remaking.insert(
                w,
                crate::session::Remaking {
                    generation,
                    answer: None,
                    again: crate::guest::Again::default(),
                },
            );
        }
        let opened = Box::new(super::Opened {
            document,
            ..*super::opened(&path, "two")
        });
        assert!(bench.session.apply_opening(w, generation, Ok(opened)));
    }

    let folder = Folder::new("brought-way-back");
    let near = place(1, [100.0, 600.0, 200.0, 650.0]);
    let acts: [(&str, bool, Act); 15] = [
        ("nothing", true, |_, _| {}),
        ("a click on a row", true, |b, _| {
            let other = place(1, [300.0, 40.0, 400.0, 90.0]);
            b.session.show_place(b.window, None, other, row(2));
        }),
        ("on one of another page", true, |b, _| {
            let other = place(2, [300.0, 40.0, 400.0, 90.0]);
            b.session.show_place(b.window, None, other, row(2));
            assert_eq!(b.view().page(), 2);
        }),
        ("on one of a place larger than the window", true, |b, _| {
            let (other, was) = (place(1, [50.0, 300.0, 550.0, 800.0]), b.view().scale());
            b.session.show_place(b.window, None, other, row(2));
            assert!(b.view().scale() < was, "farther");
        }),
        ("a double click on another row", true, |b, _| {
            let other = place(1, [300.0, 40.0, 320.0, 50.0]);
            b.session.show_place(b.window, None, other, row(2));
            assert!(b.session.bring_nearer(b.window, &row(2)));
        }),
        ("a turned page", true, |b, _| {
            b.run("view.turn.clockwise", json!({}));
        }),
        ("another size of the window", true, |b, _| {
            b.session.set_area(b.window, 700.0, 500.0, 1.0);
        }),
        ("a reload", true, |b, folder| {
            let mut version = pdf(&[[595, 842], [595, 842]]);
            version.extend_from_slice(b"% another version\n");
            folder.file("two.pdf", &version);
            let was = b.view().document();
            b.run("file.reload", json!({}));
            b.session.settle(&b.jobs);
            assert_ne!(b.view().document(), was);
        }),
        ("the wheel", false, |b, _| b.session.zoom_by(b.window, 0.5)),
        ("the field", false, |b, _| {
            b.run("view.zoom.set", json!({ "scale": 1.5 }));
        }),
        ("Fit", false, |b, _| {
            b.run("view.zoom.fit", json!({}));
        }),
        ("Back", false, |b, _| {
            b.run("view.place.previous", json!({}));
        }),
        ("another page by hand", false, |b, _| {
            b.run("view.page.next", json!({}));
            assert_eq!(b.view().page(), 2);
        }),
        ("another document", false, |b, folder| {
            b.open(&folder.file("other.pdf", &pdf(&[[595, 842], [595, 842]])));
            b.session.settle(&b.jobs);
        }),
        ("the file made anew", true, |b, folder| made(b, folder)),
    ];
    for (what, keeps, act) in acts {
        let mut bench = bench(&folder);
        let w = bench.window;
        if what == "the file made anew" {
            made(&mut bench, &folder);
        }
        nearer(&mut bench, near);
        act(&mut bench, &folder);
        assert_eq!(bench.session.zoomed_in(w), keeps, "{what}");
        bench.session.zoom_place(w, near);
        assert_eq!(
            bench.view().zoom() == Zoom::Fit,
            keeps,
            "{what}: the next press"
        );
        if !keeps {
            let [x0, y0, x1, y1] = in_area(&bench, near);
            let part = ((x1 - x0) / 800.0).max((y1 - y0) / 600.0);
            assert!((part - 0.5).abs() < 1e-6, "{what}: {part} of the area");
        }
    }

    // It begins at a double click too, and not where nothing gets larger.
    let mut bench = bench(&folder);
    let w = bench.window;
    bench.session.set_zoom(w, Zoom::Fit, None);
    bench.session.show_place(w, None, near, row(1));
    assert!(!bench.session.zoomed_in(w), "a click");
    assert!(bench.session.bring_nearer(w, &row(1)));
    assert!(bench.session.zoomed_in(w), "a double click");
    bench.session.zoom_place(w, near);
    assert_eq!(bench.view().zoom(), Zoom::Fit);
    let small = place(1, [300.0, 500.0, 300.01, 500.01]);
    for (what, scale, near) in [("larger than half", 5.0, near), ("the limit", 1e9, small)] {
        start(&mut bench, 1, scale);
        let scale = bench.view().scale();
        bench.session.zoom_place(w, near);
        assert!(!bench.session.zoomed_in(w), "{what}");
        assert!((bench.view().scale() - scale).abs() < 1e-9, "{what}");
        let [x0, y0, x1, y1] = in_area(&bench, near);
        let middle = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
        assert!(
            (middle[0] - 400.0).abs() < 1.0 && (middle[1] - 300.0).abs() < 1.0,
            "{what}: {middle:?}"
        );
    }
}

/// Point 1: while a document waits, nothing is shown and nothing blinks.
#[test]
fn a_waiting_document_shows_no_place() {
    let folder = Folder::new("brought-waits");
    let mut bench = bench(&folder);
    let w = bench.window;
    bench.session.set_reduced_motion(|| false);
    let from = stop(&bench);
    let waits = Some(Instant::now());
    bench
        .session
        .with_view(w, |view| view.prepare.waits = waits);
    let there = place(2, [100.0, 40.0, 200.0, 90.0]);
    bench.session.show_place(w, None, there, row(1));
    stands(&bench, from, "waiting");
    assert_eq!(bench.message(), Some("view.preparing"));
    assert!(!framed(&bench));
}

/// Whether the frame round the place shown is drawn: a look at the window's overlay.
fn framed(bench: &Bench) -> bool {
    let mut overlay = Overlay::default();
    bench.session.brought_overlay(bench.window, &mut overlay);
    let bold = |mark: &crate::Mark| {
        matches!(mark.shape, Shape::Frame { strong: true, .. })
            && mark.style == Style::Sign(Level::Warning)
    };
    assert!(overlay.marks.len() <= 1 && overlay.marks.iter().all(bold));
    !overlay.marks.is_empty()
}

/// Point 2: three times lit, then gone; still as long where motion is reduced; after the last step
/// nothing wakes the window. A click, another page, another tool and another document take the frame
/// away with its wakes. In a session told nothing of motion there is none.
#[test]
fn the_frame_round_a_place_blinks_and_goes() {
    let ms = Duration::from_millis;
    // The steps of Messages' bold frame up to the end of its third lit one.
    for since in (0..1550).step_by(10).chain([349, 350, 1549]) {
        assert_eq!(
            passing(ms(since), true),
            super::super::places::step(ms(since))
        );
        assert_eq!(passing(ms(since), false), (true, Some(ms(1550))));
    }
    for since in [1550, 1551, 1800, 60_000] {
        for blinks in [false, true] {
            assert_eq!(passing(ms(since), blinks), (false, None), "{since}");
        }
    }

    let folder = Folder::new("brought-blinks");
    let mut bench = bench(&folder);
    let w = bench.window;
    let place = place(1, [100.0, 600.0, 200.0, 700.0]);
    // A click set `since` back in time; when it was.
    let click = |bench: &mut Bench, since: u64| {
        bench.session.show_place(w, None, place, row(1));
        let clicked = Instant::now().checked_sub(ms(since)).expect("a time");
        let view = bench.session.views.get_mut(&w).unwrap();
        view.brought.as_mut().expect("shown").clicked_at(clicked);
        clicked
    };
    let wake = |bench: &Bench| bench.session.brought_wake();
    click(&mut bench, 0);
    assert_eq!(
        (framed(&bench), wake(&bench)),
        (false, None),
        "told nothing"
    );

    for (reduced, steps) in [
        (
            false,
            &[
                (0, true, Some(350)),
                (400, false, Some(600)),
                (1300, true, Some(1550)),
                (1600, false, None),
            ][..],
        ),
        (
            true,
            &[
                (0, true, Some(1550)),
                (400, true, Some(1550)),
                (1600, false, None),
            ],
        ),
    ] {
        bench.session.set_reduced_motion(move || reduced);
        for &(since, lit, next) in steps {
            let clicked = click(&mut bench, since);
            assert_eq!(framed(&bench), lit, "at {since}, reduced {reduced}");
            let next = next.map(|next| clicked + ms(next));
            assert_eq!(wake(&bench), next, "at {since}, reduced {reduced}");
        }
    }

    let other = folder.file("other.pdf", &pdf(&[[595, 842]]));
    type Ends<'a> = (&'a str, &'a dyn Fn(&mut Bench));
    let ends: [Ends; 4] = [
        ("a click", &|bench| bench.session.forget_brought(w)),
        ("another page and back", &|bench| {
            bench.session.go_to_page(w, |_, _| 2);
            bench.session.go_to_page(w, |_, _| 1);
        }),
        ("another tool", &|bench| {
            bench.session.take_tool(w, "acme.tool", true);
        }),
        ("another document", &|bench| {
            bench.open(&other);
            bench.poll_until(|session| session.view(w).is_some_and(|view| view.pages() == 1));
        }),
    ];
    for (what, end) in ends {
        click(&mut bench, 0);
        assert!(framed(&bench) && wake(&bench).is_some(), "before {what}");
        end(&mut bench);
        assert_eq!((framed(&bench), wake(&bench)), (false, None), "{what}");
    }
}
