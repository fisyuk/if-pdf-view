//! `testing::opaque_pdf()`
//! through `EngineRender` at 72 ppi, `max_k` 4; "Bronze" Opaque over the Black rectangle it
//! knocks out from 70.5 pt, so pixel column 70 holds half of each. A record, no bound: the
//! covered Black and the RGB of columns 69–71 against the default's, and a crop at 8× to
//! `seam.png` in cargo's temporary folder of the tests (the default left, Bronze Opaque right).

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_document::testing::{mm, opaque_pdf};
use ifpdf_view_drawing::{
    Composite, EngineRender, InkKind, Overlay, PlatesRequest, Region, Render, ShownInk, ShownInks,
    Substrate, Tile, cover,
};

/// The crop around column 70, raster pixels: x 60–80, y 160–196.
const CROP: (u32, u32, u32, u32) = (60, 160, 20, 36);
const SCALE: u32 = 8;

fn shown(names: &[String], bronze: InkKind) -> ShownInks {
    ShownInks {
        inks: names
            .iter()
            .map(|name| {
                let kind = if name == "Bronze" {
                    bronze
                } else {
                    InkKind::Normal
                };
                ShownInk {
                    name: name.clone(),
                    color: None,
                    kind,
                    opacity: kind.opacity(),
                }
            })
            .collect(),
        black: false,
        back: false,
        substrate: Substrate::default(),
        overlay: Overlay::Simple,
    }
}

/// The value of `plane` and the composite's RGB at raster pixel `(x, y)`.
fn at(tiles: &[(Tile, Composite)], plane: &str, (x, y): (u32, u32)) -> (u8, [u8; 3]) {
    for (tile, composite) in tiles {
        let r = tile.region;
        if (r.x..r.x + r.width).contains(&x) && (r.y..r.y + r.height).contains(&y) {
            let i = ((y - r.y) * r.width + (x - r.x)) as usize;
            let v = tile.plate(plane).map_or(0, |plate| plate.samples[i]);
            let rgb = [0, 1, 2].map(|c| composite.rgba[i * 4 + c]);
            return (v, rgb);
        }
    }
    panic!("no tile holds ({x}, {y})");
}

#[test]
#[ignore = "a record: cargo test -p ifpdf-view-drawing --test seam -- --ignored --nocapture"]
fn the_seam() {
    let document = Document::open(opaque_pdf()).expect("opaque_pdf opens");
    let render = EngineRender;
    let raster = render.raster(&document, 1, 72).expect("the raster");
    let request = PlatesRequest {
        page: 1,
        ppi: 72,
        region: Region {
            x: 0,
            y: 0,
            width: raster.0,
            height: raster.1,
        },
        max_k: 4,
        kept: None,
        cancel: Cancel::new(),
        drawn: ifpdf_view_drawing::Drawn::default(),
        spots: None,
        ceiling: 4,
        rough: false,
    };
    let tiles = render.plates(&document, &request).expect("the plates");
    let names: Vec<String> = tiles[0].plates.iter().map(|p| p.name.clone()).collect();
    eprintln!("raster {raster:?}, k {}, plates {names:?}", tiles[0].key.k);
    let normal = shown(&names, InkKind::Normal);
    let opaque = shown(&names, InkKind::Opaque);
    let default: Vec<(Tile, Composite)> = tiles
        .iter()
        .map(|tile| {
            let composite = render
                .composite(&document, tile, &normal)
                .expect("composes")
                .srgb();
            (tile.clone(), composite)
        })
        .collect();
    let covered: Vec<(Tile, Composite)> = tiles
        .iter()
        .map(|tile| {
            let laid = cover(tile, &opaque).map_or_else(|| tile.clone(), |c| c.tile().clone());
            let composite = render
                .composite(&document, &laid, &opaque)
                .expect("composes")
                .srgb();
            (laid, composite)
        })
        .collect();
    let row = ((mm(58.0) + mm(68.0)) / 2.0) as u32;
    for x in 69..=71 {
        let (black, rgb) = at(&default, "Black", (x, row));
        let (bronze, _) = at(&default, "Bronze", (x, row));
        let (covered_black, covered_rgb) = at(&covered, "Black", (x, row));
        eprintln!(
            "column {x}, row {row}: Bronze {bronze}, Black {black} -> {covered_black}, \
             RGB {rgb:?} -> {covered_rgb:?}"
        );
    }
    let (x0, y0, w, h) = CROP;
    let mut rgb = Vec::with_capacity((2 * w * SCALE * h * SCALE * 3) as usize);
    for y in 0..h * SCALE {
        for side in [&default, &covered] {
            for x in 0..w * SCALE {
                let (_, pixel) = at(side, "Black", (x0 + x / SCALE, y0 + y / SCALE));
                rgb.extend_from_slice(&pixel);
            }
        }
    }
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("seam.png");
    let file = std::fs::File::create(&path).expect("seam.png");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 2 * w * SCALE, h * SCALE);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("the header");
    writer.write_image_data(&rgb).expect("the pixels");
    eprintln!("the crop: {}", path.display());
}
