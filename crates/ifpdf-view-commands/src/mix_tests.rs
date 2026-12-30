//! The lines of a page of lines alone as a picture has them, on a tile made by hand, and
//! the edges at the tiles' borders.

use ifpdf_view_document::testing::{pages_pdf, separation};
use ifpdf_view_drawing::{
    CommentLayer, Drawn, EngineRender, InkKind, Lines, Overlay, PREVIEW_OPTIONS, PlatesRequest,
    ShownInk, SubstrateKind, picked_tints,
};

use super::*;

/// Two cells of a clear film's checker, one row.
const WIDTH: u32 = 32;
const BOARD: [u8; 3] = [181, 137, 94];
/// The pixels of each four: the ground, half a line, a line in full, and a layout's gap.
const SHARES: [u8; 4] = [0, 128, 255, 0];
const GROUND: usize = 0;
const HALF: usize = 1;
const FULL: usize = 2;
const GAP_AT: usize = 3;

type Row = Vec<[u8; 4]>;

fn tile(black: u8, lines: bool) -> Tile {
    let of = |ground: u8, line: u8| {
        let four = [ground, line, line, 0];
        four.repeat(WIDTH as usize / 4)
    };
    let plate = |name: &str, equivalent, samples| Plate::new(name, Some(equivalent), samples);
    Tile {
        key: TileKey {
            hash: [0; 32],
            options: PREVIEW_OPTIONS,
            page: 1,
            ppi: 72,
            k: 1,
            column: 0,
            row: 0,
        },
        region: Region {
            x: 0,
            y: 0,
            width: WIDTH,
            height: 1,
        },
        plates: vec![
            plate("Cyan", [32760, 0, 0, 0], of(0, 230)),
            plate("Black", [0, 0, 0, 32760], of(black, 0)),
        ],
        lines: lines.then(|| Lines {
            share: SHARES.repeat(WIDTH as usize / 4),
            ground: vec![0, black],
        }),
        ring: None,
        free: false,
    }
}

fn row(rgba: &[u8]) -> Row {
    rgba.as_chunks::<4>().0.to_vec()
}



#[test]
fn the_mix_is_last() {
    let pdf = pages_pdf(72.0, 72.0, &[(String::from("<< >>"), Vec::new())]);
    let document = Document::open(pdf).expect("the page opens");
    let ink = |name: &str, kind, opacity, color: Option<[u8; 3]>| ShownInk {
        name: name.to_string(),
        color: color.map(WideColor::from_srgb),
        kind,
        opacity,
    };
    let picture = |tile: &Tile, shown: &ShownInks| {
        let made = compose_tile(&EngineRender, &document, tile, (shown, shown));
        row(&made.unwrap_or_else(|_| panic!("the picture")).rgba)
    };
    let board = Substrate {
        kind: SubstrateKind::Paper,
        color: BOARD,
    };
    let clear = Substrate {
        kind: SubstrateKind::Clear,
        ..board
    };
    let shown = |inks: Vec<ShownInk>, overlay, substrate| ShownInks {
        inks,
        overlay,
        substrate,
        ..ShownInks::default()
    };
    let covering = |opacity| ink("Cyan", InkKind::Opaque, opacity, Some([0, 150, 210]));

    let simple = shown(vec![covering(100)], Overlay::Simple, board);
    let black = ShownInks {
        black: true,
        ..simple.clone()
    };
    let half = shown(vec![covering(50)], Overlay::Simulation, board);
    for (what, inks) in [("opaque", &simple), ("half", &half), ("in black", &black)] {
        let row = picture(&tile(0, true), inks);
        let mut apart = 0;
        for channel in 0..3 {
            let [ground, half, full] = [GROUND, HALF, FULL].map(|at| row[at][channel]);
            if ground.abs_diff(full) > 8 {
                apart += 1;
                let (least, most) = (ground.min(full), ground.max(full));
                assert!(least < half && half < most, "{what}: {row:?}");
            }
        }
        assert!(apart > 0, "{what}: {row:?}");
    }

    // A clear film: each cell of the checker has its own ground, and the mix takes that one, by
    // the curve where that ground is dark.
    let film = shown(vec![covering(100)], Overlay::Simple, clear);
    let row_of = picture(&tile(0, true), &film);
    assert_ne!(row_of[GROUND], row_of[GROUND + 16], "the checker");
    for cell in [0, 16] {
        let [ground, half, full] = [GROUND, HALF, FULL].map(|at| row_of[cell + at]);
        let dark = ground[..3].iter().map(|c| u32::from(*c)).sum::<u32>() < 384;
        assert_eq!(dark, cell == 16, "{ground:?}");
        let share = f64::from(SHARES[HALF]) / 255.0;
        let part = if dark { share.sqrt() } else { share };
        for channel in 0..3 {
            let [ground, half, full] = [ground, half, full].map(|of| f64::from(of[channel]));
            let mixed = ground + (full - ground) * part;
            assert!(
                (half - mixed).abs() <= 1.0,
                "the cell at {cell}: {row_of:?}"
            );
        }
    }

    // A gap on the Black background: what a tile without a plate shows.
    let both = |overlay, opacity, substrate| {
        let key = ink("Black", InkKind::Normal, 0, Some([30, 30, 30]));
        shown(vec![covering(opacity), key], overlay, substrate)
    };
    let inks = both(Overlay::Simple, 100, board);
    let mut bare = tile(0, false);
    for plate in &mut bare.plates {
        plate.samples = vec![0; plate.samples.len()].into();
    }
    let row_of = picture(&tile(255, true), &inks);
    assert_eq!(row_of[GAP_AT], picture(&bare, &inks)[GAP_AT], "a gap");
    assert_ne!(row_of[GAP_AT], row_of[GROUND], "a gap");

    // A trial's move to the color an ink has.
    for (overlay, opacity) in [(Overlay::Simple, 100), (Overlay::Simulation, 50)] {
        for substrate in [board, clear] {
            let shown = both(overlay, opacity, substrate);
            let tile = Arc::new(tile(255, true));
            // The lines of a far drawing have no curve on a dark ground, here nor
            // while a color is tried. Defect: they grow for as long as it is.
            let weights = [LineWeight::default(), LineWeight::new(2).finer(1.5)];
            let there = weights.map(|weight| {
                let made = compose_lined(&EngineRender, &document, &tile, (&shown, &shown), weight);
                row(&made.unwrap_or_else(|_| panic!("the picture")).rgba)
            });
            assert_ne!(there[0][HALF], there[1][HALF], "the curve");
            for tried in ["Cyan", "Black"] {
                let what = format!("{tried}, {overlay:?}, {:?}", substrate.kind);
                let (base, fold) = trial_split(&shown, tried).expect("a split");
                let inks = (&shown, &base);
                let grounds = ground_bases(&EngineRender, &document, &tile, inks, &fold);
                let grounds = grounds.unwrap_or_else(|_| panic!("{what}: the grounds"));
                let kept = trial_base(&EngineRender, &document, Arc::clone(&tile), inks, &fold);
                let (base, planes, levels) = kept.unwrap_or_else(|_| panic!("{what}: the base"));
                assert_eq!(levels.is_some(), overlay == Overlay::Simulation, "{what}");
                let color = |name: &String| {
                    let ink = shown.inks.iter().find(|ink| ink.name == *name);
                    let color = ink.and_then(|ink| ink.color).expect("a color");
                    let plate = tile.plates.iter().find(|plate| plate.name == *name);
                    picked_tints(&EngineRender, &document, plate, color).expect("the tints")
                };
                let made = Move {
                    fold: fold
                        .iter()
                        .map(|name| (name.as_str(), color(name)))
                        .collect(),
                    opacities: (shown.inks.iter())
                        .map(|ink| (ink.name.as_str(), ink.opacity))
                        .collect(),
                    substrate: &substrate,
                    back: false,
                };
                let colors = made.grounds(&grounds);
                let of = (&planes, levels.as_ref());
                for (weight, there) in weights.into_iter().zip(&there) {
                    let mut band = vec![u8::MAX; WIDTH as usize * 4];
                    let colors = (&colors[..], weight);
                    made.over(&base, of, colors, &mut band, (0, 0), WIDTH);
                    assert_eq!(row(&band), *there, "{what}, {weight:?}");
                }
            }
            for weight in weights {
                the_comments_go_with_the_trial(&document, &tile, &shown, weight);
            }
        }
    }
}

/// The page's comments over `tile`, one that covers and one that lets the artwork through: a trial's
/// apply over its base is the composite made after OK, faded the same, its lines of `weight`. Defect: the
/// comments left out of an apply, or laid once the artwork is faded; the weight lost on the way.
fn the_comments_go_with_the_trial(
    document: &Document,
    tile: &Arc<Tile>,
    shown: &ShownInks,
    weight: LineWeight,
) {
    const FADE: u8 = 40;
    let raster = (tile.region.width, tile.region.height);
    let samples = |cyan: [u8; 4]| Tile {
        plates: vec![
            Plate::new(
                "Cyan",
                Some([32760, 0, 0, 0]),
                [255, 128, 255, 255].repeat(8),
            ),
            Plate::new("Magenta", Some([0, 32760, 0, 0]), cyan.repeat(8)),
        ],
        lines: None,
        ..(**tile).clone()
    };
    let mut covered = samples([255, 200, 0, 0]);
    let without = samples([0; 4]);
    covered.plates[0].samples = [0, 128, 255, 255].repeat(8).into();
    let compose = |tile: &Tile, shown: &ShownInks| {
        compose_tile(&EngineRender, document, tile, (shown, shown))
    };
    let layer = CommentLayer::new(&without, &covered, &[tile.region], raster, compose);
    let layer = layer.unwrap_or_else(|_| panic!("the layer"));
    let over = Arc::new(Over::testing(raster, tile.key, layer));
    let jobs = crate::jobs::Jobs::new(1, None);
    let made = |purpose, (covering, composed): (&ShownInks, &ShownInks), fold: &[String], over| {
        let cells = picture_cells(
            std::slice::from_ref(tile),
            &Field::page(raster),
            tile.region,
        );
        let part = |cell: &PictureCell| Part {
            region: cell.region,
            k: cell.key.k,
        };
        let cells: Vec<_> = (cells.into_iter())
            .map(|cell| (cell.clone(), part(&cell)))
            .collect();
        let shown = Shown {
            covering: covering.clone(),
            composed: composed.clone(),
            fold: fold.to_vec(),
            treatment: None,
            printing: Vec::new(),
            areas: None,
            wire: None,
            comments: over,
            weight,
        };
        let render: Arc<dyn Render> = Arc::new(EngineRender);
        let job = composite_job(render, document.clone(), cells, None, shown, purpose, false);
        let handle = jobs.spawn(job);
        let start = crate::hang_tests::start();
        let result = loop {
            match handle.try_result() {
                Some(result) => break result,
                None => start.check("the composites are made"),
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        let value = result.unwrap_or_else(|_| panic!("the composites"));
        *value.downcast::<Composed>().expect("composites")
    };
    let picture = |over| {
        let made = made(Purpose::Shown, (shown, shown), &[], over);
        let (composite, whole) = made.composites.into_iter().next().expect("one");
        assert!(whole, "it is kept across needs");
        composite.rgba
    };
    let mut after = picture(Some(Arc::clone(&over)));
    let bare = picture(None);
    let apart = |at: usize| after[at * 4..at * 4 + 3] != bare[at * 4..at * 4 + 3];
    assert!(apart(0) && apart(1) && !apart(2), "the comments lie there");
    fade_over(tile.region, FADE, &mut after, (0, 0), WIDTH);

    for tried in ["Cyan", "Black"] {
        let (base, fold) = trial_split(shown, tried).expect("a split");
        let mut of = made(
            Purpose::Base,
            (shown, &base),
            &fold,
            Some(Arc::clone(&over)),
        );
        let base = of.bases.pop().expect("a base");
        let (_, mut kept) = of.folds.pop().expect("its fold");
        kept.fade = Some(FADE);
        let colors = fold.iter().map(|name| {
            let ink = shown.inks.iter().find(|ink| ink.name == *name);
            let color = ink.and_then(|ink| ink.color).expect("a color");
            let plate = tile.plates.iter().find(|plate| plate.name == *name);
            let tints = picked_tints(&EngineRender, document, plate, color);
            (name.as_str(), tints.expect("the tints"))
        });
        let opacities: Vec<_> = (shown.inks.iter())
            .map(|ink| (ink.name.clone(), ink.opacity))
            .collect();
        let mut image = ViewImage::new(1, tile.key.ppi, Field::page(raster), tile.region);
        let pairs = [(Arc::new(kept), Arc::new(base))];
        let substrate = &shown.substrate;
        apply_bands(
            &mut image,
            &pairs,
            colors.collect(),
            &opacities,
            substrate,
            false,
        );
        assert_eq!(row(&image.rgba), row(&after), "{tried}");
    }
}

/// The side of the page of strokes, points and pixels: 2 × 2 tiles.
const SIDE: u32 = 400;

/// A page of `count` strokes in Cyan and Magenta over the same ones in White, `long` and `wide`
/// points, at places and angles of their own; and its four tiles at `k`.
fn strokes(count: u32, long: f64, wide: f64, k: u8) -> (Document, Vec<Tile>) {
    let mut seed = 1u32;
    let mut part = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        f64::from(seed >> 16) / 65536.0
    };
    let mut path = String::new();
    for _ in 0..count {
        let [x, y] = [part(), part()].map(|v| v * f64::from(SIDE));
        let (sin, cos) = (part() * std::f64::consts::PI).sin_cos();
        let [dx, dy] = [cos, sin].map(|v| v * long / 2.0);
        let [x0, y0, x1, y1] = [x - dx, y - dy, x + dx, y + dy];
        path += &format!("{x0:.2} {y0:.2} m {x1:.2} {y1:.2} l\n");
    }
    let content = format!("/GS0 gs {wide} w /W CS 1 SCN\n{path}S\n1 1 0 0 K\n{path}S\n");
    let resources = format!(
        "<< /ColorSpace << /W {} >> /ExtGState << /GS0 << /OP true /op true /OPM 1 >> >> >>",
        separation("White", [0.0; 4])
    );
    let side = SIDE as f32;
    let pdf = pages_pdf(side, side, &[(resources, content.into_bytes())]);
    let document = Document::open(pdf).expect("the page opens");
    let request = PlatesRequest {
        page: 1,
        ppi: 72,
        region: Region {
            x: 0,
            y: 0,
            width: SIDE,
            height: SIDE,
        },
        max_k: k,
        kept: None,
        cancel: Cancel::new(),
        drawn: Drawn::default(),
        spots: None,
        ceiling: k,
        rough: false,
    };
    let tiles = EngineRender
        .plates(&document, &request)
        .expect("the plates");
    assert!(tiles.len() == 4 && tiles.iter().all(|tile| tile.key.k == k));
    (document, tiles)
}

/// The rows of `tile` within the page: the place of each in a plane of the page and in the tile's
/// own, and its length.
fn rows(tile: &Tile) -> impl Iterator<Item = (usize, usize, usize)> {
    let Region {
        x,
        y,
        width,
        height,
    } = tile.region;
    let width = width as usize;
    (0..height as usize).map(move |row| {
        let to = (y as usize + row) * SIDE as usize + x as usize;
        (to, row * width, width)
    })
}

/// The tests of the ring: each tile's picture is that of the page composed as one tile,
/// byte for byte, without a covering ink, and in Simulation and Simple on a board with a White
/// beneath the inks that end with it, laid in every tile.
/// Defects: a ring cut from the wrong side, a crop off by a pixel, a page's own side taken for a
/// border; the crop left out where Simulation returns early; a ring narrower than the passes.
#[test]
fn a_tile_is_its_place_of_the_page_in_one_piece() {
    let ink = |name: &str, kind: InkKind| ShownInk {
        name: name.to_string(),
        color: None,
        kind,
        opacity: kind.opacity(),
    };
    let board = Substrate {
        kind: SubstrateKind::Paper,
        color: BOARD,
    };
    let build = [
        ink("Cyan", InkKind::Normal),
        ink("Magenta", InkKind::Normal),
    ];
    let over_white = |overlay| ShownInks {
        inks: [&[ink("White", InkKind::Opaque)], &build[..]].concat(),
        overlay,
        substrate: board,
        ..ShownInks::default()
    };
    let bare = ShownInks {
        inks: build.to_vec(),
        ..ShownInks::default()
    };
    let wide = strokes(120, 120.0, 6.0, 2);
    let dense = strokes(6000, 8.0, 1.0, 4);
    let mut found = Vec::new();
    for (what, (document, tiles), shown) in [
        ("no covering ink", &wide, &bare),
        ("Simulation", &dense, &over_white(Overlay::Simulation)),
        ("Simple", &dense, &over_white(Overlay::Simple)),
    ] {
        let plates = (tiles[0].plates.iter()).map(|plate| {
            let mut samples = vec![0; (SIDE * SIDE) as usize];
            for tile in tiles {
                let of = tile.plate(&plate.name).expect("a plate of every tile");
                for (to, from, width) in rows(tile) {
                    samples[to..to + width].copy_from_slice(&of.samples[from..from + width]);
                }
            }
            plate.like(samples)
        });
        let page = Tile {
            key: tiles[0].key,
            region: Region {
                x: 0,
                y: 0,
                width: SIDE,
                height: SIDE,
            },
            plates: plates.collect(),
            lines: None,
            ring: None,
            free: false,
        };
        let picture = |tile: &Tile| {
            let made = compose_tile(&EngineRender, document, tile, (shown, shown));
            made.unwrap_or_else(|_| panic!("{what}: the picture"))
        };
        let whole = picture(&page).rgba;
        let mut differ = 0;
        for tile in tiles {
            let white = tile.plate("White").expect("White");
            assert!(white.samples.contains(&255), "White in every tile");
            let own = picture(tile);
            assert_eq!((own.region, own.key), (tile.region, tile.key), "{what}");
            for (to, from, width) in rows(tile) {
                let [one, other] = [
                    &own.rgba[from * 4..(from + width) * 4],
                    &whole[to * 4..(to + width) * 4],
                ];
                let pairs = one.as_chunks::<4>().0.iter().zip(other.as_chunks::<4>().0);
                differ += pairs.filter(|(one, other)| one != other).count();
            }
        }
        found.push((what, differ));
    }
    eprintln!("pixels unlike the page in one piece: {found:?}");
    assert!(found.iter().all(|(_, differ)| *differ == 0), "{found:?}");
}
