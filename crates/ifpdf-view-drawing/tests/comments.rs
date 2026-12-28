//! The readings of a page leave its comments out.

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_document::testing::commented_pdf;
use ifpdf_view_drawing::{
    Drawn, EngineRender, LayerChoice, Letters, Painted, PlatesRequest, Region, Render, Strokes,
    Tile, TileCache, fetch,
};

/// Of a file with comments, printed ones among them, and of the same file without them the tiles,
/// the letters, the geometry and the widths of the strokes are the same.
#[test]
fn no_reading_of_a_page_counts_its_comments() {
    let [with, without] = [true, false]
        .map(|comments| Document::open(commented_pdf(0, comments)).expect("the file opens"));
    let cancel = Cancel::new();
    for page in [1, 2] {
        let tiles = |document: &Document| {
            let (width, height) = EngineRender.raster(document, page, 144).expect("a raster");
            let request = PlatesRequest {
                page,
                ppi: 144,
                region: Region {
                    x: 0,
                    y: 0,
                    width,
                    height,
                },
                max_k: 2,
                kept: None,
                cancel: Cancel::new(),
                drawn: Drawn::default(),
                spots: None,
                ceiling: 2,
                rough: false,
            };
            let cache = TileCache::new(1 << 28, None);
            let tiles = fetch(&cache, &EngineRender, document, &request).expect("the tiles");
            tiles
                .iter()
                .map(|tile| (**tile).clone())
                .collect::<Vec<_>>()
        };
        for (a, b) in tiles(&with).iter().zip(&tiles(&without)) {
            let of = |tile: &Tile| (tile.region, tile.key.k, tile.plates.len());
            assert_eq!(of(a), of(b), "page {page}");
            for (a_plate, b_plate) in a.plates.iter().zip(&b.plates) {
                assert_eq!(a_plate.name, b_plate.name, "page {page}");
                // The engine composes a page for a comment it does not draw, as the reference does,
                // and a composed page draws the edges of its letters otherwise: here those
                // of the Black line over y 150.
                let letters = page == 2 && a_plate.name == "Black" && a.region.y == 0;
                let from = if letters {
                    120 * a.region.width as usize
                } else {
                    0
                };
                assert!(
                    a_plate.samples[from..] == b_plate.samples[from..],
                    "{} of page {page}, {:?}",
                    a_plate.name,
                    a.region
                );
            }
        }
        let letters = |document| {
            Letters::new(document, page, &LayerChoice::Document, &cancel).expect("the letters")
        };
        let of_page = letters(&without);
        assert!(!of_page.runs.is_empty(), "page {page} has its text");
        assert_eq!(letters(&with), of_page, "the letters of page {page}");
        let painted = [&with, &without].map(|document| {
            Painted::new(document, page, &LayerChoice::Document, &cancel).expect("the geometry")
        });
        let edges = painted.each_ref().map(|painted| {
            let inks = [
                "Cyan", "Magenta", "Yellow", "Black", "Spot", "Stamp", "Red", "Green", "Blue",
            ];
            let mut budget = u64::MAX;
            let all = [0.0, 0.0, 300.0, 240.0];
            (painted.stroked(), {
                (painted.edges(all, 0.1, Strokes::Outline, &inks, &mut budget, None))
                    .expect("the edges")
                    .expect("a budget without end")
            })
        });
        let [with_edges, without_edges] = &edges;
        assert!(!without_edges.1.is_empty(), "page {page} has its edges");
        assert_eq!(with_edges, without_edges, "the edges of page {page}");
        // The widths are read by a walk of their own, matched with the geometry of the page without
        // comments: one that counted them would not match.
        let [_, geometry] = &painted;
        let widths = |document| {
            let widths = geometry.widths(document, page, &cancel).expect("the walk");
            format!("{:?}", widths.expect("the strokes of the geometry"))
        };
        assert_eq!(widths(&with), widths(&without), "the widths of page {page}");
    }
}
