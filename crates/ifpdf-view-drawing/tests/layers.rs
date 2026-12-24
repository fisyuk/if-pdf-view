//! the layer choice and the inks reach the composite.

use ifpdf_host::Cancel;
use ifpdf_preview::PreviewOptions;
use ifpdf_render::{Options, Profiles};
use ifpdf_view_document::testing::{layers_pdf, layers_rewrite};
use ifpdf_view_document::{Document, inks};
use ifpdf_view_drawing::{
    Drawn, EngineRender, Field, InkKind, LayerChoice, Overlay, PlatesRequest, Region, Render,
    ShownInk, ShownInks, Substrate, Tile, TileCache, ViewImage, fetch, tile_cells,
};


const PPI: u32 = 192;

fn whole(raster: (u32, u32)) -> Region {
    Region {
        x: 0,
        y: 0,
        width: raster.0,
        height: raster.1,
    }
}




fn composite(
    document: &Document,
    gathered: &[String],
    layers: LayerChoice,
) -> (Vec<u8>, Vec<String>) {
    let raster = EngineRender.raster(document, 1, PPI).expect("the raster");
    // 3 × 3 cells of 256.
    assert_eq!(tile_cells(whole(raster), raster).expect("cells").len(), 9);
    let request = PlatesRequest {
        page: 1,
        ppi: PPI,
        region: whole(raster),
        max_k: 4,
        kept: None,
        cancel: Cancel::new(),
        drawn: Drawn {
            layers,
            ..Drawn::default()
        },
        spots: None,
        ceiling: 4,
        rough: false,
    };
    let cache = TileCache::new(1 << 30, None);
    let tiles = fetch(&cache, &EngineRender, document, &request).expect("the tiles");
    let mut tiles: Vec<Tile> = tiles.iter().map(|tile| (**tile).clone()).collect();
    assert!(tiles.iter().all(|tile| tile.key.k == 4), "smoothed tiles");
    tiles.iter_mut().for_each(|tile| tile.key.k = 1);
    let mut names = gathered.to_vec();
    for tile in &tiles {
        for plate in &tile.plates {
            if !names.contains(&plate.name) {
                names.push(plate.name.clone());
            }
        }
    }
    let shown = ShownInks {
        inks: names
            .iter()
            .map(|name| ShownInk {
                name: name.clone(),
                color: None,
                kind: InkKind::Normal,
                opacity: 0,
            })
            .collect(),
        black: false,
        back: false,
        substrate: Substrate::default(),
        overlay: Overlay::Simple,
    };
    let mut image = ViewImage::new(1, PPI, Field::page(raster), whole(raster));
    for tile in &tiles {
        let composite = EngineRender
            .composite(document, tile, &shown)
            .expect("the composite");
        image.place(&composite);
    }
    let rgb = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|[r, g, b, _]| [*r, *g, *b])
        .collect();
    (rgb, names)
}

/// The engine's preview of page 1 of [`layers_rewrite`] of `shown`.
fn rewrite(shown: &[&str]) -> Vec<u8> {
    let document = Document::open(layers_rewrite(shown)).expect("the rewrite opens");
    let page = document
        .engine()
        .expect("a PDF")
        .page(1)
        .expect("page 1")
        .expect("page 1");
    let mut render = Options::new(PPI);
    render.resolution = None;
    render.page_box = ifpdf_model::BoxKind::Crop;
    render.profiles = Profiles::default();
    let options = PreviewOptions {
        render,
        ..PreviewOptions::default()
    };
    let preview =
        ifpdf_preview::preview_max_k(document.engine().expect("a PDF"), &page, &options, 4)
            .expect("the preview");
    preview.rgb
}

fn assert_same(ours: &[u8], oracle: &[u8], case: &str) {
    assert_eq!(ours.len(), oracle.len(), "{case}");
    let differ = ours.iter().zip(oracle).position(|(a, b)| a != b);
    // The page is square.
    let side = (ours.len() / 3).isqrt();
    assert_eq!(
        differ.map(|at| (at / 3 % side, at / 3 / side)),
        None,
        "{case}: the first pixel that differs"
    );
}

#[test]
fn the_choice_and_its_inks_reach_the_composite() {
    let document = Document::open(layers_pdf()).expect("the sample opens");
    let info = document.info(&Cancel::new());
    let gathered: Vec<String> = inks(info.inks().expect("the inks"))
        .into_iter()
        .map(|ink| ink.name)
        .collect();
    // The die line's form is not run in print, so the gathering does not list its ink.
    assert!(!gathered.contains(&String::from("Die cut")), "{gathered:?}");
    let layers = info.layers().expect("the layers");
    let id = |name: &str| {
        layers
            .items
            .iter()
            .find(|layer| layer.name.as_deref() == Some(name))
            .map(|layer| layer.id)
            .expect("the layer")
    };

    // (a) As printed: Notes, inert, is drawn though off.
    let (printed, _) = composite(&document, &gathered, LayerChoice::Document);
    let printed_layers = ["Artwork", "Text", "Images", "English", "Varnish", "Notes"];
    assert_same(&printed, &rewrite(&printed_layers), "Document");

    // (b) Dieline on, English off: "Die cut" comes in by the appended plate.
    let states = LayerChoice::States(vec![(id("Dieline"), true), (id("English"), false)]);
    let (switched, names) = composite(&document, &gathered, states);
    assert!(names.contains(&String::from("Die cut")), "{names:?}");
    let switched_layers = ["Artwork", "Text", "Images", "Dieline", "Varnish", "Notes"];
    assert_same(&switched, &rewrite(&switched_layers), "States");

    // (c) No optional content: every layer.
    let (absent, _) = composite(&document, &gathered, LayerChoice::Absent);
    let every = [
        "Artwork",
        "Text",
        "Images",
        "English",
        "Deutsch",
        "Dieline",
        "Varnish",
        "Notes",
        "Old version",
    ];
    assert_same(&absent, &rewrite(&every), "Absent");
}
