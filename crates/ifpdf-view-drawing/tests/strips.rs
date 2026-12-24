//! a plates call in strips against the one call,
//! through the real engine, on a process budget of 8 threads.

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_document::testing::{crossing_pdf, unmodeled_pdf};
use ifpdf_view_drawing::work::{Budget, STRIPS, Strips, with_strips};
use ifpdf_view_drawing::{
    Drawn, EngineRender, KEPT_BYTES, Kept, PageNotes, PlatesRequest, Region, Render, Tile,
};

/// The k 1 plates of page 1's `region`, asked in at most `most` strips through a store of its own.
fn plates(
    document: &Document,
    ppi: u32,
    region: Region,
    most: usize,
) -> (Vec<Tile>, PageNotes, Option<Strips>) {
    let request = PlatesRequest {
        page: 1,
        ppi,
        region,
        max_k: 1,
        kept: Some(Kept::new(document, KEPT_BYTES)),
        cancel: Cancel::new(),
        drawn: Drawn::default(),
        spots: None,
        ceiling: 1,
        rough: false,
    };
    let (answer, strips) = with_strips(most, || EngineRender.plates_noted(document, &request));
    let (tiles, notes) = answer.expect("the plates");
    (tiles, notes, strips)
}

/// Defects: a sample that hangs on the call's window or on another call through the same store (the
/// engine's own tests ask no two windows of one scale at once); strips off by a row, a lost edge
/// row, plates in another order; the notes of one strip alone. Every other test compares the one
/// call with itself.
#[test]
fn strips_give_the_one_calls_plates() {
    Budget::force_process(8).expect("the first reading of the budget");
    let whole = |(width, height)| Region {
        x: 0,
        y: 0,
        width,
        height,
    };
    let window = Region {
        x: 256,
        y: 512,
        width: 2048,
        height: 1792,
    };
    // The second page's last row of tiles is cut by the raster's edge, and the image the engine
    // leaves out lies in its lower half alone.
    for (name, pdf, ppi, window) in [
        ("crossing", crossing_pdf(), 216, Some(window)),
        ("unmodeled", unmodeled_pdf(), 1152, None),
    ] {
        let document = Document::open(pdf).expect("the page opens");
        let raster = EngineRender.raster(&document, 1, ppi).expect("a raster");
        let window = window.unwrap_or(whole(raster));
        let (one, noted, none) = plates(&document, ppi, whole(raster), 1);
        assert_eq!(none, None, "{name}: one call");
        let (strips, notes, made) = plates(&document, ppi, window, STRIPS);
        assert_eq!(made.map(|made| made.count), Some(4), "{name}: strips made");
        let inside = |tile: &&Tile| {
            let (x, y) = (tile.region.x, tile.region.y);
            (window.x..window.x + window.width).contains(&x)
                && (window.y..window.y + window.height).contains(&y)
        };
        let one: Vec<&Tile> = one.iter().filter(inside).collect();
        let places = |tiles: &[&Tile]| -> Vec<_> {
            tiles.iter().map(|tile| (tile.key, tile.region)).collect()
        };
        let strips: Vec<&Tile> = strips.iter().collect();
        assert_eq!(places(&strips), places(&one), "{name}: the cells in order");
        for (strip, one) in strips.iter().zip(&one) {
            // Not `assert_eq`: a difference would print every sample.
            assert!(strip.plates == one.plates, "{name}: {:?}", one.region);
        }
        assert_eq!(notes, noted, "{name}: the notes");
    }
}
