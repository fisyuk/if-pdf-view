//! The even edge where inks end, one alone or several together,
//! on the engine: the
//! composite of plates smoothed k × k against the same page made at k × the ppi with one sample a
//! pixel and averaged after the color, and against the same plates composed without the rule.

use ifpdf_host::Cancel;
use ifpdf_preview::PreviewOptions;
use ifpdf_view_document::Document;
use ifpdf_view_document::testing::{pages_pdf, separation};
use ifpdf_view_drawing::{
    Beneath, Covered, Drawn, EngineRender, InkKind, Overlay, PlatesRequest, ROUGH_K, Region,
    Render, ShownInk, ShownInks, Substrate, SubstrateKind, Tile, WideColor, cover, even_covered,
    on_substrate, shaded, simulate,
};

const PPI: u32 = 72;
/// The page's sides, points and pixels: 2 × 2 tiles of 256.
const SIDE: u32 = 400;
/// Overprint, so that a fill leaves the plates it does not name (ISO 32000-2:2020, 8.6.7).
const OVERPRINT: &str = "/GS0 gs\n";
const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];



fn page(content: &str, objects: &str) -> Document {
    let resources = format!(
        "<< /ColorSpace << /S1 {} /W {} >> /ExtGState << /GS0 << /OP true /op true /OPM 1 >> /GS1 << /OP false /op false >> >> \
         {objects} >>",
        separation("S1", [0.0, 0.5, 1.0, 0.0]),
        separation("White", [0.0; 4])
    );
    let side = SIDE as f32;
    let pdf = pages_pdf(side, side, &[(resources, content.as_bytes().to_vec())]);
    Document::open(pdf).expect("the page opens")
}

/// The wedge filled with each of `paints`: its edges slanted, a flat and a steep one across the
/// border of two tiles in a row, both others across that of two in a column.
fn wedge(paints: &[&str]) -> String {
    let fill = |paint: &&str| format!("{paint} 30 60 m 300 95 l 220 380 l h f\n");
    OVERPRINT.to_owned() + &paints.iter().map(fill).collect::<String>()
}

/// The page's tiles at `ppi` with `k` samples a side of a pixel.
fn tiles(document: &Document, ppi: u32, k: u8, rough: bool) -> Vec<Tile> {
    let raster = EngineRender.raster(document, 1, ppi).expect("the raster");
    let side = SIDE * ppi / PPI;
    assert_eq!(raster, (side, side));
    let request = PlatesRequest {
        page: 1,
        ppi,
        region: Region {
            x: 0,
            y: 0,
            width: side,
            height: side,
        },
        max_k: k,
        kept: None,
        cancel: Cancel::new(),
        drawn: Drawn::default(),
        spots: None,
        ceiling: k,
        rough,
    };
    let tiles = EngineRender.plates(document, &request).expect("the plates");
    let of = if rough { ROUGH_K } else { k };
    let tile = |mut tile: Tile| {
        assert!(rough || tile.key.k == k, "the k of a tile");
        // The key a cache gives a rough tile.
        tile.key.k = of;
        tile
    };
    tiles.into_iter().map(tile).collect()
}

/// `tiles` as one tile of the whole page.
fn joined(tiles: &[Tile]) -> Tile {
    let side = SIDE as usize;
    let plates = (tiles[0].plates.iter())
        .map(|plate| {
            let mut samples = vec![0; side * side];
            for tile in tiles {
                let of = tile.plate(&plate.name).expect("a plate of every tile");
                for (at, v) in of.samples.iter().enumerate() {
                    samples[place(tile, at, side)] = *v;
                }
            }
            plate.like(samples)
        })
        .collect();
    Tile {
        key: tiles[0].key,
        region: Region {
            x: 0,
            y: 0,
            width: SIDE,
            height: SIDE,
        },
        plates,
        lines: None,
        ring: None,
        free: false,
    }
}

/// The place on a page `side` pixels wide of a tile's pixel.
fn place(tile: &Tile, at: usize, side: usize) -> usize {
    let (region, width) = (tile.region, tile.region.width as usize);
    (region.y as usize + at / width) * side + region.x as usize + at % width
}

fn shown(names: &[&str]) -> ShownInks {
    let ink = |name: &&str| ShownInk {
        name: (*name).to_string(),
        color: None,
        kind: InkKind::Normal,
        opacity: 0,
    };
    ShownInks {
        inks: names.iter().map(ink).collect(),
        black: false,
        back: false,
        substrate: Substrate::default(),
        overlay: Overlay::Simple,
    }
}

/// `names` over an opaque White, on a brown board.
fn over_white(names: &[&str]) -> ShownInks {
    let mut shown = shown(&[&["White"], names].concat());
    shown.inks[0].kind = InkKind::Opaque;
    shown.inks[0].opacity = InkKind::Opaque.opacity();
    shown.substrate = Substrate {
        kind: SubstrateKind::Paper,
        color: [181, 137, 94],
    };
    shown
}

/// The simple mode's composite of `tile` on its substrate.
fn simple(document: &Document, tile: &Tile, shown: &ShownInks) -> Vec<u16> {
    let covered = cover(tile, shown);
    let laid = covered.as_ref().map_or(tile, Covered::tile);
    let composite = EngineRender.composite(document, laid, shown);
    let mut rgba = composite.expect("the composite").rgba;
    let beneath = Beneath {
        share: covered.as_ref().and_then(Covered::share),
        substrate: &shown.substrate,
        back: shown.back,
    };
    on_substrate(&mut rgba, tile.region, &beneath);
    even_covered(&mut rgba, tile, covered.as_ref(), shown);
    rgba
}

/// The colors, in words, of a page `side` pixels wide composed of `tiles`, covered and laid on the substrate
/// as the view does.
fn colors(document: &Document, tiles: &[Tile], shown: &ShownInks, side: u32) -> Vec<[u16; 3]> {
    let side = side as usize;
    let mut out = vec![[0; 3]; side * side];
    for tile in tiles {
        let simulated = simulate(&EngineRender, document, tile, shown).expect("the composite");
        let rgba = simulated.map_or_else(|| simple(document, tile, shown), |of| of.rgba);
        for (at, [r, g, b, _]) in rgba.as_chunks::<4>().0.iter().enumerate() {
            out[place(tile, at, side)] = [*r, *g, *b];
        }
    }
    out
}

/// `tiles` under another k: their samples composed as if taken at it.
fn at_k(tiles: &[Tile], k: u8) -> Vec<Tile> {
    let mut tiles = tiles.to_vec();
    tiles.iter_mut().for_each(|tile| tile.key.k = k);
    tiles
}

/// The page made at `k` × the ppi, one sample a pixel, each k × k of its colors averaged: in words,
/// and as each is shown, in sRGB.
fn averaged(document: &Document, shown: &ShownInks, k: u8) -> (Vec<[u16; 3]>, Vec<[u8; 3]>) {
    let by = u32::from(k);
    let fine = tiles(document, PPI * by, 1, false);
    let words = colors(document, &fine, shown, SIDE * by);
    let seen = srgb(&words);
    let (side, k) = (SIDE as usize, usize::from(k));
    let mean = |of: &dyn Fn(usize) -> usize, at: usize| {
        let first = (at / side * side * k + at % side) * k;
        let block = (0..k * k).map(|i| of(first + i / k * side * k + i % k));
        (block.sum::<usize>() + k * k / 2) / (k * k)
    };
    let word = |at, c: usize| mean(&|i| usize::from(words[i][c]), at) as u16;
    let byte = |at, c: usize| mean(&|i| usize::from(seen[i][c]), at) as u8;
    (0..side * side)
        .map(|at| {
            let channels = [0, 1, 2];
            (channels.map(|c| word(at, c)), channels.map(|c| byte(at, c)))
        })
        .unzip()
}

/// The words `colors` as they are shown.
fn srgb(colors: &[[u16; 3]]) -> Vec<[u8; 3]> {
    let shown = colors.iter().map(|words| WideColor::new(*words).srgb());
    shown.collect()
}

/// The largest difference of a channel, in levels of 255, a part of one counted whole.
fn apart(one: [u16; 3], other: [u16; 3]) -> u16 {
    let [r, g, b] = [0, 1, 2].map(|c: usize| one[c].abs_diff(other[c]));
    r.max(g).max(b).div_ceil(257)
}

/// The largest difference of a channel of two colors as they are shown.
fn seen_apart(one: [u8; 3], other: [u8; 3]) -> u8 {
    let [r, g, b] = [0, 1, 2].map(|c: usize| one[c].abs_diff(other[c]));
    r.max(g).max(b)
}

/// The engine's own picture of the page at `k`, without the rule of the edges. It lays spot inks
/// otherwise than View, but the colors of the test that takes this are the same by both.
fn engines(document: &Document, k: u8) -> Vec<[u8; 3]> {
    let engine = document.engine().expect("a PDF");
    let page = engine.page(1).expect("page 1").expect("page 1");
    let mut render = ifpdf_render::Options::new(PPI);
    render.resolution = None;
    render.page_box = ifpdf_model::BoxKind::Crop;
    let options = PreviewOptions {
        render,
        ..PreviewOptions::default()
    };
    let preview = ifpdf_preview::preview_max_k(engine, &page, &options, k);
    let preview = preview.expect("the preview");
    assert_eq!((preview.width, preview.height, preview.k), (SIDE, SIDE, k));
    preview.rgb.as_chunks::<3>().0.to_vec()
}

/// How far off the average the worst pixel of the wedge of several inks was before the rule, or
/// farther, as it is shown; with it, in words, at most a rounding of the mix and one of the average.
const WAS: u8 = 24;
const IS: u16 = 1;

/// The wedge's corners on the raster. Within two pixels of one the wedge is narrower than the
/// neighbors stand apart, and no pair has a side whole.
const CORNERS: [[usize; 2]; 3] = [[30, 340], [300, 305], [220, 20]];

/// The page's edges by the rule, composed in one piece, lie [`IS`] off the average at most, where
/// they lay `floor` off or more before it; at the wedge's corners no pixel lies farther than then.
fn evened(document: &Document, own: &[Tile], shown: &ShownInks, floor: u8) {
    let k = own[0].key.k;
    let (goal, seen) = averaged(document, shown, k);
    let before = colors(document, &at_k(own, 1), shown, SIDE);
    let shown_before = srgb(&before);
    let after = colors(document, &[joined(own)], shown, SIDE);
    let (mut was, mut is) = (0, 0);
    for (at, goal) in goal.iter().enumerate() {
        let place = [at % SIDE as usize, at / SIDE as usize];
        let (old, new) = (apart(before[at], *goal), apart(after[at], *goal));
        let near = |c: &[usize; 2]| c[0].abs_diff(place[0]) <= 2 && c[1].abs_diff(place[1]) <= 2;
        if CORNERS.iter().any(near) {
            assert!(new <= old, "k {k}: {new} off, {old} before, at {place:?}");
        } else {
            let old = seen_apart(shown_before[at], seen[at]);
            (was, is) = (was.max(old), is.max(new));
        }
    }
    eprintln!("k {k}: {was} off before the rule, {is} with it");
    assert!(
        was >= floor && is <= IS,
        "k {k}: {was} off before the rule, {is} with it"
    );
}

/// Test 1: the edges of two solid inks are those of the page made at k × and averaged.
/// Defect: the color made of the averaged plates, ink by ink.
#[test]
fn an_edge_of_two_solid_inks_is_the_average() {
    let document = page(&wedge(&["0 1 1 0 k"]), "");
    for k in [4, 2] {
        let own = tiles(&document, PPI, k, false);
        evened(&document, &own, &shown(&PROCESS), WAS);
    }
}

/// One ink alone: the wedge in Cyan by the rule at both k, and 96 strokes of Black 2 pixels wide, at
/// every angle, whose cut pixels lie 2 levels off the average at most in the mean.
/// Defects: an ink alone left out; a share rounded unlike the engine; a sign that asks a side to go
/// on past the neighbor, which leaves text uneven.
#[test]
fn an_edge_of_one_ink_alone_is_the_average() {
    let document = page(&wedge(&["1 0 0 0 k"]), "");
    for k in [4, 2] {
        let own = tiles(&document, PPI, k, false);
        evened(&document, &own, &shown(&["Cyan"]), 60);
    }

    let stroke = |at: u32| {
        let (x, y) = (
            f64::from(at % 12) * 33.0 + 18.0,
            f64::from(at / 12) * 49.0 + 28.0,
        );
        let (sin, cos) = (f64::from(at) * std::f64::consts::PI / 96.0).sin_cos();
        let end = |side: f64| format!("{:.3} {:.3}", x + side * cos, y + side * sin);
        format!("{} m {} l S\n", end(-14.0), end(14.0))
    };
    let content = String::from("0 0 0 1 K 2 w\n") + &(0..96).map(stroke).collect::<String>();
    let document = page(&content, "");
    let own = joined(&tiles(&document, PPI, 4, false));
    let black = shown(&["Black"]);
    let (goal, _) = averaged(&document, &black, 4);
    let samples = &own.plate("Black").expect("Black").samples;
    let cut: Vec<usize> = (0..goal.len())
        .filter(|at| (1..255).contains(&samples[*at]))
        .collect();
    let mean = |own: Tile| {
        let ours = colors(&document, &[own], &black, SIDE);
        let off = cut.iter().map(|at| f64::from(apart(ours[*at], goal[*at])));
        off.sum::<f64>() / cut.len() as f64
    };
    let was = mean(at_k(std::slice::from_ref(&own), 1).remove(0));
    let is = mean(own.clone());
    eprintln!("{} cut pixels: {was:.2} off before, {is:.2} now", cut.len());
    assert!(
        was > 8.0 && is <= 2.0,
        "{was} off before the rule, {is} with it"
    );
}

/// Test 2: three inks, one a spot ink; two of them with an ink switched off whose own edge runs
/// through the same pixels, which keeps them as before while it is shown; two inks against two
/// others. Defects: a hidden ink read, an ink that ends elsewhere not read, an edge taken for one
/// against paper only.
#[test]
fn the_shown_inks_that_end_together_are_even() {
    let every = ["Cyan", "Magenta", "Yellow", "Black", "S1"];
    let document = page(&wedge(&["0 1 1 0 k", "/S1 cs 1 scn"]), "");
    let own = tiles(&document, PPI, 4, false);
    evened(&document, &own, &shown(&every), WAS);

    // Black ends half a pixel below the wedge's lower left edge.
    let content = wedge(&["0 1 1 0 k"]) + "0 0 0 1 k 30 60.5 m 220 380.5 l 0 380 l h f\n";
    let document = page(&content, "");
    let own = tiles(&document, PPI, 4, false);
    let two = shown(&["Magenta", "Yellow"]);
    evened(&document, &own, &two, WAS);
    let plate = |name: &str| joined(&own).plate(name).expect("a plate").samples.clone();
    let (red, black) = (plate("Magenta"), plate("Black"));
    let three = shown(&["Magenta", "Yellow", "Black"]);
    let before = colors(&document, &at_k(&own, 1), &three, SIDE);
    let after = colors(&document, &own, &three, SIDE);
    // Cut by both edges, less those where one ink ends exactly as the other begins.
    let cut = |v: u8| (1..255).contains(&v);
    let apart = |at: &usize| cut(red[*at]) && cut(black[*at]) && red[*at] != 255 - black[*at];
    let both: Vec<usize> = (0..red.len()).filter(apart).collect();
    assert!(both.len() > 100, "{} pixels cut by both edges", both.len());
    for at in both {
        assert_eq!(after[at], before[at], "pixel {at}");
    }

    let content = "0 0 1 0 k 0 0 400 400 re f /GS0 gs /S1 cs 1 scn 0 0 400 400 re f /GS1 gs \
                   1 1 0 0 k 30 60 m 300 95 l 220 380 l h f\n";
    let document = page(content, "");
    let own = tiles(&document, PPI, 4, false);
    let inside = 250 * SIDE as usize + 190;
    let at = |name: &str| joined(&own).plate(name).expect("a plate").samples[inside];
    assert_eq!(every.map(at), [255, 255, 0, 0, 0], "the wedge knocks out");
    evened(&document, &own, &shown(&every), WAS);
}

/// An image of `width` × `height` samples of `space`, `components` each, a sample a pixel, its
/// lower left corner at `at`.
fn image(at: [u32; 2], (width, height): (u32, u32), space: &str, samples: &[u8]) -> String {
    let hex: String = samples.iter().map(|v| format!("{v:02x}")).collect();
    format!(
        "q {width} 0 0 {height} {} {} cm BI /W {width} /H {height} /CS /{space} /BPC 8 /F /AHx ID\n\
         {hex}>\nEI Q\n",
        at[0], at[1]
    )
}

/// Test 3: a flat tint of two inks, slanted edges and all, a shade of them from 0 to 100 % over
/// 300 pixels and over 48, an image of four inks that rise and fall together and a gray one, both
/// with a hard outline: the same tiles composed without the rule, byte for byte, but for at most 10
/// of the gray image's 9,600 pixels, which hold whole samples of two of its own.
/// Defects: sides a soft shape reaches, a shade beside its own straight end taken for cut, an ink
/// alone taken for one that ends wherever it is in proportion with itself.
#[test]
fn tints_shades_and_images_stay() {
    // Soft shapes, a hard outline and grain: the inks of a photograph, each its share of the
    // darkness and a grain of its own.
    let mut seed = 1u32;
    let mut grain = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        f64::from((seed >> 16) % 13) - 6.0
    };
    let (mut four, mut gray) = (Vec::new(), Vec::new());
    for at in 0..120 * 80 {
        let (x, y) = (f64::from(at % 120), f64::from(at / 120));
        let soft = 60.0 + 50.0 * (x / 5.0).sin() * (y / 7.0).cos();
        let outline = (x - 60.0).hypot(y - 40.0) < 30.0 + 4.0 * (x / 3.0).sin();
        let dark = if outline {
            250.0 - soft / 4.0
        } else {
            soft / 2.0
        };
        gray.push((dark + grain()) as u8);
        for share in [0.9, 1.0, 0.8, 0.6] {
            four.push((dark * share + grain()) as u8);
        }
    }
    let shade = |name: &str, x: u32, long: u32| {
        format!(
            "/{name} << /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [{x} 0 {} 0] \
             /Function << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 1 0] /N 1 >> >>",
            x + long
        )
    };
    let shades = format!(
        "/Shading << {} {} >>",
        shade("Long", 20, 300),
        shade("Short", 340, 48)
    );
    let content = String::from("0 0.6 0.7 0 k 30 20 m 370 35 l 200 100 l h f\n")
        + "q 20 120 300 40 re W n /Long sh Q q 340 120 48 40 re W n /Short sh Q\n"
        + &image([20, 200], (120, 80), "CMYK", &four)
        + &image([200, 200], (120, 80), "G", &gray);
    let document = page(&content, &shades);
    let own = tiles(&document, PPI, 4, false);
    let ours = colors(&document, &own, &shown(&PROCESS), SIDE);
    let plain = colors(&document, &at_k(&own, 1), &shown(&PROCESS), SIDE);
    let side = SIDE as usize;
    let differ = (0..ours.len()).filter(|at| ours[*at] != plain[*at]);
    // The gray image's own pixels, from the top: 200 pt up, 80 high.
    let (gray, rest): (Vec<_>, Vec<_>) = (differ.map(|at| (at % side, at / side)))
        .partition(|(x, y)| (200..320).contains(x) && (120..200).contains(y));
    eprintln!("{} pixels of the gray image differ", gray.len());
    assert_eq!(rest.first(), None, "the first pixel that differs");
    assert!(gray.len() <= 10, "{} of the gray image", gray.len());
}

/// Test 4: the wedge cut by the borders of tiles without a ring, as those made of others are. Such
/// a composite has its own tile alone, so a pixel at a border has only the pair along it: by the
/// rule or as before, and never farther from the page made at k × and averaged than before; every
/// other pixel is as in one piece.
/// Defect: a pair read past the tile's border.
#[test]
fn a_tile_border_never_worsens_an_edge() {
    let document = page(&wedge(&["0 1 1 0 k"]), "");
    let own = tiles(&document, PPI, 4, false);
    assert_eq!(own.len(), 4, "2 × 2 tiles");
    let shown = shown(&PROCESS);
    let (goal, _) = averaged(&document, &shown, 4);
    let whole = colors(&document, &[joined(&own)], &shown, SIDE);
    let before = colors(&document, &at_k(&own, 1), &shown, SIDE);
    let cut = colors(&document, &own, &shown, SIDE);
    let side = SIDE as usize;
    let (mut ruled, mut kept) = (0, 0);
    for at in 0..cut.len() {
        let (x, y) = (at % side, at / side);
        if ![x, y].iter().any(|v| [255, 256].contains(v)) {
            assert_eq!(cut[at], whole[at], "off the borders, at {x}, {y}");
            continue;
        }
        let (now, was) = (apart(cut[at], goal[at]), apart(before[at], goal[at]));
        assert!(now <= was, "{now} off, {was} before, at {x}, {y}");
        ruled += usize::from(cut[at] != before[at]);
        kept += usize::from(cut[at] == before[at] && whole[at] != before[at]);
    }
    eprintln!("at the borders: {ruled} by the rule, {kept} as before");
    assert!(ruled > 0, "an edge crosses a border");
}

/// Test 5: one sample a pixel and a rough picture stay, also where two inks step up over three
/// samples of an image as they do at an edge: the engine's own picture at k 1, and the same
/// colors of the rough samples under k 1's key. Defect: either taken for a smoothed one.
#[test]
fn one_sample_a_pixel_and_a_rough_picture_stay() {
    let step = |x: u32| [0, 128, 255].get(x as usize % 4).copied().unwrap_or(255);
    let samples: Vec<u8> = (0..40 * 40)
        .flat_map(|at| [0, step(at % 40), step(at % 40), 0])
        .collect();
    let content = wedge(&["0 1 1 0 k"]) + &image([20, 340], (40, 40), "CMYK", &samples);
    let document = page(&content, "");
    let shown = shown(&PROCESS);
    let one = tiles(&document, PPI, 1, false);
    let ours = colors(&document, &one, &shown, SIDE);
    assert!(
        srgb(&ours) == engines(&document, 1),
        "k 1 is the engine's own"
    );
    assert!(
        ours != colors(&document, &at_k(&one, 4), &shown, SIDE),
        "a step like an edge"
    );
    let rough = tiles(&document, PPI, 1, true);
    let (ours, before) = (at_k(&rough, ROUGH_K), at_k(&rough, 1));
    let of = |tiles: &[Tile]| colors(&document, tiles, &shown, SIDE);
    assert!(of(&ours) == of(&before), "a rough picture");
}

/// Test 6: a dark build over an opaque White on a brown board. Where the White ends with it no
/// pixel lies farther from the average than before; over a White that runs on, the edge is even by
/// the composite's own pass alone.
/// Defects: the far side mixed in as white paper and the board laid by the pixel's mean share;
/// every edge given up where a covering ink is shown.
#[test]
fn an_edge_of_a_covering_ink_never_gets_worse_on_a_board() {
    let document = page(&wedge(&["/W cs 1 scn", "0.6 0.4 0.4 1 k"]), "");
    let own = tiles(&document, PPI, 4, false);
    let shown = over_white(&PROCESS);
    let (goal, _) = averaged(&document, &shown, 4);
    let before = colors(&document, &at_k(&own, 1), &shown, SIDE);
    let after = colors(&document, &own, &shown, SIDE);
    let off = |colors: &[[u16; 3]]| {
        let off = colors
            .iter()
            .zip(&goal)
            .map(|(one, goal)| apart(*one, *goal));
        off.collect::<Vec<u16>>()
    };
    let (was, is) = (off(&before), off(&after));
    let worse = is.iter().zip(&was).filter(|(is, was)| is > was).count();
    assert_eq!(worse, 0, "pixels farther from the average than before");

    let content = "/W cs 1 scn 0 0 400 400 re f\n".to_owned() + &wedge(&["0 1 1 0 k"]);
    let document = page(&content, "");
    let own = tiles(&document, PPI, 4, false);
    evened(&document, &own, &over_white(&PROCESS), WAS);
}

/// Test 7: the wedge cut out of an image of two inks that differ softly and by a grain of their
/// own. Its edge is even as a whole: of the pixels that lay off the average, few keep their color.
/// Defect: a proportion asked to the level, which leaves an uneven pixel beside each even one.
#[test]
fn an_edge_of_a_soft_image_is_not_dotted() {
    let mut seed = 1u32;
    let mut grain = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        f64::from((seed >> 16) % 7) - 3.0
    };
    let mut samples = Vec::new();
    for at in 0..SIDE * SIDE {
        let (x, y) = (f64::from(at % SIDE), f64::from(at / SIDE));
        let soft = 230.0 + 15.0 * (x / 9.0).sin() * (y / 7.0).cos();
        samples.extend([0, (soft + grain()) as u8, (soft * 0.95 + grain()) as u8, 0]);
    }
    let content = "q 30 60 m 300 95 l 220 380 l h W n\n".to_owned()
        + &image([0, 0], (SIDE, SIDE), "CMYK", &samples)
        + "Q\n";
    let document = page(&content, "");
    let shown = shown(&PROCESS);
    for k in [4, 2] {
        let own = tiles(&document, PPI, k, false);
        let (_, seen) = averaged(&document, &shown, k);
        let before = colors(&document, &at_k(&own, 1), &shown, SIDE);
        let after = colors(&document, &[joined(&own)], &shown, SIDE);
        let shown_before = srgb(&before);
        let uneven = |at: &usize| seen_apart(shown_before[*at], seen[*at]) >= 8;
        let edge: Vec<usize> = (0..seen.len()).filter(uneven).collect();
        let kept = edge.iter().filter(|at| after[**at] == before[**at]).count();
        eprintln!(
            "k {k}: {kept} of {} uneven pixels keep their color",
            edge.len()
        );
        assert!(edge.len() > 200, "{} uneven pixels", edge.len());
        assert!(kept * 10 <= edge.len(), "{kept} of {} kept", edge.len());
    }
}

/// The covering inks outside the levels of Simulation, at 2 × 2. In Simple a White over a build that
/// ends with it, on a brown board, and an Opaque Black over another on white paper; in Simulation,
/// which has no level for it, a Technical ink over a flat build on the board.
/// Defects: the two last passes left out of Simple; the substrate laid twice; the passes given by the
/// substrate, or by the mode.
#[test]
fn an_edge_of_a_covering_ink_is_the_average() {
    let covering = |names: &[&str], kind: InkKind, board: bool| {
        let mut shown = shown(names);
        let last = shown.inks.last_mut().expect("an ink");
        (last.kind, last.opacity) = (kind, kind.opacity());
        if board {
            shown.substrate.color = [181, 137, 94];
        }
        shown
    };
    let white = covering(&["Magenta", "Black", "White"], InkKind::Opaque, true);
    let black = covering(&["Magenta", "Yellow", "Black"], InkKind::Opaque, false);
    let every = ["Cyan", "Magenta", "Yellow", "Black", "S1"];
    let technical = ShownInks {
        overlay: Overlay::Simulation,
        ..covering(&every, InkKind::Technical, true)
    };
    let flat = "0.6 0.4 0.4 0.2 k 0 0 400 400 re f\n".to_owned();
    for (content, shown) in [
        (wedge(&["0 1 0 1 k", "/W cs 1 scn"]), &white),
        (wedge(&["0 1 1 0 k", "0 0 0 1 k"]), &black),
        (flat + &wedge(&["/S1 cs 1 scn"]), &technical),
    ] {
        let document = page(&content, "");
        let own = tiles(&document, PPI, 2, false);
        evened(&document, &own, shown, WAS);
    }
}

/// `names` under a White of `opacity`, in Simulation: on white paper in the color it has there, or
/// on a brown board.
fn under_white(names: &[&str], opacity: u8, board: bool) -> ShownInks {
    let mut shown = shown(&[names, &["White"]].concat());
    shown.overlay = Overlay::Simulation;
    let white = shown.inks.last_mut().expect("White");
    (white.kind, white.opacity) = (InkKind::Opaque, opacity);
    if board {
        shown.substrate.color = [181, 137, 94];
    } else {
        white.color = Some(WideColor::from_srgb(shaded([255; 3], [232; 3], opacity)));
    }
    shown
}

/// Test 8: the even edges of Simulation, at 2 × 2 against the page made at twice the ppi and
/// averaged, the wedge's corners left out; of its 574 pixels of a whole edge at most 4 lie more
/// than 8 levels off. A full White in its hole in solid
/// black, on white paper and on a brown board, and two inks under a White of 60 %. In its hole a
/// White of 10 % is at most 11 levels off. Defects: the pass by the planes the covering leaves
/// left out, a light rim; an edge given up for the board; the pass by the planes as laid left out;
/// the simple rule's planes in place of the opacity's.
#[test]
fn the_edges_of_simulation_are_even() {
    let off = |content: &str, shown: &ShownInks| -> Vec<u16> {
        let document = page(content, "");
        let own = tiles(&document, PPI, 2, false);
        let (goal, _) = averaged(&document, shown, 2);
        let ours = colors(&document, &[joined(&own)], shown, SIDE);
        let corner = |at: usize| {
            let (x, y) = (at % SIDE as usize, at / SIDE as usize);
            let near = |[cx, cy]: &[usize; 2]| cx.abs_diff(x) <= 2 && cy.abs_diff(y) <= 2;
            CORNERS.iter().any(near)
        };
        let places = (0..goal.len()).filter(|at| !corner(*at));
        places.map(|at| apart(ours[at], goal[at])).collect()
    };
    // The hole is cut in the black's own path, as a file has it: the engine draws a sample either
    // shape touches in both, so that the two edges overlap.
    let hole = "0 0 0 1 k 0 0 400 400 re 30 60 m 300 95 l 220 380 l h f*\n".to_owned()
        + &wedge(&["/W cs 1 scn"]);
    let over = wedge(&["0 1 0 1 k"]) + "/W cs 1 scn 0 0 400 400 re f\n";
    let builds = [
        ("a hole", &hole, under_white(&["Black"], 255, false)),
        ("on a board", &hole, under_white(&["Black"], 255, true)),
        (
            "a build",
            &over,
            under_white(&["Magenta", "Black"], 153, false),
        ),
    ];
    for (what, content, shown) in &builds {
        let off = off(content, shown);
        let uneven = off.iter().filter(|off| **off > 8).count();
        eprintln!("{what}: {uneven} uneven, {:?} at most", off.iter().max());
        assert!(uneven <= 4, "{what}: {uneven} pixels uneven");
    }
    let off = off(&hole, &under_white(&["Black"], 26, false));
    let most = off.iter().max().copied().unwrap_or(0);
    eprintln!("a hole of 10 %: {most} at most");
    assert!(most <= 11, "a White of 10 %: {most} levels off");
}
