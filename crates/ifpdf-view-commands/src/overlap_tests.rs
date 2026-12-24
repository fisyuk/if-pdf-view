//! Highlight Overprints: `testing::overlaps_pdf()` and
//! `testing::overprints_pdf()` through the engine.

use std::sync::Arc;

use ifpdf_view_document::testing::{
    OVERLAPS_GROUNDS, OVERLAPS_HOLE, OVERLAPS_SPOT, OVERLAPS_SQUARE, OVERPRINTS_PAIR,
    OVERPRINTS_PLACES, overlaps_pdf, overprints_pdf,
};
use ifpdf_view_drawing::EngineRender;
use serde_json::json;

use super::breaks::{RED, over_mm, settle};
use super::inks::points;
use super::over::{pick, shown};
use super::{Bench, Folder};
use crate::OVERLAP;

/// the page through the file, the engine's edges and the composite, the window set to
/// smooth 4 × 4. A joint of two inks that only touch is not marked; an overlap is, from edge to
/// edge; a pair is asked by hiding the others.
#[test]
fn the_overlaps_of_a_page() {
    let folder = Folder::new("150-t-ov2");
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    bench.run("view.smoothing.set", json!({ "mode": "4x4" }));
    points(&mut bench);
    bench.session.set_area(bench.window, 240.0, 200.0, 1.0);
    bench.open(&folder.file("overlaps.pdf", &overlaps_pdf()));
    bench.run("check.pick", pick(OVERLAP, true));
    settle(&mut bench);
    let image = shown(&bench);
    assert!((90..=110).contains(&image.ppi), "{} ppi", image.ppi);

    let [touching, strips, _] = OVERLAPS_GROUNDS;
    let ground = over_mm(&image, touching);
    let square = ground[ground.len() / 2];
    assert_ne!(ground[0], square, "the turned square is drawn");
    let edges = ground.iter().filter(|color| **color == RED).count();
    assert_eq!(edges, 0, "marked where the inks only touch");

    // The middle row of the second ground: the marked runs, each by its first column and the one
    // past its last, against the strip between the square's edge and the hole's.
    let middle = (strips[1] + strips[3]) / 2.0;
    let row = over_mm(&image, [0.0, middle, strips[2], middle]);
    let columns: Vec<usize> = (0..row.len()).filter(|x| row[*x] == RED).collect();
    let runs: Vec<[f64; 2]> = columns
        .chunk_by(|one, next| one + 1 == *next)
        .map(|run| [run[0], run[0] + run.len()].map(|at| at as f64))
        .collect();
    let want = [
        [OVERLAPS_SQUARE[0], OVERLAPS_HOLE[0]],
        [OVERLAPS_HOLE[2], OVERLAPS_SQUARE[2]],
    ];
    let want = want.map(|strip| strip.map(|mm| f64::from(mm) / 25.4 * f64::from(image.ppi)));
    assert_eq!(runs.len(), want.len(), "{columns:?} for {want:?}");
    for ([first, end], [from, to]) in runs.into_iter().zip(want) {
        let covers = first <= from && to <= end;
        assert!(covers, "{first} to {end} over {from} to {to}");
        assert!(end - first <= to - from + 2.0, "{first} to {end} is wide");
    }

    let spot = over_mm(&image, OVERLAPS_SPOT);
    assert!(spot.iter().all(|color| *color == RED), "S over Yellow");
    let hidden = |on: bool| json!({ "ink": "Yellow", "on": on });
    bench.run("ink.visible", hidden(false));
    settle(&mut bench);
    let pair = shown(&bench);
    let marks = pair.rgba.as_chunks::<4>().0.iter();
    let marks = marks.filter(|[r, g, b, _]| [*r, *g, *b] == RED).count();
    assert_eq!(marks, 0, "Cyan and S lie nowhere over each other");
    bench.run("ink.visible", hidden(true));
    settle(&mut bench);
    assert!(*shown(&bench) == *image, "Yellow shown again");
}

/// the numbers through the file, the engine's edges, the plates, the rows and
/// the composite. "Any" alone marks every place of two inks and more as before; a row takes the
/// places of its number; between two places of 2 runs a line of 3, one pixel wide; an ink hidden,
/// every number is one less.
#[test]
fn the_numbers_of_a_page() {
    const BLUE: [u8; 3] = [0, 70, 255];
    const GREEN: [u8; 3] = [0, 150, 0];
    const MAGENTA: [u8; 3] = [230, 0, 200];
    let folder = Folder::new("164-t-n4");
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    bench.run("view.smoothing.set", json!({ "mode": "4x4" }));
    points(&mut bench);
    bench.session.set_area(bench.window, 240.0, 200.0, 1.0);
    bench.open(&folder.file("overprints.pdf", &overprints_pdf()));
    settle(&mut bench);
    let inside =
        |[left, top, right, bottom]: [f32; 4]| [left + 1.0, top + 1.0, right - 1.0, bottom - 1.0];
    // The one color of each place of 4, 3, 2 and 1.
    let places = |bench: &Bench| {
        let image = shown(bench);
        OVERPRINTS_PLACES.map(|place| {
            let mut colors = over_mm(&image, inside(place));
            colors.dedup();
            assert_eq!(colors.len(), 1, "{place:?}: {colors:?}");
            colors[0]
        })
    };
    // The runs of one color across the two places of 2, each with its width.
    let [first, second] = OVERPRINTS_PAIR;
    let across = |bench: &Bench| -> Vec<([u8; 3], usize)> {
        let middle = (first[1] + first[3]) / 2.0;
        let row = over_mm(
            &shown(bench),
            [first[0] + 1.0, middle, second[2] - 1.0, middle],
        );
        let runs = row.chunk_by(|one, next| one == next);
        runs.map(|run| (run[0], run.len())).collect()
    };
    let colors = |runs: &[([u8; 3], usize)]| runs.iter().map(|(one, _)| *one).collect::<Vec<_>>();
    let pale = places(&bench).map(|one| one.map(|c| 255 - (255 - c) / 4));

    bench.run("check.pick", pick(OVERLAP, true));
    settle(&mut bench);
    let ppi = shown(&bench).ppi;
    let joint = f64::from(first[2]) / 25.4 * f64::from(ppi);
    let off = (joint - joint.round()).abs();
    assert!(
        off > 0.05,
        "the joint is inside a pixel: {joint} at {ppi} ppi"
    );
    assert_eq!(places(&bench), [RED, RED, RED, pale[3]], "\"Any\" alone");
    assert_eq!(colors(&across(&bench)), [RED]);

    bench.run("overlap.add", json!({ "inks": "3" }));
    bench.run("overlap.add", json!({ "inks": "4+" }));
    settle(&mut bench);
    assert_eq!(places(&bench), [GREEN, BLUE, RED, pale[3]]);
    let runs = across(&bench);
    assert_eq!(colors(&runs), [RED, BLUE, RED], "a line of 3");
    assert_eq!(runs[1].1, 1, "one pixel wide");

    bench.run("overlap.add", json!({ "inks": "2" }));
    bench.run("overlap.show", json!({ "on": false }));
    settle(&mut bench);
    assert_eq!(places(&bench), [GREEN, BLUE, MAGENTA, pale[3]]);

    bench.run("ink.visible", json!({ "ink": "Yellow", "on": false }));
    settle(&mut bench);
    let [three, two, one, none] = places(&bench);
    assert_eq!([three, two], [BLUE, MAGENTA], "one less");
    for left in [one, none] {
        assert!(![RED, GREEN, BLUE, MAGENTA].contains(&left), "{left:?}");
    }
    let runs = colors(&across(&bench));
    assert_eq!((runs.len(), runs[1]), (3, MAGENTA), "the line, one less");
}
