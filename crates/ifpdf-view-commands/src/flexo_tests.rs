//! Simulate Flexo: `testing::flexo_pdf()` through the engine, and the
//! way of the numbers and the samples through the stub of `session_tests.rs`, whose plates hold
//! every sample.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use ifpdf_view_document::testing::{
    ACV_UNTOUCHED, BREAKS_SIDE, FLEXO_ROWS, acv_file, flexo_pdf, flexo_square, layers_pdf,
    made_csv, mm,
};
use ifpdf_view_drawing::{EngineRender, ViewImage};
use ifpdf_view_qc::{dot, percent};
use serde_json::json;

use super::breaks::{gated, over_mm, settle};
use super::inks::{opened, points};
use super::layers::on_layer;
use super::over::{mark_by, pick, shown, state};
use super::{Bench, Folder, Kind, Stub, asked_ks, bench_in_flight};
use crate::inks::DisplayColor;
use crate::panels::lines;
use crate::{BREAK, DrawState, FLEXO, HAND, METER, NAVIGATOR, ToolView};

/// The color at the center of square `index` of row `row` of `flexo_pdf`.
fn center(image: &ViewImage, row: usize, index: usize) -> [u8; 3] {
    let [left, top, right, bottom] = flexo_square(row, index);
    let (x, y) = ((left + right) / 2.0, (top + bottom) / 2.0);
    over_mm(image, [x, y, x, y])[0]
}

/// The row of the tones under the two of Magenta.
const TONES: usize = FLEXO_ROWS.len();

/// The status line's part of the tool.
fn says(of: &str) -> (Option<&'static str>, Option<String>) {
    (Some(FLEXO), Some(format!("Simulate Flexo: {of}")))
}

/// What it says at a minimum dot, its tenths, printed at 5 %.
fn prints_at_5(tenths: u32) -> String {
    let dot = f64::from(tenths) / 10.0;
    format!("numbers, minimum dot {dot} %, prints at 5 %")
}

/// The pop-up's lines of the Ink Meter's marks.
fn popup(bench: &Bench) -> Vec<String> {
    let of = ToolView::new(&bench.session, bench.window);
    let inkspector = bench.registrar.make_tool(METER).expect("the Inkspector");
    let rows = inkspector.popup(&of).expect("a pop-up").rows;
    lines(bench.registrar.text_tables(), &rows)
        .iter()
        .map(|line| line.trim().to_string())
        .collect()
}

/// The values that stand in the pop-up for `name`.
fn values(popup: &[String], name: &str) -> String {
    let mut lines = popup.iter().skip_while(|line| *line != name).skip(1);
    let values = lines.next().and_then(|line| line.strip_prefix("| "));
    values.expect("values").to_string()
}

/// The Ink Meter over the page of [`the_print_of_a_page`], at 2 / 5 / 50 %: a point's values in
/// the file and on the print, by a curve per ink each by its own; of five points the last four; an
/// area's are the file's alone.
fn the_meter_reads_both(bench: &mut Bench, folder: &Folder) {
    bench.run("tool.pick", json!({ "id": METER }));
    let hold = |bench: &mut Bench, index: usize, add: bool| {
        let [left, top, right, bottom] = flexo_square(TONES, index);
        let (x, y) = (
            mm((left + right) / 2.0),
            mm(BREAKS_SIDE - (top + bottom) / 2.0),
        );
        bench.run(
            "meter.point",
            json!({ "page": 1, "x": x, "y": y, "add": add }),
        );
        settle(bench);
    };
    // Hidden, Magenta is read on the print as the others are.
    bench.run("ink.visible", json!({ "ink": "Magenta", "on": false }));
    hold(bench, 0, false);

    let tone = [("Cyan", 10, 0), ("Magenta", 80, 106), ("Yellow", 100, 125)];
    let both = |of: [u64; 2]| of.map(|sum| percent(sum, 1)).join(" ");
    let rows = popup(bench);
    assert_eq!(rows[2], "| File Print", "{rows:?}");
    let mut total = [0, 0];
    for (ink, file, print) in tone {
        let of = [file, print].map(|tenths| u64::from(dot(tenths)));
        assert_eq!(values(&rows, &format!("# {ink}")), both(of), "{ink}");
        total = [total[0] + of[0], total[1] + of[1]];
    }
    assert_eq!(values(&rows, "Total, %"), both(total));
    // The first point by an `.acv` whose curves are untouched but Yellow's, a straight line from 0,
    // 0 to 240, 255: Yellow's sample 25 lets 255 * (255 - 230 * 255 / 240) / 255 of 255
    // through, 4.33 %, which is the sample 11; Magenta's stays.
    let own = [
        ACV_UNTOUCHED,
        ACV_UNTOUCHED,
        ACV_UNTOUCHED,
        &[[0, 0], [240, 255]],
    ];
    let acv = folder.file("yellow.acv", &acv_file(4, &own));
    bench.run("flexo.curve", json!({ "path": acv }));
    settle(bench);
    let rows = popup(bench);
    for (ink, of) in [("Magenta", [20, 20]), ("Yellow", [25, 11])] {
        assert_eq!(values(&rows, &format!("# {ink}")), both(of), "{ink}");
    }
    bench.run("flexo.way", json!({ "way": "numbers" }));
    settle(bench);
    bench.run("ink.all", json!({}));

    (1..5).for_each(|index| hold(bench, index, true));
    let rows = popup(bench);
    let pairs = ["File Print"; 4].join(" ");
    assert_eq!(
        [&rows[2], &rows[5]],
        ["| 2  3  4  5", &format!("| {pairs}")]
    );
    // "Die cut" at 1 %, the fourth of them the third shown, is not printed, nor is it lost.
    let die = values(&rows, "# Die cut");
    assert_eq!(die, "(0.0) (0.0) (0.0) (0.0) (0.8) (0.8) (0.0) (0.0)");

    let [left, top, right, bottom] = flexo_square(TONES, 0).map(|at| f64::from(mm(at)));
    let side = f64::from(mm(BREAKS_SIDE));
    let rect = json!({
        "page": 1, "left": left, "bottom": side - bottom, "right": right, "top": side - top,
    });
    bench.run("meter.area", rect);
    settle(bench);
    let rows = popup(bench);
    assert_eq!(
        rows.last().map(String::as_str),
        Some("In the file, not on the print")
    );
    bench.run("meter.clear", json!({}));
    bench.run("tool.pick", json!({ "id": HAND }));
}

/// the page through the file, the engine, the kinds, the covering and the composite. The
/// tints of the file row come out as those of the result row in the file; each ink is lost by
/// itself; a Technical ink stays; a light ink under an Opaque one prints before it is covered; a
/// color tried is the one OK gives; off, the picture as before.
#[test]
fn the_print_of_a_page() {
    let folder = Folder::new("134-t-f2");
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    bench.run("view.smoothing.set", json!({ "mode": "2x2" }));
    points(&mut bench);
    let w = bench.window;
    bench.session.set_area(w, 400.0, 400.0, 1.0);
    bench.open(&folder.file("flexo.pdf", &flexo_pdf()));
    settle(&mut bench);
    let go = |bench: &mut Bench, id: &str, settings| {
        bench.run(id, settings);
        settle(bench);
        shown(bench)
    };
    let kind = |ink: &str, kind: &str| json!({ "ink": ink, "kind": kind });
    go(&mut bench, "ink.kind", kind("Die cut", "technical"));
    let before = go(&mut bench, "ink.kind", kind("W", "opaque"));
    assert_eq!(before.k(), 2, "smoothed 2 × 2");
    let alone = |ink: &str| json!({ "ink": ink });
    let die = center(&go(&mut bench, "ink.alone", alone("Die cut")), TONES, 3);
    assert_ne!(die, [255; 3], "it is seen");

    // Magenta alone in black: a pixel is 255 less its sample.
    go(&mut bench, "ink.alone", alone("Magenta"));
    let film = go(&mut bench, "ink.black", json!({ "on": true }));
    let printed = go(&mut bench, "check.pick", pick(FLEXO, true));
    assert_eq!(printed.k(), 1, "unsmoothed");
    for (index, tint) in FLEXO_ROWS[0].into_iter().enumerate() {
        let [out, want] = [(&printed, 0), (&film, 1)].map(|(of, row)| center(of, row, index)[0]);
        assert!(out.abs_diff(want) <= 1, "{tint}: {out} for {want}");
    }



    let csv = folder.file("press.csv", &made_csv());
    go(&mut bench, "flexo.curve", json!({ "path": csv }));
    let curved = go(&mut bench, "check.dot", json!({ "percent": 3 }));
    let prints = [0, 0, 0, 80, 120, 200, 420, 700, 900];
    for (index, tenths) in prints.into_iter().enumerate() {
        let (out, want) = (center(&curved, 0, index)[0], 255 - dot(tenths));
        assert!(out.abs_diff(want) <= 1, "{index}: {out} for {want}");
    }
    bench.run("tool.pick", json!({ "id": METER }));
    let [left, top, right, bottom] = flexo_square(TONES, 0);
    let (x, y) = (
        mm((left + right) / 2.0),
        mm(BREAKS_SIDE - (top + bottom) / 2.0),
    );
    bench.run("meter.point", json!({ "page": 1, "x": x, "y": y }));
    settle(&mut bench);
    let both = [80, 168].map(|tenths| percent(u64::from(dot(tenths)), 1));
    assert_eq!(values(&popup(&bench), "# Magenta"), both.join(" "));
    bench.run("meter.clear", json!({}));
    bench.run("tool.pick", json!({ "id": HAND }));
    go(&mut bench, "flexo.way", json!({ "way": "numbers" }));

    let lone = center(&go(&mut bench, "ink.alone", alone("Die cut")), TONES, 3);
    go(&mut bench, "ink.black", json!({ "on": false }));
    assert_eq!(center(&shown(&bench), TONES, 3), die, "{lone:?}");

    let all = go(&mut bench, "ink.all", json!({}));
    let [tone, beside] = [0, 1].map(|index| center(&all, TONES, index));
    assert_eq!(tone, beside, "the Cyan of 1 % is gone");
    assert_ne!(center(&before, TONES, 0), center(&before, TONES, 1));
    assert_eq!(center(&all, TONES, 2), [255; 3], "the spot of 1 %");
    assert_eq!(state(&bench, w), says(&prints_at_5(20)));
    the_meter_reads_both(&mut bench, &folder);

    // From 3 % up the print is the file: the Magenta of 4 % under "W" too.
    go(&mut bench, "check.dot", json!({ "percent": 3 }));
    let same = go(&mut bench, "flexo.prints", json!({ "percent": 3 }));
    assert_eq!(center(&same, TONES, 4), center(&before, TONES, 4));

    go(&mut bench, "check.dot", json!({ "percent": 2 }));
    let back = go(&mut bench, "flexo.prints", json!({ "percent": 5 }));
    assert!(*back == *all, "the former numbers");

    // Another color tried is drawn over the fold's planes, printed; OK composes them again.
    let green = [0, 128, 0];
    bench.session.trial_start(w, "Magenta");
    bench.session.trial_color(w, DisplayColor::Rgb(green));
    settle(&mut bench);
    let tried = shown(&bench);
    let magenta = json!({ "ink": "Magenta", "r": 0, "g": 128, "b": 0 });
    bench.run("ink.color.rgb", magenta);
    bench.session.trial_end(w);
    settle(&mut bench);
    assert!(*tried != *all && *shown(&bench) == *tried, "what OK gives");
    go(&mut bench, "ink.color.reset", alone("Magenta"));

    let after = go(&mut bench, "check.pick", pick(FLEXO, false));
    assert!(*after == *before && after.k() == 2, "off: as before");
}

/// Polls until a composite job of the view's own tiles runs, its calls held; the ground's jobs
/// and the plates go on.
fn job_held(bench: &mut Bench, stub: &Stub) {
    let ppi = bench.view().ppi();
    let mut start = crate::hang_tests::start();
    loop {
        bench.session.poll(&bench.jobs);
        (0..stub.calls()).for_each(|index| stub.open(index));
        let calls = stub.composed.lock().unwrap();
        if (calls.iter()).any(|call| call.key.ppi == ppi && !*call.gate.0.lock().unwrap()) {
            return;
        }
        for call in calls.iter() {
            *call.gate.0.lock().unwrap() = true;
            call.gate.1.notify_all();
        }
        drop(calls);
        start.polled(&bench.session, "a composite job starts");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Opens the gates until a job wakes the loop past the wakes `seen`, then polls once; the wakes
/// seen by that poll.
pub(super) fn at_a_wake(bench: &mut Bench, stub: &Stub, seen: usize) -> usize {
    let start = crate::hang_tests::start();
    loop {
        stub.open_all();
        let woken = bench.woken.load(Ordering::SeqCst);
        if woken != seen {
            bench.session.poll(&bench.jobs);
            return woken;
        }
        start.check("the job ends");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The minimum dot set to its tenths.
fn set_dot(bench: &mut Bench, tenths: u32) {
    let percent = f64::from(tenths) / 10.0;
    bench.run("check.dot", json!({ "percent": percent }));
}

/// the tool asks one pass of k 1, and no plates for a new number, a minimum dot of 0 or
/// Highlight Break in its place.
#[test]
fn the_print_reads_k_1_alone() {
    let folder = Folder::new("134-t-f3");
    let stub = gated();
    let mut bench = opened(&stub, &folder);
    points(&mut bench);
    bench.session.tile_cache().trim();
    let calls = stub.calls();
    mark_by(&mut bench, &stub, FLEXO, true);
    let asked = asked_ks(&stub, calls);
    assert!(
        !asked.is_empty() && asked.iter().all(|k| *k == 1),
        "{asked:?}"
    );
    bench.session.tile_cache().trim();
    let calls = stub.calls();
    let first = shown(&bench);
    mark_by(&mut bench, &stub, BREAK, true);
    mark_by(&mut bench, &stub, FLEXO, true);
    assert!(*shown(&bench) == *first, "back from Highlight Break");
    for (tenths, part) in [(30, prints_at_5(30)), (0, "no minimum dot".to_string())] {
        set_dot(&mut bench, tenths);
        bench.drain(&stub);
        assert_eq!(state(&bench, bench.window), says(&part));
    }
    set_dot(&mut bench, 20);
    bench.drain(&stub);
    assert!(*shown(&bench) == *first, "back from 0");
    assert_eq!(asked_ks(&stub, calls), [] as [u8; 0], "no plates call");
}

/// while a mark is dragged over a zoomed view, whose picture takes several jobs,
/// a picture is finished at its number, then the newest is taken; the numbers between are never
/// composed; the status line names the number of the picture shown. Stop Drawing leaves none.
#[test]
fn the_numbers_wait_for_the_picture() {
    let folder = Folder::new("134-t-f3-wait");
    let stub = gated();
    let mut bench = opened(&stub, &folder);
    bench.session.set_rough(false);
    points(&mut bench);
    let w = bench.window;
    bench.session.set_area(w, 1600.0, 1200.0, 1.0);
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    let ppi = bench.view().ppi();
    stub.composites_gated.store(true, Ordering::SeqCst);
    let from = stub.composites();
    // The calls whose gates were opened: those of a finished job.
    let made = |stub: &Stub| {
        let calls = stub.composed_keys(from).into_iter();
        calls.filter(|(key, open)| key.ppi == ppi && *open).count()
    };
    bench.run("check.pick", pick(FLEXO, true));
    job_held(&mut bench, &stub);
    let cells = bench.view().held.as_ref().expect("held").tiles.len();
    assert!(cells > 32, "more than a job takes: {cells}");
    let (mut newest, mut wanted) = (20, 20);
    let mut seen: Vec<(u32, Arc<ViewImage>)> = Vec::new();
    while seen.len() < 2 {
        job_held(&mut bench, &stub);
        newest += 1;
        assert!(newest < 40, "a picture comes while the hand moves");
        set_dot(&mut bench, newest);
        bench.session.poll(&bench.jobs);
        let part = match seen.last() {
            None => "not shown yet".to_string(),
            Some((tenths, _)) => prints_at_5(*tenths),
        };
        assert_eq!(state(&bench, w), says(&part), "at {newest}");
        assert_eq!(bench.session.minimum_dot(), newest);
        let was = shown(&bench);
        let woken = bench.woken.load(Ordering::SeqCst);
        at_a_wake(&mut bench, &stub, woken);
        if !Arc::ptr_eq(&was, &shown(&bench)) {
            assert_eq!(state(&bench, w), says(&prints_at_5(wanted)));
            seen.push((wanted, shown(&bench)));
            assert_eq!(made(&stub), seen.len() * cells, "no other number is made");
            wanted = newest;
        }
    }
    job_held(&mut bench, &stub);
    set_dot(&mut bench, newest + 1);
    bench.run("view.draw.stop", json!({}));
    bench.drain(&stub);
    assert_eq!(*bench.view().state(), DrawState::Stopped, "nothing draws");
    let (last, image) = seen.last().expect("the second");
    assert!(Arc::ptr_eq(&shown(&bench), image), "the picture stays");
    assert_eq!(state(&bench, w), says(&prints_at_5(*last)));
    for (tenths, image) in &seen {
        set_dot(&mut bench, *tenths);
        bench.drain(&stub);
        assert!(*shown(&bench) == **image, "the picture of {tenths}");
    }
}

/// with the page whole and no navigator, whose small picture is a job too, the last
/// number of a drag is drawn with no poll but those the jobs wake. The Ink Meter reads by the
/// picture shown, not by a newer number; a hidden ink waits for no picture and takes the newest
/// number with it.
#[test]
fn the_last_number_comes_by_itself() {
    let folder = Folder::new("134-t-f3-last");
    let stub = gated();
    let mut bench = opened(&stub, &folder);
    points(&mut bench);
    let w = bench.window;
    bench.run("window.section", json!({ "id": NAVIGATOR, "open": false }));
    bench.run("tool.pick", json!({ "id": METER }));
    let point = json!({ "page": 1, "x": 100.0, "y": 100.0 });
    bench.run("meter.point", point);
    bench.drain(&stub);
    stub.composites_gated.store(true, Ordering::SeqCst);
    bench.run("check.pick", pick(FLEXO, true));
    job_held(&mut bench, &stub);
    let woken = bench.woken.load(Ordering::SeqCst);
    for tenths in [30, 40, 50] {
        set_dot(&mut bench, tenths);
    }
    assert_eq!(state(&bench, w), says("not shown yet"));
    let total = values(&popup(&bench), "Total, %");
    assert!(total.ends_with(" …") && !total.starts_with('…'), "{total}");
    let mut woken = at_a_wake(&mut bench, &stub, woken);
    while bench.session.busy() {
        woken = at_a_wake(&mut bench, &stub, woken);
    }
    assert_eq!(state(&bench, w), says(&prints_at_5(50)));

    let read = popup(&bench);
    set_dot(&mut bench, 20);
    job_held(&mut bench, &stub);
    assert_eq!(popup(&bench), read, "by the picture shown");
    let dot = |bench: &Bench| {
        let treatment = bench.view().treatment.as_deref().expect("a treatment");
        treatment.print.as_ref().expect("a print").by.dot()
    };
    set_dot(&mut bench, 30);
    bench.session.poll(&bench.jobs);
    assert_eq!(dot(&bench), 20, "the new number waits");
    bench.run("ink.visible", json!({ "ink": "Cyan", "on": false }));
    bench.session.poll(&bench.jobs);
    assert_eq!(dot(&bench), 30, "the inks do not");
    bench.drain(&stub);
    assert_ne!(popup(&bench), read, "the print of 3 %");
}

/// off the drawn cells and over the former layers the status line says that the
/// print is not shown yet.
#[test]
fn not_shown_until_its_picture_is_there() {
    let folder = Folder::new("134-t-f3-shown");
    let stub = gated();
    let mut bench = Bench::new(stub.clone(), 2);
    points(&mut bench);
    let w = bench.window;
    bench.session.set_area(w, 800.0, 600.0, 1.0);
    bench.open(&folder.file("layers.pdf", &layers_pdf()));
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    bench.drain(&stub);
    mark_by(&mut bench, &stub, FLEXO, true);
    assert_eq!(state(&bench, w), says(&prints_at_5(20)));
    let held = |bench: &mut Bench| {
        bench.poll_until(|_| bench_in_flight(&stub));
        assert!(!bench.session.stops(w, Kind::Plates).is_empty());
        assert_eq!(state(bench, w), says("not shown yet"));
    };
    bench.run("view.pan", json!({ "dy": -2500.0 }));
    held(&mut bench);
    bench.drain(&stub);
    assert_eq!(state(&bench, w), says(&prints_at_5(20)), "drawn there");
    on_layer(&mut bench, "layer.visible", "Artwork", Some(false)).unwrap();
    held(&mut bench);
}
