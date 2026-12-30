//! Plates, composites and the trial on the engine.
//!

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use ifpdf_host::Cancel;
use ifpdf_preview::PreviewOptions;
use ifpdf_render::{Options, Profiles, Samples};
use ifpdf_view_document::testing::{
    Jp2Color, cmyk_profile, form, icc_stream, inner_profile_pdf, jpeg2000, names_pdf,
    objects_pages_pdf, page_pdf, pages_pdf, separation,
};
use ifpdf_view_document::{Document, PageColors, WalkEnd, WalkStop, inks};
use ifpdf_view_drawing::{
    Beneath, CUT_PAGE_BYTES, Composite, DrawError, EngineRender, Field, InkKind, KEPT_BYTES, Kept,
    Overlay, OwnColor, Plate, PlatesRequest, ROUGH_K, Region, Render, ShownInk, ShownInks,
    Substrate, Tile, TileCache, ViewImage, WideColor, apply_trial, fetch, lookup, picked_tints,
    render_missing, trial_split,
};
use ifpdf_view_drawing::{TILE_SIDE, tile_cells, tile_region};

/// The overprint state of every fill below: nonzero overprint mode, so a fill leaves the plates
/// it does not name (ISO 32000-2:2020, 8.6.7).
const OVERPRINT: &str = "/ExtGState << /GS0 << /Type /ExtGState /OP true /op true /OPM 1 >> >>";


fn spots() -> String {
    format!(
        "/ColorSpace << /S1 {} /S2 {} >>",
        separation("S1", [0.0, 0.5, 1.0, 0.0]),
        separation("S2", [0.9, 0.0, 0.2, 0.1]),
    )
}

/// A fill of `paint` over the rectangle of raster pixels `x`, `y`, `w`, `h` at 72 ppi on a page
/// `height` points high (the raster's y runs down, the page's up).
fn fill(paint: &str, [x, y, w, h]: [f32; 4], height: f32) -> String {
    format!("{paint} {x} {} {w} {h} re f\n", height - y - h)
}

fn request(page: usize, region: Region, max_k: u8) -> PlatesRequest {
    PlatesRequest {
        page,
        ppi: 72,
        region,
        max_k,
        kept: None,
        cancel: Cancel::new(),
        drawn: ifpdf_view_drawing::Drawn::default(),
        spots: None,
        ceiling: 4,
        rough: false,
    }
}

fn whole(raster: (u32, u32)) -> Region {
    Region {
        x: 0,
        y: 0,
        width: raster.0,
        height: raster.1,
    }
}

/// Every ink of `names` shown in its own color.
fn all(names: &[&str]) -> ShownInks {
    ShownInks {
        inks: names
            .iter()
            .map(|name| ShownInk {
                name: (*name).to_string(),
                color: None,
                kind: InkKind::Normal,
                opacity: 0,
            })
            .collect(),
        black: false,
        back: false,
        substrate: Substrate::default(),
        overlay: Overlay::Simple,
    }
}

/// The composites of `tiles` with `shown`, each placed into one image of the whole raster.
fn image(
    document: &Document,
    page: usize,
    raster: (u32, u32),
    tiles: &[Tile],
    shown: &ShownInks,
) -> ViewImage {
    image_by(page, raster, tiles, |tile| {
        EngineRender.composite(document, tile, shown)
    })
}

/// What `composite` makes of each of `tiles`, placed into one image of the whole raster.
fn image_by(
    page: usize,
    raster: (u32, u32),
    tiles: &[Tile],
    composite: impl Fn(&Tile) -> Result<Composite<u16>, DrawError>,
) -> ViewImage {
    let mut image = ViewImage::new(page, 72, Field::page(raster), whole(raster));
    for tile in tiles {
        image.place(&composite(tile).expect("the composite").srgb());
    }
    image
}

fn pixel(image: &ViewImage, x: u32, y: u32) -> [u8; 4] {
    let at = (y as usize * image.region.width as usize + x as usize) * 4;
    image.rgba[at..at + 4].try_into().expect("a pixel")
}

/// The words of the raster pixel (x, y) by the composite of its tile.
fn words(document: &Document, tiles: &[Tile], shown: &ShownInks, (x, y): (u32, u32)) -> [u16; 3] {
    let own = |tile: &&Tile| {
        let r = tile.region;
        (r.x..r.x + r.width).contains(&x) && (r.y..r.y + r.height).contains(&y)
    };
    let tile = tiles.iter().find(own).expect("the pixel's tile");
    let composite = EngineRender.composite(document, tile, shown);
    let r = tile.region;
    let at = (((y - r.y) * r.width + x - r.x) * 4) as usize;
    let rgba = composite.expect("the composite").rgba;
    rgba[at..at + 3].try_into().expect("a pixel")
}

/// The value of plate `name` at raster pixel (x, y), 0 when no tile there has it.
fn plate(tiles: &[Tile], name: &str, x: u32, y: u32) -> u8 {
    tiles
        .iter()
        .find(|tile| {
            let r = tile.region;
            (r.x..r.x + r.width).contains(&x) && (r.y..r.y + r.height).contains(&y)
        })
        .and_then(|tile| {
            let at = (y - tile.region.y) as usize * tile.region.width as usize
                + (x - tile.region.x) as usize;
            tile.plate(name).map(|plate| plate.samples[at])
        })
        .unwrap_or(0)
}

/// Each raster pixel with every plate of `name` 0 satisfies `same`.
fn outside(tiles: &[Tile], names: &[&str], raster: (u32, u32), mut same: impl FnMut(u32, u32)) {
    for y in 0..raster.1 {
        for x in 0..raster.0 {
            if names.iter().all(|name| plate(tiles, name, x, y) == 0) {
                same(x, y);
            }
        }
    }
}

/// The engine renderer, recording the region of each `plates` call.
struct Recording {
    regions: Mutex<Vec<Region>>,
}

impl Render for Recording {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.regions
            .lock()
            .expect("the record")
            .push(request.region);
        EngineRender.plates(document, request)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ifpdf_view_drawing::ShownInks,
    ) -> Result<ifpdf_view_drawing::Composite<u16>, DrawError> {
        EngineRender.composite(document, tile, shown)
    }

    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        EngineRender.tints(document, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        EngineRender.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        EngineRender.to_lab(color)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        EngineRender.size(document, page)
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        EngineRender.raster(document, page, ppi)
    }
}



fn t_d1_pdf() -> Vec<u8> {
    let height = 560.0;
    let mut content = String::from("/GS0 gs\n");
    content += &fill("0.6 0 0 0 k", [100.5, 300.3, 700.0, 240.0], height);
    content += &fill("0 0.7 0 0 k", [900.25, 50.5, 180.0, 480.0], height);
    content += &fill("0 0 1 0 k", [10.0, 10.0, 1080.0, 40.0], height);
    content += &fill("0 0 0 0.5 k", [480.5, 480.5, 64.0, 64.0], height);
    content += &fill("/S1 cs 0.7 scn", [300.7, 200.2, 300.0, 300.0], height);
    content += &fill("/S2 cs 0.7 scn", [950.3, 400.4, 140.0, 140.0], height);
    let resources = format!("<< {} {OVERPRINT} >>", spots());
    pages_pdf(1100.0, height, &[(resources, content.into_bytes())])
}

/// the left column fetched, then the whole page (a second `plates` call, of columns 1–4 of 256);
/// the composites of the tiles, each with its ring, placed into one image, are the composite of the
/// engine's plates of the whole page as one tile, byte for byte. Both sides are View's composite, so
/// this holds the seams alone, the cut into tiles, the fetch in two calls and the rings, and checks
/// no color.
#[test]
fn the_tiles_compose_to_the_whole_page() {
    let document = Document::open(t_d1_pdf()).expect("the page opens");
    let raster = EngineRender.raster(&document, 1, 72).expect("the raster");
    assert_eq!(raster, (1100, 560));
    // 5 × 3 cells of 256.
    assert_eq!(tile_cells(whole(raster), raster).expect("cells").len(), 15);
    let recording = Recording {
        regions: Mutex::new(Vec::new()),
    };
    let cache = TileCache::new(1 << 30, None);


    let left = Region {
        x: 0,
        y: 0,
        width: TILE_SIDE * 300 / 512,
        height: 560,
    };
    let first = fetch(&cache, &recording, &document, &request(1, left, 4)).expect("the column");
    assert_eq!(first.len(), 3);
    let tiles =
        fetch(&cache, &recording, &document, &request(1, whole(raster), 4)).expect("the page");
    assert_eq!(tiles.len(), 15);
    let regions = recording.regions.lock().expect("the record").clone();
    assert_eq!(
        regions,
        [
            Region {
                x: 0,
                y: 0,
                width: TILE_SIDE,
                height: 560
            },
            Region {
                x: TILE_SIDE,
                y: 0,
                width: 1100 - TILE_SIDE,
                height: 560
            }
        ]
    );
    let tiles: Vec<Tile> = tiles.iter().map(|tile| (**tile).clone()).collect();
    assert!(
        tiles.iter().all(|tile| tile.key.k == 4),
        "k 4 on every tile"
    );
    let names: Vec<&str> = tiles[0]
        .plates
        .iter()
        .map(|plate| plate.name.as_str())
        .collect();
    assert_eq!(names, ["Cyan", "Magenta", "Yellow", "Black", "S1", "S2"]);
    let every = all(&names);
    let shown = image_by(1, raster, &tiles, |tile| {
        let ringed = tile.with_ring(&every).expect("the ring");
        let composite = EngineRender.composite(&document, &ringed, &every)?;
        Ok(composite.crop(tile))
    });

    let page = document
        .engine()
        .expect("a PDF")
        .page(1)
        .expect("page 1")
        .expect("page 1");
    let mut render = Options::new(72);
    render.resolution = None;
    render.page_box = ifpdf_model::BoxKind::Crop;
    render.profiles = Profiles::default();
    let options = PreviewOptions {
        render,
        ..PreviewOptions::default()
    };
    let engine = document.engine().expect("a PDF");
    let plates = ifpdf_preview::preview_plates_max_k(engine, &page, &options, 4)
        .expect("the plates of the page");
    assert_eq!(plates.k, 4);
    let planes = tiles[0].plates.iter().zip(plates.plates.planes);
    let one = Tile {
        region: whole(raster),
        plates: planes
            .map(|(plate, plane)| match plane.samples {
                Samples::U8(samples) => plate.like(samples),
                Samples::U16(_) => panic!("16-bit plates"),
            })
            .collect(),
        lines: None,
        ring: None,
        free: false,
        key: tiles[0].key,
    };
    let page = EngineRender.composite(&document, &one, &every);
    let page = page.expect("the page's composite").srgb();
    let pixels = |rgba: &[u8]| rgba.as_chunks::<4>().0.to_vec();
    let differ = (pixels(&shown.rgba).iter())
        .zip(&pixels(&page.rgba))
        .position(|(tiles, page)| tiles != page);
    assert_eq!(
        differ.map(|at| (at % 1100, at / 1100)),
        None,
        "the first pixel that differs"
    );
    assert_eq!(shown.rgba.len(), page.rgba.len());
}



const OWN: [(&str, [f32; 4]); 6] = [
    ("1 0 0 0 k", [40.0, 40.0, 60.0, 60.0]),
    ("0 1 0 0 k", [140.0, 40.0, 60.0, 60.0]),
    ("0 0 1 0 k", [240.0, 40.0, 60.0, 60.0]),
    ("0 0 0 1 k", [340.0, 40.0, 60.0, 60.0]),
    ("/S1 cs 1 scn", [420.0, 40.0, 60.0, 60.0]),
    ("/S2 cs 1 scn", [490.0, 140.0, 60.0, 60.0]),
];
const OVERLAP: [f32; 4] = [480.0, 480.0, 60.0, 60.0];
const HALF: [f32; 4] = [40.0, 300.0, 60.0, 60.0];

const TRIAL: [f32; 4] = [140.0, 300.0, 60.0, 60.0];
const INKS: [&str; 6] = ["Cyan", "Magenta", "Yellow", "Black", "S1", "S2"];

/// The center of a square.
fn center([x, y, w, h]: [f32; 4]) -> (u32, u32) {
    ((x + w / 2.0) as u32, (y + h / 2.0) as u32)
}


fn squares_pdf() -> Vec<u8> {
    let height = 560.0;
    let mut content = String::from("/GS0 gs\n");
    for (paint, square) in OWN {
        content += &fill(paint, square, height);
    }
    content += &fill("1 0 0 0 k", OVERLAP, height);
    content += &fill("/S1 cs 1 scn", OVERLAP, height);
    content += &fill("/S1 cs 0.5 scn", HALF, height);
    let mut second = content.clone();
    second += &fill("0.2 0.3 0 0 k", TRIAL, height);
    second += &fill("/S1 cs 0.5 scn", TRIAL, height);
    let resources = format!("<< {} {OVERPRINT} >>", spots());
    pages_pdf(
        600.0,
        height,
        &[
            (resources.clone(), content.into_bytes()),
            (resources, second.into_bytes()),
        ],
    )
}

fn page_tiles(document: &Document, page: usize) -> ((u32, u32), Vec<Tile>) {
    let raster = EngineRender.raster(document, page, 72).expect("the raster");
    let tiles = EngineRender
        .plates(document, &request(page, whole(raster), 4))
        .expect("the plates");
    assert_eq!(tiles.len(), 9, "3 × 3 tiles of 256");
    (raster, tiles)
}

/// which inks a composite shows (hidden, alone, alone in black, a display color), and the
/// display's Lab.
#[test]
fn the_shown_inks_of_a_composite() {
    let document = Document::open(squares_pdf()).expect("the squares open");
    let (raster, tiles) = page_tiles(&document, 1);
    let every = image(&document, 1, raster, &tiles, &all(&INKS));
    let paper = [255, 255, 255, 255];
    let cyan = pixel(&every, center(OWN[0].1).0, center(OWN[0].1).1);
    let s1 = center(OWN[4].1);
    let overlap = center(OVERLAP);
    let half = center(HALF);
    assert_ne!(cyan, paper);
    assert_eq!(plate(&tiles, "S1", overlap.0, overlap.1), 255);
    assert!((100..=155).contains(&plate(&tiles, "S1", half.0, half.1)));


    let hidden = image(
        &document,
        1,
        raster,
        &tiles,
        &all(&["Cyan", "Magenta", "Yellow", "Black", "S2"]),
    );
    assert_eq!(pixel(&hidden, s1.0, s1.1), paper);
    assert_eq!(pixel(&hidden, half.0, half.1), paper);
    assert_eq!(pixel(&hidden, overlap.0, overlap.1), cyan);
    outside(&tiles, &["S1"], raster, |x, y| {
        assert_eq!(
            pixel(&hidden, x, y),
            pixel(&every, x, y),
            "S1 hidden at {x}, {y}"
        );
    });

    // Cyan alone: only its square and the overlap inked.
    let alone = image(&document, 1, raster, &tiles, &all(&["Cyan"]));
    assert_eq!(pixel(&alone, overlap.0, overlap.1), cyan);
    outside(&tiles, &["Cyan"], raster, |x, y| {
        assert_eq!(pixel(&alone, x, y), paper, "Cyan alone at {x}, {y}");
    });

    // Cyan alone in black: 255 − v everywhere.
    let black = image(
        &document,
        1,
        raster,
        &tiles,
        &ShownInks {
            black: true,
            ..all(&["Cyan"])
        },
    );
    for y in 0..raster.1 {
        for x in 0..raster.0 {
            let gray = 255 - plate(&tiles, "Cyan", x, y);
            assert_eq!(
                pixel(&black, x, y),
                [gray, gray, gray, 255],
                "black at {x}, {y}"
            );
        }
    }

    // itself on paper, and over Cyan the product of the two in the wide RGB, of
    // Cyan's words, not of its color in sRGB. The rest unchanged.
    let red = [255, 0, 0];
    let mut colored = all(&INKS);
    colored.inks[4].color = Some(WideColor::from_srgb(red));
    let recolored = image(&document, 1, raster, &tiles, &colored);
    assert_eq!(pixel(&recolored, s1.0, s1.1), [255, 0, 0, 255], "on paper");
    let ground = EngineRender.tints(&document, [32760, 0, 0, 0]);
    let ground = ground.expect("Cyan").solid().words();
    let solid = WideColor::from_srgb(red).words();
    let ours = words(&document, &tiles, &colored, overlap);
    for c in 0..3 {
        let product = f64::from(ground[c]) * f64::from(solid[c]) / 65535.0;
        let off = (f64::from(ours[c]) - product).abs();
        assert!(off <= 1.0, "over Cyan: {ours:?}, {ground:?} by {solid:?}");
    }
    let [r, g, b, _] = pixel(&recolored, overlap.0, overlap.1);
    // The product of the two in sRGB of 8 bits.
    let cut = [0, 1, 2].map(|c| (u32::from(cyan[c]) * u32::from(red[c]) / 255) as u8);
    let apart = [r, g, b].into_iter().zip(cut).map(|(a, b)| a.abs_diff(b));
    assert!(apart.max() > Some(30), "{r} {g} {b} beside {cut:?}");
    outside(&tiles, &["S1"], raster, |x, y| {
        assert_eq!(
            pixel(&recolored, x, y),
            pixel(&every, x, y),
            "S1 red at {x}, {y}"
        );
    });


    colored.inks[4].color = None;
    assert_eq!(image(&document, 1, raster, &tiles, &colored), every);

    // Lab, D50: red lies at +a, blue at −b; a round trip moves a color by at most 1.
    let [r, g, _] = EngineRender
        .from_lab([50.0, 60.0, 0.0])
        .expect("Lab")
        .srgb();
    assert!(r > g, "(50, 60, 0) gives R {r} > G {g}");
    let [r, _, b] = EngineRender
        .from_lab([50.0, 0.0, -60.0])
        .expect("Lab")
        .srgb();
    assert!(b > r, "(50, 0, −60) gives B {b} > R {r}");
    for color in [[200, 40, 30], [30, 120, 200]] {
        let lab = EngineRender
            .to_lab(WideColor::from_srgb(color))
            .expect("to Lab");
        let back = EngineRender.from_lab(lab).expect("from Lab").srgb();
        for (one, other) in back.iter().zip(color) {
            assert!(one.abs_diff(other) <= 1, "{color:?} → {lab:?} → {back:?}");
        }
    }
}

/// One tile of fields side by side, in process inks and the spot inks Orange and Teal, each
/// its fills one over another: its document and the tile.
fn mixes(fields: &[&[&str]]) -> (Document, Tile) {
    let spaces = [
        ("Orange", separation("Orange", [0.0, 0.6, 1.0, 0.0])),
        ("Teal", separation("Teal", [0.9, 0.0, 0.2, 0.1])),
    ];
    let (document, mut tiles) = fields_of(&spaces, fields, 20.0 + 30.0 * fields.len() as f32, 1);
    assert_eq!(tiles.len(), 1);
    (document, tiles.remove(0))
}

/// A page `width` points wide of fields side by side, each its fills one over another in the inks of
/// `spaces`, by name: its document and its tiles at up to `max_k`.
fn fields_of(
    spaces: &[(&str, String)],
    fields: &[&[&str]],
    width: f32,
    max_k: u8,
) -> (Document, Vec<Tile>) {
    let height = 40.0;
    let mut content = String::from("/GS0 gs\n");
    for (field, fills) in fields.iter().enumerate() {
        for paint in *fills {
            let left = 10.0 + 30.0 * field as f32;
            content += &fill(paint, [left, 10.0, 30.0, 20.0], height);
        }
    }
    let spaces: String = (spaces.iter())
        .map(|(name, space)| format!("/{name} {space} "))
        .collect();
    let resources = format!("<< /ColorSpace << {spaces}>> {OVERPRINT} >>");
    let pdf = pages_pdf(width, height, &[(resources, content.into_bytes())]);
    let document = Document::open(pdf).expect("the page opens");
    let raster = EngineRender.raster(&document, 1, 72).expect("the raster");
    let tiles = EngineRender
        .plates(&document, &request(1, whole(raster), max_k))
        .expect("the plates");
    (document, tiles)
}

/// The color in the middle of field `field` of [`mixes`].
fn field(picture: &Composite<u16>, field: usize) -> [u8; 3] {
    let at = (20 * picture.region.width as usize + 25 + 30 * field) * 4;
    let words = picture.rgba[at..at + 3].try_into();
    WideColor::new(words.expect("a pixel")).srgb()
}

/// A spot ink over a process ink is the product of the two in
/// the engine's wide RGB, the process inks go through the profile together, and a spot ink alone
/// has its own color. Defects: the spot ink still in the sum of CMYK, 37 levels off; process inks
/// multiplied one by one, 30 off; one ink given another's table.
#[test]
fn a_spot_ink_is_multiplied_over_what_lies_under_it() {
    let (document, tile) = mixes(&[
        &["0 0.5 0 0 k", "/Orange cs 0.5 scn"],
        &["0 0.5 0 0 k"],
        &["/Orange cs 0.5 scn"],
        &["1 1 0 0 k"],
        &["/Orange cs 1 scn"],
        &["/Teal cs 1 scn"],
    ]);
    let names: Vec<&str> = (tile.plates.iter())
        .map(|plate| plate.name.as_str())
        .collect();
    let shown = all(&names);
    let picture = EngineRender
        .composite(&document, &tile, &shown)
        .expect("the composite");
    let near =
        |one: [u8; 3], other: [u8; 3]| one.iter().zip(other).all(|(a, b)| a.abs_diff(b) <= 2);

    let wide = |at: usize| {
        let color = field(&picture, at).map(|value| f32::from(value) / 255.0);
        ifpdf_preview::wide_from_srgb(color).map(|word| f64::from(word) / 257.0)
    };
    let (both, magenta, orange) = (wide(0), wide(1), wide(2));
    for channel in 0..3 {
        let product = magenta[channel] * orange[channel] / 255.0;
        assert!(
            (both[channel] - product).abs() <= 2.0,
            "{both:?} of {magenta:?} and {orange:?}"
        );
    }

    let blue = EngineRender.tints(&document, [32760, 32760, 0, 0]);
    let (ours, theirs) = (
        field(&picture, 3),
        blue.expect("the color of the CMYK").solid().srgb(),
    );
    assert!(
        near(ours, theirs),
        "Cyan with Magenta: {ours:?}, {theirs:?}"
    );

    for (at, name) in [(4, "Orange"), (5, "Teal")] {
        let equivalent = tile.plate(name).and_then(|plate| plate.equivalent);
        let swatch = EngineRender
            .tints(&document, equivalent.expect("its CMYK"))
            .expect("the swatch")
            .solid()
            .srgb();
        let ours = field(&picture, at);
        assert!(
            near(ours, swatch),
            "{name}: {ours:?}, its swatch {swatch:?}"
        );
    }
}

const LAB: &str = "[/Lab << /WhitePoint [0.9642 1 0.8249] /Range [-128 127 -128 127] >>]";

/// A Separation color space `name` over `alternate`, from its paper to its solid by a tint
/// transform of the exponent `n`.
fn curved(name: &str, alternate: &str, [paper, solid]: [&str; 2], n: f32) -> String {
    format!(
        "[/Separation /{name} {alternate} << /FunctionType 2 /Domain [0 1] /C0 [{paper}] \
         /C1 [{solid}] /N {n} >>]"
    )
}

/// A spot ink is shown in the color and by the tint curve the file defines it with (ISO
/// 32000-2:2020, 8.6.6.4), not by the nearest CMYK of its solid: one given in Lab outside the CMYK
/// has that Lab's color, and one of CMYK with a curved tint is at 50 % the process fill its tint
/// transform gives. So in the tile and in the tile with its ring. Defects: the colors not asked, not
/// given to the plates or given to another ink; the solid alone taken, its tints straight; the color
/// lost where the ring joins the tile.
#[test]
fn a_spot_ink_has_the_files_own_color_and_tints() {
    let spaces = [
        (
            "Orange",
            curved("Orange", LAB, ["100 0 0", "62 65 70"], 0.6),
        ),
        (
            "Teal",
            curved("Teal", "/DeviceCMYK", ["0 0 0 0", "0.9 0 0.2 0.1"], 0.5),
        ),
    ];
    let fields: [&[&str]; 3] = [
        &["/Orange cs 1 scn"],
        &["/Teal cs 0.5 scn"],
        // The solid of Teal by the square root of a half.
        &["0.6364 0 0.1414 0.0707 k"],
    ];
    let near =
        |one: [u8; 3], other: [u8; 3]| one.iter().zip(other).all(|(a, b)| a.abs_diff(b) <= 2);
    for max_k in [1, 4] {
        // Wider than a tile: a tile that is the whole page has no ring.
        let (document, tiles) = fields_of(&spaces, &fields, 300.0, max_k);
        let first = &tiles[0];
        let names: Vec<&str> = (first.plates.iter())
            .map(|plate| plate.name.as_str())
            .collect();
        let shown = all(&names);
        let ringed = first.with_ring(&shown);
        assert_eq!(ringed.is_some(), max_k == 4);
        let picture = EngineRender
            .composite(&document, ringed.as_ref().unwrap_or(first), &shown)
            .expect("the composite");
        let lab = EngineRender
            .from_lab([62.0, 65.0, 70.0])
            .expect("the color of the Lab")
            .srgb();
        let [orange, teal, process] = [0, 1, 2].map(|at| field(&picture, at));
        assert!(near(orange, lab), "k {max_k}: {orange:?}, its Lab {lab:?}");
        assert!(
            near(teal, process),
            "k {max_k}: {teal:?}, its CMYK {process:?}"
        );
    }
}

/// An ink picked by a Lab that sRGB does not hold lies over another as an ink the file gives that
/// Lab. Defect: the Lab cut to sRGB on its way to the picture; on white paper both look the same,
/// for sRGB is what is shown.
#[test]
fn a_picked_lab_is_laid_as_the_files_own() {
    let spaces = [
        ("Own", curved("Own", LAB, ["100 0 0", "55 -37 -50"], 1.0)),
        ("Picked", separation("Picked", [0.0, 0.6, 1.0, 0.0])),
    ];
    let fields: [&[&str]; 2] = [
        &["0 1 0 0 k", "/Own cs 1 scn"],
        &["0 1 0 0 k", "/Picked cs 1 scn"],
    ];
    let (document, tiles) = fields_of(&spaces, &fields, 80.0, 1);
    let picked = EngineRender.from_lab([55.0, -37.0, -50.0]).expect("Lab");
    let laid = |color: WideColor| {
        let mut shown = all(&["Magenta", "Own", "Picked"]);
        shown.inks[2].color = Some(color);
        let picture = EngineRender.composite(&document, &tiles[0], &shown);
        let picture = picture.expect("the composite");
        [0, 1].map(|at| field(&picture, at))
    };
    let [own, ours] = laid(picked);
    for (one, other) in ours.into_iter().zip(own) {
        assert!(one.abs_diff(other) <= 2, "{ours:?}, the file's {own:?}");
    }
    let [_, cut] = laid(WideColor::from_srgb(picked.srgb()));
    assert!(cut[0].abs_diff(own[0]) > 40, "{cut:?} beside {own:?}");
}

/// A picked color keeps the tint curve of its ink: picked in its own solid, an ink of a curved tint
/// is at 50 % what it was, by the channel the curve is read from; one too pale to have a curve goes
/// by process Black's. Magenta stands for the inks known by their CMYK alone. Defects: the tints
/// straight; the curve of another ink; a pale ink on its own; Black's for an ink without a color of
/// the file's.
#[test]
fn a_picked_color_lies_on_its_inks_curve() {
    let cmyk = |name, solid, n| curved(name, "/DeviceCMYK", ["0 0 0 0", solid], n);
    let spaces = [
        ("Teal", cmyk("Teal", "0.9 0 0.2 0.1", 0.5)),
        ("Cream", cmyk("Cream", "0 0 0.1 0", 1.0)),
    ];
    let fields: [&[&str]; 4] = [
        &["/Teal cs 0.5 scn"],
        &["/Cream cs 0.5 scn"],
        &["0 0 0 0.5 k"],
        &["0 0.5 0 0 k"],
    ];
    let (document, tiles) = fields_of(&spaces, &fields, 140.0, 1);
    let mut shown = all(&["Black", "Teal", "Cream", "Magenta"]);
    let [teal, cream, process, magenta] = [25, 55, 85, 115].map(|x| (x, 20));
    let before = words(&document, &tiles, &shown, teal);
    let tint = words(&document, &tiles, &shown, magenta);
    let gray = words(&document, &tiles, &shown, process);

    let plates = &tiles[0].plates;
    let own = plates.iter().find(|plate| plate.name == "Teal");
    let own = own.and_then(|plate| plate.own()).expect("the file's color");
    let solid = |cmyk| {
        let tints = EngineRender.tints(&document, cmyk);
        tints.expect("the ink's tints").solid()
    };
    let black = solid([0, 0, 0, 32760]);
    shown.inks[1].color = Some(own.solid());
    shown.inks[2].color = Some(black);
    shown.inks[3].color = Some(solid([0, 32760, 0, 0]));
    // The solid's words at the tone of the field, on a straight line from paper.
    let straight = |solid: WideColor, name, (x, y)| {
        let share = f64::from(plate(&tiles, name, x, y)) / 255.0;
        (solid.words()).map(|word| (65535.0 - share * (65535.0 - f64::from(word))) as u16)
    };

    let ours = words(&document, &tiles, &shown, teal);
    assert!(ours[0].abs_diff(before[0]) <= 4, "{ours:?}, not {before:?}");
    let line = straight(own.solid(), "Teal", teal);
    assert!(line[0].abs_diff(before[0]) > 2000, "{line:?}, {before:?}");
    let ours = words(&document, &tiles, &shown, magenta);
    assert!(ours[1].abs_diff(tint[1]) <= 4, "{ours:?}, not {tint:?}");

    let off = |words: [u16; 3]| {
        let [one, other] = [words, gray].map(|words| WideColor::new(words).srgb());
        (0..3).map(|c| one[c].abs_diff(other[c])).max()
    };
    let ours = words(&document, &tiles, &shown, cream);
    assert!(off(ours) <= Some(3), "{ours:?}, the process {gray:?}");
    let line = straight(black, "Cream", cream);
    assert!(off(line) > Some(3), "{line:?}, the process {gray:?}");
}

/// A solid plate without an equivalent changes nothing. Defect: shown as a process one, it is
/// refused by the engine and the tile is lost.
#[test]
fn a_plate_without_an_equivalent_changes_nothing() {
    let (document, mut tile) = mixes(&[&["0 0.5 0 0 k", "/Orange cs 0.5 scn"]]);
    let shown = all(&["Magenta", "Orange", "Nameless"]);
    let picture = |tile: &Tile| {
        EngineRender
            .composite(&document, tile, &shown)
            .expect("the composite")
    };
    let before = picture(&tile);
    tile.plates.push(Plate::new(
        "Nameless",
        None,
        vec![255; before.rgba.len() / 4],
    ));
    assert!(picture(&tile) == before);
}

/// The page's notes name the inks the picture is without, and no other: an ink whose tint transform
/// fails at a light tone alone has no color of its own, but a CMYK, by which it is shown. Defect: the
/// engine's warning passed on for that ink too.
#[test]
fn only_an_ink_without_any_color_is_noted() {
    // A tint outside `domain` counts as its end, and 0.01 to the power of -30 is no number.
    let space = |name: &str, domain: &str| {
        format!(
            "[/Separation /{name} /DeviceCMYK << /FunctionType 2 /Domain [{domain}] \
             /C0 [0 0 0 0] /C1 [0 0.6 1 0] /N -30 >>]"
        )
    };
    let spaces = [
        ("Faulty", space("Faulty", "0.01 1")),
        ("Colorless", space("Colorless", "0 0.01")),
    ];
    let fields: [&[&str]; 2] = [&["/Faulty cs 1 scn"], &["/Colorless cs 1 scn"]];
    let (document, _) = fields_of(&spaces, &fields, 80.0, 1);
    let raster = EngineRender.raster(&document, 1, 72).expect("the raster");
    let (tiles, notes) = EngineRender
        .plates_noted(&document, &request(1, whole(raster), 1))
        .expect("the plates");
    let noted = |name: &str| {
        (notes.notes().iter())
            .any(|note| note.code() == ifpdf_preview::NO_EQUIVALENT && note.text().contains(name))
    };
    for (name, has_cmyk) in [("Faulty", true), ("Colorless", false)] {
        let plate = tiles[0].plate(name).expect("its plate");
        assert!(plate.own().is_none(), "{name} has a color of its own");
        assert_eq!(plate.equivalent.is_some(), has_cmyk, "{name}");
        assert_eq!(noted(name), !has_cmyk, "{name}: {notes:?}");
    }
}



#[test]
fn a_plate_is_named_as_its_ink() {
    let document = Document::open(names_pdf()).expect("names_pdf opens");
    let listed = inks(
        document
            .info(&ifpdf_host::Cancel::new())
            .inks()
            .expect("the inks"),
    );
    let tiles = EngineRender
        .plates(
            &document,
            &request(
                1,
                Region {
                    x: 0,
                    y: 0,
                    width: 100,
                    height: 100,
                },
                1,
            ),
        )
        .expect("page 1");
    let names: Vec<&str> = tiles[0]
        .plates
        .iter()
        .map(|plate| plate.name.as_str())
        .collect();
    assert!(names.contains(&"Grün"), "the plates {names:?}");
    assert!(listed.iter().any(|ink| ink.name == "Grün"));
}

/// a trial's apply over its base is the composite with the trial's color, byte for byte,
/// where two orders of its fold differ; a trial that changes no pixel has no split.
#[test]
fn the_trial_is_the_change() {
    let document = Document::open(squares_pdf()).expect("the squares open");
    let (raster, tiles) = page_tiles(&document, 2);
    let green = [0, 160, 0];
    let mut shown = all(&INKS);
    shown.inks[4].color = Some(WideColor::from_srgb(green));
    let (base_set, fold) = trial_split(&shown, "Cyan").expect("Cyan is shown");
    let bases: Vec<Composite<u16>> = tiles
        .iter()
        .map(|tile| {
            EngineRender
                .composite(&document, tile, &base_set)
                .expect("a base")
        })
        .collect();



    let at = center(TRIAL);
    for name in ["Cyan", "Magenta", "S1"] {
        assert!(plate(&tiles, name, at.0, at.1) > 0, "{name} at the center");
    }
    let white = Substrate::default();
    let beneath = Beneath {
        share: None,
        substrate: &white,
        back: false,
    };
    let there = |tile: &Tile| {
        let Region { x, y, .. } = tile.region;
        (x..x + tile.region.width).contains(&at.0) && (y..y + tile.region.height).contains(&at.1)
    };
    let own = tiles.iter().position(there).expect("the center's tile");
    let laid = |fold: &[(&str, OwnColor)]| {
        let mut pixel = [0; 4];
        apply_trial(&bases[own], &tiles[own], fold, &beneath, &mut pixel, at, 1);
        pixel
    };
    let colored = |name: &str, color: WideColor| {
        let plate = tiles[own].plates.iter().find(|plate| plate.name == name);
        picked_tints(&EngineRender, &document, plate, color).expect("the tints")
    };
    let green = colored("S1", WideColor::from_srgb(green));
    let tried = (0..=255u8)
        .flat_map(|blue| (0..=255u8).map(move |g| [255, g, blue]))
        .find(|tried| {
            let cyan = ("Cyan", colored("Cyan", WideColor::from_srgb(*tried)));
            let s1 = ("S1", green.clone());
            laid(&[cyan.clone(), s1.clone()]) != laid(&[s1, cyan])
        })
        .expect("a color where the orders differ");

    let width = raster.0;
    let mut applied = vec![0u8; (raster.0 * raster.1 * 4) as usize];
    let folded: Vec<(&str, OwnColor)> = fold
        .iter()
        .map(|name| {
            let color = if name == "Cyan" {
                WideColor::from_srgb(tried)
            } else {
                shown
                    .inks
                    .iter()
                    .find(|ink| &ink.name == name)
                    .and_then(|ink| ink.color)
                    .expect("a folded ink has a color")
            };
            (name.as_str(), colored(name, color))
        })
        .collect();
    let band_bytes = (width * TILE_SIDE * 4) as usize;
    for (index, band) in applied.chunks_mut(band_bytes).enumerate() {
        let origin = (0, index as u32 * TILE_SIDE);
        for (tile, base) in tiles.iter().zip(&bases) {
            apply_trial(base, tile, &folded, &beneath, band, origin, width);
        }
    }
    let mut changed = shown.clone();
    changed.inks[0].color = Some(WideColor::from_srgb(tried));
    let composed = image(&document, 2, raster, &tiles, &changed);
    let differ = applied
        .chunks(4)
        .zip(composed.rgba.chunks(4))
        .position(|(one, other)| one != other);
    assert_eq!(
        differ.map(|at| (at as u32 % width, at as u32 / width)),
        None,
        "the first pixel that differs, tried {tried:?}"
    );

    assert_eq!(
        tile_region(1, raster.1 / TILE_SIDE, raster).height,
        48,
        "the last band of rows"
    );


    let hidden = all(&["Cyan", "Magenta", "Yellow", "Black", "S2"]);
    assert_eq!(trial_split(&hidden, "S1"), None);
    assert_eq!(trial_split(&all(&["Cyan"]), "S1"), None);
    let black = ShownInks {
        black: true,
        ..all(&["Cyan"])
    };
    assert_eq!(trial_split(&black, "Cyan"), None);
}




fn spot_count_pdf() -> Vec<u8> {
    let resources = format!(
        "<< /ColorSpace << /S1 {} /S2 {} /All {} >> >>",
        separation("S1", [0.0, 0.5, 1.0, 0.0]),
        separation("S2", [0.9, 0.0, 0.2, 0.1]),
        separation("All", [1.0, 1.0, 1.0, 1.0]),
    );
    let one = fill("/S1 cs 1 scn", [10.0, 10.0, 40.0, 40.0], 100.0)
        + &fill("/S2 cs 1 scn", [50.0, 50.0, 40.0, 40.0], 100.0);
    let two = fill("/S1 cs 1 scn", [10.0, 10.0, 40.0, 40.0], 100.0)
        + &fill("/All cs 1 scn", [50.0, 50.0, 40.0, 40.0], 100.0);
    pages_pdf(
        100.0,
        100.0,
        &[
            (resources.clone(), one.into_bytes()),
            (resources, two.into_bytes()),
        ],
    )
}

/// the census's count against the engine's planes. Defects: View's rule and the engine's
/// planes disagree, so a call refuses; the retry is missing.
#[test]
fn the_census_count_is_the_engines_spot_ceiling() {
    let document = Document::open(spot_count_pdf()).expect("the pages open");
    let info = document.info(&Cancel::new());
    let listed = inks(info.inks().expect("the inks"));
    let at = |page: usize, spots: Option<usize>| {
        let raster = EngineRender
            .raster(&document, page, 72)
            .expect("the raster");
        PlatesRequest {
            spots,
            ..request(page, whole(raster), 1)
        }
    };
    let process: BTreeSet<&str> = listed
        .iter()
        .filter(|ink| ink.kind == ifpdf_view_document::InkKind::Process)
        .map(|ink| ink.name.as_str())
        .collect();
    // 1. At each page's count, the inner call gives that page's spot planes.
    let mut at_count = Vec::new();
    for page in [1, 2] {
        let count = info.spot_planes(page);
        let tiles = EngineRender
            .plates_once(&document, &at(page, count))
            .unwrap_or_else(|error| panic!("page {page} at {count:?}: {error:?}"));
        let planes: BTreeSet<&str> = tiles[0]
            .plates
            .iter()
            .map(|plate| plate.name.as_str())
            .filter(|name| !process.contains(name))
            .collect();
        let spots: BTreeSet<&str> = listed
            .iter()
            .filter(|ink| ink.kind == ifpdf_view_document::InkKind::Spot && ink.on_page(page))
            .map(|ink| ink.name.as_str())
            .collect();
        assert_eq!(planes, spots, "page {page}'s spot planes at {count:?}");
        at_count.push(tiles);
    }
    // 2. Under page 1's count the inner call refuses, naming the ceiling.
    let count = info.spot_planes(1).expect("page 1's count");
    let under = Some(count - 1);
    let Err(DrawError::Refused { code, message }) =
        EngineRender.plates_once(&document, &at(1, under))
    else {
        panic!("under the count: no refusal");
    };
    assert_eq!(code, "render.limit");
    assert!(
        message.contains(&format!("spots: need {count}, limit {}", count - 1)),
        "{message}"
    );
    // 3. The call with the retry gives the plates at the count: it ran once more at `None`.
    let retried = EngineRender
        .plates(&document, &at(1, under))
        .expect("the retry");
    assert_eq!(retried, at_count[0], "the plates of the retry");
}

/// the tiles of a finer level at k 1 reduced to a level 2 or 4 times coarser
/// are the engine's own pass there at `max_k` 2 or 4, every plate, on a page whose sides are whole
/// pixels. On another, where the two rasters' tops stand a pixel or two apart, a pixel is a sample
/// away at most, for a slanted line whose edge touches no more than the corner of that sample; but
/// for the last column and the first row, in which the sides of the page end: they are whole or
/// empty in the engine's pass alone.
#[test]
fn finer_tiles_reduce_to_the_engines_own_pass() {
    for (width, height, from, ceiling) in [
        (60.0, 40.0, 288, 2),
        (60.0, 40.0, 576, 4),
        (60.0, 40.2, 288, 2),
        (60.0, 40.3, 288, 2),
        (60.0, 40.2, 576, 4),
        (60.3, 40.4, 288, 2),
        (60.3, 40.4, 576, 4),
    ] {
        let whole_sides = [width, height].iter().all(|side| side * 2.0 % 1.0 == 0.0);
        let mut content = String::from("/GS0 gs\n");
        for n in 0..12 {
            let (x, width) = (2.0 + 4.7 * f64::from(n), 0.1 + 0.11 * f64::from(n));
            content += &format!("0 0.3 1 0.1 K {width} w {x} 0 m {} {height} l S\n", x + 3.3);
        }
        content += "/S1 cs 0.8 scn 7 3 31.3 21.7 re f\n";
        content += "q 21 0 0 17 35.3 20.4 cm BI /W 4 /H 3 /CS /CMYK /BPC 8 /F /AHx ID\n";
        content += &(0..48)
            .map(|n| format!("{:02x}", n * 37 % 256))
            .collect::<String>();
        content += ">\nEI Q\n";
        let resources = format!("<< {OVERPRINT} {} >>", spots());
        let pdf = pages_pdf(width, height, &[(resources, content.into_bytes())]);
        let document = Document::open(pdf).expect("the page opens");
        let raster = |ppi| EngineRender.raster(&document, 1, ppi).expect("a raster");
        let of = |ppi, max_k| PlatesRequest {
            ppi,
            ceiling: max_k,
            ..request(1, whole(raster(ppi)), max_k)
        };
        let cache = TileCache::new(u64::MAX, None);
        let held = fetch(&cache, &EngineRender, &document, &of(from, 1)).expect("finer tiles");
        assert!(held.iter().all(|tile| tile.key.k == 1));
        let own = EngineRender
            .plates(&document, &of(144, ceiling))
            .expect("the own pass");
        let cells: Vec<(u32, u32)> = (own.iter())
            .map(|tile| (tile.key.column, tile.key.row))
            .collect();
        let layers = ifpdf_view_drawing::Drawn::default();
        let (made, _) = ifpdf_view_drawing::finer(
            &cache,
            &EngineRender,
            &document,
            (1, 144),
            &layers,
            (ceiling, false),
            (&cells, cells.len()),
        )
        .expect("the stand-ins");
        assert_eq!((made.len(), own.len()), (1, 1));
        let (made, own) = (made[0].reduce(), &own[0]);
        assert_eq!((own.key.k, made.region), (ceiling, own.region));
        assert_eq!(own.plates.len(), 5);
        assert!(
            own.plates
                .iter()
                .all(|plate| plate.samples.iter().any(|v| *v > 0))
        );
        for plate in &own.plates {
            let made = made.plate(&plate.name).expect("the plate");
            let at = format!("{width} × {height} pt, {from} ppi, {}", plate.name);
            if whole_sides {
                let pairs = made.samples.iter().zip(&plate.samples);
                assert_eq!(pairs.filter(|(a, b)| a != b).count(), 0, "{at}");
                continue;
            }
            // A sample of the pixel's, of a plate at its full 255, rounded up.
            let sample = 255u8.div_ceil(ceiling * ceiling);
            let across = own.region.width as usize;
            let rows = (made.samples.chunks(across)).zip(plate.samples.chunks(across));
            for (y, (made, own)) in rows.enumerate().skip(1) {
                for (x, (a, b)) in made.iter().zip(own).enumerate().take(across - 1) {
                    assert!(a.abs_diff(*b) <= sample, "{at}, {x}, {y}: {a} for {b}");
                }
            }
        }
    }
}

/// a rough picture of a window and the exact one after it, on one document, cache and kept
/// store: the rough tiles stand apart from the exact ones, leave no note, and the engine puts no
/// page record of theirs into the store (its `rough_window`); the exact tiles and notes are those
/// of a document never asked rough, with smoothing Off and on. What a rough tile holds is compared
/// with nothing. Defect: the request's `rough` not reaching the engine, or reaching an exact call.
#[test]
fn the_exact_picture_after_a_rough_one_is_the_engines_own() {
    use ifpdf_view_document::testing::{layers_heavy_pdf, omissions_pdf};
    let cells = [(1, 1), (2, 1), (1, 2), (2, 2)];
    for (pdf, page, ppi, noted) in [
        (omissions_pdf(), 2, 1152, true),
        (layers_heavy_pdf(), 1, 288, false),
    ] {
        for ceiling in [1, 2] {
            let pass = |rough: bool| {
                let document = Document::open(pdf.clone()).expect("the page opens");
                let raster = EngineRender.raster(&document, page, ppi).expect("a raster");
                let kept = Kept::new(&document, u64::MAX);
                let cache = TileCache::new(u64::MAX, None);
                let of = |max_k, rough| PlatesRequest {
                    ppi,
                    ceiling,
                    kept: Some(kept.clone()),
                    rough,
                    ..request(page, whole(raster), max_k)
                };
                let call = |request: &PlatesRequest| {
                    render_missing(&cache, &EngineRender, &document, request, &cells)
                        .expect("the tiles")
                        .0
                };
                let drawn = ifpdf_view_drawing::Drawn::default();
                let records = || (kept.stats().pages, kept.stats().prepared_held);
                if rough {
                    let tiles = call(&of(1, true));
                    assert_eq!(tiles.len(), cells.len());
                    assert!(tiles.iter().all(|tile| tile.key.k == ROUGH_K));
                    assert_eq!(cache.notes(&document, page, &drawn), None, "no note");
                    assert_eq!(records(), (0, 0), "page {page}: no page record");
                }
                let exact = of(ceiling, false);
                let (found, _) = lookup(&cache, &EngineRender, &document, &exact, &cells, None)
                    .expect("the lookup");
                assert!(found.is_empty(), "a rough tile taken for an exact one");
                let tiles = call(&exact);
                assert_ne!(records(), (0, 0), "page {page}: the exact call's record");
                (tiles, cache.notes(&document, page, &drawn))
            };
            let (tiles, notes) = pass(true);
            let (own, own_notes) = pass(false);
            assert!(tiles.iter().all(|tile| tile.key.k == ceiling));
            assert!(tiles == own, "page {page}, ceiling {ceiling}: the plates");
            assert_eq!(notes, own_notes, "page {page}, ceiling {ceiling}");
            assert_eq!(
                own_notes.is_some_and(|notes| !notes.omissions().is_empty()),
                noted
            );
        }
    }
}

/// every first call at a new scale takes the page's ink list from the document's store
/// (the engine's `census_hits`), the rough one, the exact one and the smoothed one, which the
/// engine draws at twice the ppi, and one under the census's spot ceiling too. Defect: a scale set
/// by `Options::resolution`, or an option of View's that changes with the scale and is part of the
/// list's key; the content is then read once more at every zoom, and every picture stays right.
#[test]
fn a_new_scale_takes_the_pages_ink_list() {
    let document = Document::open(names_pdf()).expect("names_pdf opens");
    let kept = Kept::with_cut_pages(&document, KEPT_BYTES, CUT_PAGE_BYTES);
    let mut hits = Vec::new();
    for (ppi, max_k, rough, spots) in [
        (72, 1, false, None),
        (144, 1, true, None),
        (144, 1, false, Some(2)),
        (144, 2, false, Some(2)),
        (1152, 1, true, Some(2)),
    ] {
        let raster = EngineRender.raster(&document, 1, ppi).expect("a raster");
        let request = PlatesRequest {
            ppi,
            ceiling: 2,
            kept: Some(kept.clone()),
            rough,
            spots,
            ..request(1, tile_region(0, 0, raster), max_k)
        };
        EngineRender
            .plates(&document, &request)
            .expect("the plates");
        hits.push(kept.census_hits());
    }
    assert_eq!(hits, [1, 3, 5, 7, 9]);
}

/// the engine's record of `omissions_pdf`'s six pages through the
/// window's own call: an Image and an Annotation left
/// out of pages 2 and 3, each carried by a note of its page; page 1's fill, drawn by the engine's
/// repair since its 0.5.0 (a note, no record), a DeviceN `[/All]` fill drawn as a Separation, an
/// image on a layer that is off and a clean page have none, and none of them is of a kind the
/// engine does not draw yet.
///
///
///
///
#[test]
fn the_notes_tell_what_the_engine_left_out() {
    use ifpdf_view_drawing::{Kind, RepairReason};
    let document = Document::open(ifpdf_view_document::testing::omissions_pdf()).unwrap();
    for page in 1..=6 {
        let raster = EngineRender.raster(&document, page, 72).unwrap();
        let (_, notes) = (EngineRender)
            .plates_noted(&document, &request(page, whole(raster), 1))
            .expect("the plates");
        let kinds: Vec<Kind> = notes.omissions().iter().map(|o| o.kind()).collect();
        let want: &[Kind] = match page {
            2 => &[Kind::Image],
            3 => &[Kind::Annotation],
            _ => &[],
        };
        assert_eq!(kinds, want, "page {page}: {notes:?}");
        assert!(notes.more().is_empty(), "page {page}: {notes:?}");
        for omission in notes.omissions() {
            assert!(!omission.not_drawn_yet(), "page {page}: {omission:?}");
            assert!(
                (notes.notes().iter()).any(|note| notes.carried(note)
                    && note.code() == omission.code()
                    && note.text() == omission.text()),
                "page {page}: no note carries {omission:?}"
            );
        }
        if page == 1 {
            let [repair] = notes.repairs() else {
                panic!("page 1: {notes:?}");
            };
            assert_eq!(repair.kind(), Kind::Fill, "{repair:?}");
            assert_eq!(repair.reason(), RepairReason::ColorSpace, "{repair:?}");
            assert_eq!(repair.bounds(), Some([10.0, 10.0, 90.0, 90.0]));
            assert!(
                matches!(repair.place(), (Some(_), Some(_))),
                "the operator's place: {repair:?}"
            );
            assert!(
                (notes.notes().iter()).any(|note| notes.repaired(note)),
                "no note carries {repair:?}"
            );
        }
        if page == 6 {
            assert!(notes.repairs().is_empty(), "page 6: {notes:?}");
        }
    }
}

/// the names of the layers the engine's notes on `stray_layers_pdf`'s page 1
/// are on, read from the file through the window's own call. Defects: the raw bytes of a UTF-16 name;
/// a membership dictionary, a dictionary of no type or a form called a layer.
#[test]
fn a_note_on_a_layer_has_the_layers_name() {
    use ifpdf_view_document::testing::{STRAY_NAME, stray_layers_pdf};
    let document = Document::open(stray_layers_pdf()).unwrap();
    let raster = EngineRender.raster(&document, 1, 72).unwrap();
    let (_, notes) = (EngineRender)
        .plates_noted(&document, &request(1, whole(raster), 1))
        .expect("the plates");
    let mut named: Vec<_> = (notes.notes().iter())
        .map(|note| (note.object(), note.layer()))
        .collect();
    named.sort_unstable();
    let layer = |object, name| (Some([object, 0]), name);
    assert_eq!(
        named,
        [
            layer(5, Some("Dieline")),
            layer(6, Some("Empty")),
            layer(7, Some("Off")),
            layer(8, None),
            layer(10, Some(STRAY_NAME)),
            layer(11, None),
            layer(12, None),
        ]
    );
}

/// what each note of `noted_pdf` leads to, by its stream's object and its
/// number in the page's list, through the window's own call; none of it is a repair. Defects:
/// `plates_in` dropping `preview.noted` or putting it among the repairs; a raise that words the tail
/// of the note that stands for the seventeenth operator and all after it otherwise.
#[test]
fn a_note_leads_to_the_objects_the_engine_records_for_it() {
    let document = Document::open(ifpdf_view_document::testing::noted_pdf()).unwrap();
    let square = |left: f64, bottom: f64, side: f64| [left, bottom, left + side, bottom + side];
    let squares: Vec<[f64; 4]> = (0..18)
        .map(|at| [f64::from(at % 6), f64::from(at / 6)])
        .map(|[column, row]| square(20.0 + 24.0 * column, 20.0 + 24.0 * row, 8.0))
        .collect();
    let row = |lefts: &[f64]| lefts.iter().map(|left| square(*left, 20.0, 30.0)).collect();
    let line = [60.0, 100.0, 140.0, 100.0];
    let pages: [Vec<(u32, Vec<[f64; 4]>)>; 4] = [
        vec![(7, row(&[20.0, 60.0, 100.0])), (11, row(&[140.0]))],
        vec![(8, vec![line, [30.0; 4]])],
        vec![(9, vec![line])],
        vec![(10, squares.clone()), (10, squares)],
    ];
    for (page, want) in (1..).zip(pages) {
        let raster = EngineRender.raster(&document, page, 72).unwrap();
        let (_, notes) = (EngineRender)
            .plates_noted(&document, &request(page, whole(raster), 1))
            .expect("the plates");
        let told: Vec<_> = (notes.notes().iter())
            .map(|note| {
                let (objects, more) = notes.concerned(note);
                assert!(!more, "page {page}: {note:?}");
                let bounds = objects.iter().filter_map(|object| object.bounds());
                let [number, _] = note.object().expect("the stream");
                (number, bounds.collect::<Vec<_>>())
            })
            .collect();
        assert_eq!(told, want, "page {page}: {notes:?}");
        assert!(notes.repairs().is_empty() && notes.defects().is_empty());
    }
}

/// an image lost when it is opened, under a `gs` the engine skips. The
/// call of a window it does not touch gives its repair, for the window never opened it; the call
/// of the whole page its omission, with the same operator and box, and no such repair. In their
/// union the omission stands alone. Defect: a box or an
/// operator's place the engine writes otherwise in its two sets, which would leave the object
/// both drawn and missing.
#[test]
fn a_repair_gives_way_to_the_omission_of_its_object() {
    use ifpdf_view_drawing::{Kind, PageNotes, RepairReason};
    let document = Document::open(ifpdf_view_document::testing::repairs_pdf()).unwrap();
    let raster = EngineRender.raster(&document, 1, 1152).unwrap();
    assert_eq!(raster, (1600, 1600));
    let noted = |region: Region| {
        let request = PlatesRequest {
            ppi: 1152,
            ..request(1, region, 1)
        };
        (EngineRender.plates_noted(&document, &request))
            .expect("the plates")
            .1
    };
    let state = |notes: &PageNotes| {
        (notes.repairs().iter())
            .filter(|repair| repair.reason() == RepairReason::GraphicsState)
            .cloned()
            .collect::<Vec<_>>()
    };

    let corner = noted(Region {
        x: 0,
        y: 1024,
        width: 512,
        height: 576,
    });
    assert!(corner.omissions().is_empty(), "the window: {corner:?}");
    let [repair] = &state(&corner)[..] else {
        panic!("the window: {corner:?}");
    };
    assert_eq!(repair.kind(), Kind::Image, "{repair:?}");

    let page = noted(whole(raster));
    let [omission] = page.omissions() else {
        panic!("the page: {page:?}");
    };
    assert!(state(&page).is_empty(), "the page: {page:?}");
    assert!(omission.whole(), "{omission:?}");
    assert_eq!(
        (omission.kind(), omission.place(), omission.bounds()),
        (repair.kind(), repair.place(), repair.bounds())
    );

    let mut union = corner.clone();
    assert!(union.union(&page));
    assert_eq!(union.omissions(), page.omissions());
    for defect in union.defects() {
        let reason = union.repairs()[defect.first()].reason();
        assert_eq!(
            defect.objects().is_empty(),
            reason == RepairReason::GraphicsState,
            "{reason:?}: {defect:?}"
        );
    }
}

/// the pages the engine refused before its 0.5.0 for an object it does not draw yet
/// come through the window's own call drawn, each with a record of that object: page 1's by the
/// engine's new reason id, page 2's by the warning code born with it under another reason.
/// Defects: View's code constant not the engine's (page 2's row would get the text of a defect
/// of the file), a page the engine draws now still reaching View as an error at the seam.
#[test]
fn pages_the_engine_does_not_draw_in_full_now_draw_with_a_record() {
    use ifpdf_view_drawing::{Kind, NOT_DRAWN_YET_CODE, Reason};
    let document = Document::open(ifpdf_view_document::testing::unmodeled_pdf()).unwrap();
    let noted = |page: usize| {
        let raster = EngineRender.raster(&document, page, 72).unwrap();
        let (_, notes) = (EngineRender)
            .plates_noted(&document, &request(page, whole(raster), 1))
            .unwrap_or_else(|error| panic!("page {page}: {error:?}"));
        notes
    };

    let notes = noted(1);
    let [image] = notes.omissions() else {
        panic!("page 1: {notes:?}");
    };
    assert_eq!(image.kind(), Kind::Image, "{image:?}");
    assert_eq!(image.reason(), Reason::Unmodeled, "{image:?}");
    assert!(image.not_drawn_yet(), "{image:?}");
    assert_eq!(image.bounds(), Some([50.0, 10.0, 90.0, 50.0]));

    let notes = noted(2);
    let [annotation] = notes.omissions() else {
        panic!("page 2: {notes:?}");
    };
    assert_eq!(annotation.kind(), Kind::Annotation, "{annotation:?}");
    assert_eq!(annotation.reason(), Reason::Unmodeled, "{annotation:?}");
    assert_eq!(annotation.code(), NOT_DRAWN_YET_CODE, "{annotation:?}");
    assert!(annotation.not_drawn_yet(), "{annotation:?}");
    assert!(
        (notes.notes().iter()).any(|note| notes.carried(note) && note.code() == NOT_DRAWN_YET_CODE),
        "page 2: no note carries the record: {notes:?}"
    );
}



fn turned_shading_pdf() -> Vec<u8> {
    let resources = "<< /Shading << /B << /ShadingType 2 /Coords [0 0 576 576] \
         /ColorSpace /DeviceCMYK /BBox [100 60 420 566] /Extend [true true] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0 0] /C1 [0 1 0.5 0] /N 1 >> \
         >> >> >>";
    let content = "q 100 100 m 300 560 l 500 90 l h W n 0.8 0.6 -0.6 0.8 200 -100 cm /B sh Q";
    pages_pdf(576.0, 576.0, &[(resources.into(), content.into())])
}





#[test]
fn the_tiles_of_a_turned_shading_are_the_whole_page() {
    let document = Document::open(turned_shading_pdf()).expect("the document opens");
    let ppi = 144;
    let raster = EngineRender
        .raster(&document, 1, ppi)
        .expect("the page's raster");
    let of = |region| PlatesRequest {
        ppi,
        ..request(1, region, 1)
    };
    let page = EngineRender
        .plates_threads(&document, &of(whole(raster)), 2)
        .expect("the whole page");
    assert!(
        (page.iter().flat_map(|tile| &tile.plates))
            .any(|plate| plate.samples.iter().any(|v| *v > 0)),
        "the shading is drawn"
    );
    for tile in &page {
        let own = EngineRender
            .plates(&document, &of(tile.region))
            .expect("the tile");
        assert!(
            own.as_slice() == std::slice::from_ref(tile),
            "the tile at {:?} is not that place of the page",
            tile.region
        );
    }
}

/// Straight lines with `/SA true`, along the page and across it, 0.3, 0.7 and 1.5 pt wide, at places
/// off the pixels; at 96 ppi one of 1.5 pt each way lies on the border of two tiles, and the
/// page's height is not a whole number of pixels.
fn straight_lines_pdf() -> Vec<u8> {
    let mut content = String::from("/GS0 gs 0 0 0 1 K\n");
    for (n, width) in (0_u8..).zip([0.3, 0.7, 1.5]) {
        let n = f64::from(n);
        content += &format!("{width} w\n");
        for at in [31.2 + 23.4 * n, 211.1 + 23.7 * n] {
            content += &format!("10 {at} m 390 {at} l S\n");
        }
        for at in [40.3 + 37.9 * n, 230.6 + 41.3 * n] {
            content += &format!("{at} 10 m {at} 290 l S\n");
        }
    }
    // 256 pixels are 192 pt.
    content += &format!("10 {0} m 390 {0} l S 192 10 m 192 290 l S\n", 300.3 - 192.0);
    let resources = "<< /ExtGState << /GS0 << /Type /ExtGState /SA true >> >> >>";
    pages_pdf(400.0, 300.3, &[(resources.into(), content.into())])
}




#[test]
fn the_tiles_of_straight_lines_are_the_whole_page() {
    let document = Document::open(straight_lines_pdf()).expect("the document opens");
    let ppi = 96;
    let raster = EngineRender
        .raster(&document, 1, ppi)
        .expect("the page's raster");
    for k in [2, 4] {
        let of = |region| PlatesRequest {
            ppi,
            ..request(1, region, k)
        };
        let page = EngineRender
            .plates_threads(&document, &of(whole(raster)), 2)
            .expect("the whole page");
        assert!(page.len() > 4 && page.iter().all(|tile| tile.key.k == k));
        // The lines are placed: across them, off the other lines, a pixel is full or empty.
        for (x, y) in (0..raster.1)
            .map(|y| (30, y))
            .chain((0..raster.0).map(|x| (x, 30)))
        {
            let ink = plate(&page, "Black", x, y);
            assert!(matches!(ink, 0 | 255), "{ink} at {x}, {y}, k {k}");
        }
        for tile in &page {
            let own = EngineRender
                .plates(&document, &of(tile.region))
                .expect("the tile");
            assert!(
                own.as_slice() == std::slice::from_ref(tile),
                "the tile at {:?} is not that place of the page, k {k}",
                tile.region
            );
        }
    }
}

/// What the color walk tells of each page. One with a group or a profile to tell of is a page the
/// information lets have it.
fn walked(document: &Document) -> BTreeMap<u32, PageColors> {
    let info = document.info(&Cancel::new());
    let walk = document.color_walk(&info).expect("a report");
    let ended = Mutex::new(BTreeMap::new());
    walk.walk(walk.pages(), 1, &WalkStop::default(), &|page, end| {
        let WalkEnd::Walked(colors) = end else {
            panic!("page {page}: {end:?}");
        };
        let has = colors.in_rgb_group || colors.in_gray_group || !colors.profiles.is_empty();
        assert!(
            !has || walk.chosen().contains(&page),
            "page {page} not chosen"
        );
        ended.lock().expect("no panic").insert(page, colors);
    });
    ended.into_inner().expect("no panic")
}

/// The plates of a page with ink on them.
fn inked(document: &Document, page: usize) -> BTreeMap<String, Vec<u8>> {
    let raster = EngineRender.raster(document, page, 72).expect("the raster");
    let tiles = EngineRender.plates(document, &request(page, whole(raster), 1));
    let [tile] = &tiles.expect("the plates")[..] else {
        panic!("a page of one tile");
    };
    (tile.plates.iter())
        .filter(|plate| plate.samples.iter().any(|sample| *sample != 0))
        .map(|plate| (plate.name.clone(), plate.samples.to_vec()))
        .collect()
}

/// the inks in use are those with something on their plates, by
/// each profile the plates are drawn in: the built-in one, the file's own, and the built-in one
/// where the file's own is refused. Defect: the information asked for other plates than those drawn,
/// which hides an ink that is on its plate.
#[test]
fn the_inks_in_use_are_those_of_the_plates() {
    let fields = |paints: &[&str]| -> String {
        let field = |(at, paint)| format!("{paint} {} 10 20 80 re f\n", 5 + 30 * at);
        paints.iter().enumerate().map(field).collect()
    };
    let whites = page_pdf(
        "",
        "/Resources << /ColorSpace << /G [/CalGray << /WhitePoint [0.9505 1 1.089] >>] >> >>",
        &fields(&["1 1 1 rg", "/G cs 1 sc", "0 0 0 1 k"]),
        &[],
    );
    let printed = |profile: &[u8], group: &str, paints: &[&str]| {
        page_pdf(
            "/OutputIntents [<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier \
             (Custom) /DestOutputProfile 5 0 R >>]",
            &format!("{group} /Resources << /ColorSpace << /I [/ICCBased 5 0 R] >> >>"),
            &fields(paints),
            &[("/N 4", Some(profile))],
        )
    };
    let own = cmyk_profile("The plates of the list");
    let mut refused = cmyk_profile("The list, refused");
    // The first is the tag table's: the signatures stand before the data.
    let tag = refused.windows(4).position(|name| name == b"B2A0");
    refused[tag.expect("the tag")..][..4].copy_from_slice(b"none");
    let black = "/I cs 0 0 0 1 sc";
    let group = "/Group << /S /Transparency /CS [/ICCBased 5 0 R] >>";
    for (what, pdf, expected) in [
        ("the built-in profile", whites, &["Black"][..]),
        (
            "the file's own profile",
            printed(&own, group, &["0 g", black]),
            &["Black"],
        ),
        (
            "the file's own profile, refused",
            printed(&refused, "", &[black]),
            &["Black", "Cyan", "Magenta", "Yellow"],
        ),
    ] {
        let document = Document::open(pdf).expect(what);
        let info = EngineRender.info(&document, &Cancel::new());
        let used = info.document_inks.iter().filter(|ink| ink.on_page(1));
        let used: BTreeSet<&str> = used.map(|ink| ink.name.as_str()).collect();
        let drawn = inked(&document, 1);
        assert_eq!(used, drawn.keys().map(String::as_str).collect(), "{what}");
        assert!(used.iter().eq(expected), "{what}: {used:?}");
    }
}

/// Whether two pages have the same plates. One level of 255 is no change: a group with a space is
/// converted from samples of 8 bits, an object from its own numbers.
fn same(one: &BTreeMap<String, Vec<u8>>, other: &BTreeMap<String, Vec<u8>>) -> bool {
    one.keys().eq(other.keys())
        && (one.values().flatten().zip(other.values().flatten())).all(|(a, b)| a.abs_diff(*b) <= 1)
}

/// the walk names a page for its groups exactly where the
/// plates differ from those of its twin, the same page whose groups have no space. ISO 32000-2,
/// 11.6.6, Table 145.
#[test]
fn a_group_is_told_where_it_changes_the_plates() {
    /// What the space does to the plates.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Space {
        Nothing,
        Changes,
        /// The page has no ink at all.
        TakesAll,
    }
    use Space::{Changes, Nothing, TakesAll};
    // Black alone beside a tone of four inks.
    const INKED: &str = "0 0 0 1 k 0 0 60 100 re f 0.6 0.4 0.4 0.3 k 60 0 60 100 re f";
    const RGB: &str = "/CS /DeviceRGB";
    const NESTED: &str = "<< /XObject << /In 3 0 R /Plain 4 0 R >> >>";
    let separate = separation("Spot", [0.0, 0.6, 0.9, 0.0]);
    let black = separation("Black", [0.0, 0.0, 0.0, 1.0]);
    let spots = format!("<< /ColorSpace << /Spot {separate} /K {black} >> >>");
    let of_spot = format!("/CS {separate}");
    // The space of the page's group, that of the form's, whether the form is isolated, the form's
    // resources and content, what the page paints.
    type Row<'a> = (&'a str, &'a str, bool, &'a str, &'a str, &'a str, Space);
    let gray = "/CS /DeviceGray";
    let named = "/ColorSpace /DeviceRGB";
    let lab = "/CS [/Lab << /WhitePoint [0.9642 1 0.8249] >>]";
    let of_lab_data = "/CS [/ICCBased 5 0 R]";
    let mut profile = cmyk_profile("Lab data");
    profile[16..20].copy_from_slice(b"Lab ");
    let rows: &[Row] = &[
        ("", RGB, true, "<< >>", INKED, "/F Do", Changes),
        ("", RGB, false, "<< >>", INKED, "/F Do", Nothing),
        (RGB, "", true, "<< >>", INKED, "/F Do", Changes),
        ("", RGB, true, NESTED, "/In Do", "/F Do", Changes),
        ("", gray, true, "<< >>", INKED, "/F Do", Changes),
        (
            "",
            RGB,
            true,
            "<< >>",
            "0 g 0 0 60 100 re f",
            "/F Do",
            Changes,
        ),
        (
            "",
            gray,
            true,
            "<< >>",
            "0 g 0 0 60 100 re f",
            "/F Do",
            Nothing,
        ),
        (
            "",
            RGB,
            true,
            "<< >>",
            "1 0 0 rg 0 0 60 100 re f",
            "/F Do",
            Nothing,
        ),
        (
            "",
            RGB,
            true,
            &spots,
            "/Spot cs 1 scn 0 0 60 100 re f",
            "/F Do",
            Nothing,
        ),
        (
            "",
            RGB,
            true,
            &spots,
            "/K cs 1 scn 0 0 60 100 re f",
            "/F Do",
            Changes,
        ),
        (
            "",
            RGB,
            true,
            NESTED,
            "/Plain Do",
            "/Plain Do 1 0 0 1 60 0 cm /F Do",
            Changes,
        ),
        ("", named, true, "<< >>", INKED, "/F Do", Changes),
        (named, "", true, "<< >>", INKED, "/F Do", Changes),
        ("", lab, true, "<< >>", INKED, "/F Do", Nothing),
        ("", of_lab_data, true, "<< >>", INKED, "/F Do", TakesAll),
        ("", &of_spot, true, "<< >>", INKED, "/F Do", TakesAll),
    ];
    let made = |spaces: bool| {
        let space = |space: &str| {
            if spaces {
                space.to_owned()
            } else {
                String::new()
            }
        };
        let mut objects = vec![
            form(
                &format!(
                    "/Group << /S /Transparency /I true {} >>",
                    space("/CS /DeviceCMYK")
                ),
                "<< >>",
                INKED,
            ),
            form("", "<< >>", INKED),
            icc_stream(&profile),
        ];
        let mut pages = Vec::new();
        for (at, (page, own, isolated, resources, inside, content, _)) in rows.iter().enumerate() {
            let own = space(own);
            let group = format!("/Group << /S /Transparency /I {isolated} {own} >>");
            objects.push(form(&group, resources, inside));
            pages.push([
                format!("/Group << /S /Transparency {} >>", space(page)),
                format!("<< /XObject << /F {} 0 R /Plain 4 0 R >> >>", 6 + at),
                (*content).to_owned(),
            ]);
        }
        Document::open(objects_pages_pdf("", objects, &pages)).expect("the pages open")
    };
    let (document, twin) = (made(true), made(false));
    let told = walked(&document);
    for (page, row) in (1..).zip(rows) {
        let (own, other) = (inked(&document, page), inked(&twin, page));
        assert!(!other.is_empty(), "page {page} has ink without its spaces");
        let found = match own.is_empty() {
            true => TakesAll,
            false if same(&own, &other) => Nothing,
            false => Changes,
        };
        assert_eq!(found, row.6, "page {page}: {row:?}");
        let named = (told.get(&(page as u32)))
            .is_some_and(|colors| colors.in_rgb_group || colors.in_gray_group);
        assert_eq!(named, found == Changes, "page {page}: {row:?}");
    }
}


#[test]
fn the_profiles_of_the_walk_are_those_of_the_drawing() {
    let own = ["Of a spot ink", "Of a group", "Of an image"].map(cmyk_profile);
    let [_, _, of_image] = &own;
    let mut objects: Vec<_> = own.iter().map(|profile| icc_stream(profile)).collect();
    objects.push(form(
        "/Group << /S /Transparency /I true /CS [/ICCBased 4 0 R] >>",
        "<< >>",
        "0.2 0.4 0.6 0.1 k 0 0 60 60 re f",
    ));
    objects.push(jpeg2000(4, &Jp2Color::Profile(of_image.clone()), 0));
    let spot = "<< /ColorSpace << /S [/Separation /Spot [/ICCBased 3 0 R] << /FunctionType 2 \
                /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0.6 0.9 0] /N 1 >>] >> >>";
    let pages = [
        ["", spot, "/S cs 1 scn 0 0 60 60 re f"],
        ["", "<< /XObject << /F 6 0 R >> >>", "/F Do"],
        [
            "",
            "<< /XObject << /I 7 0 R >> >>",
            "q 60 0 0 60 0 0 cm /I Do Q",
        ],
    ]
    .map(|page| page.map(String::from));
    let mask = inner_profile_pdf(&cmyk_profile("Of a soft mask"), true);
    for (pdf, has) in [
        (objects_pages_pdf("", objects, &pages), true),
        (mask, false),
    ] {
        let document = Document::open(pdf).expect("the pages open");
        let told = walked(&document);
        for page in 1..=document.page_count() {
            let raster = EngineRender
                .raster(&document, page, 72)
                .expect("the raster");
            let (_, notes) = EngineRender
                .plates_noted(&document, &request(page, whole(raster), 1))
                .expect("the plates");
            let drawn: BTreeSet<_> = notes.profiles().iter().map(|own| own.sha256).collect();
            let found = (told.get(&(page as u32)).iter())
                .flat_map(|colors| colors.profiles.iter().map(|own| own.sha256))
                .collect();
            assert_eq!(drawn, found, "page {page}");
            assert_eq!(!drawn.is_empty(), has, "page {page}");
        }
    }
}
