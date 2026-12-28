//! The Simulation mode's covering, on tiles made by hand, each
//! picture against composites made apart and mixed in `f64` by the sRGB transfer (IEC 61966-2-1).

use ifpdf_view_document::Document;
use ifpdf_view_document::testing::pages_pdf;
use ifpdf_view_drawing::{
    Beneath, Covered, EngineRender, InkKind, Overlay, PREVIEW_OPTIONS, Plate, Region, Render,
    ShownInk, ShownInks, Substrate, SubstrateKind, Tile, TileKey, WideColor, cover, on_substrate,
    shaded, simulate,
};

/// The tiles' sides: two cells of a clear film's checker.
const SIDE: usize = 32;
/// A white's full shade on white paper.
const SHADE: [u8; 3] = [232; 3];
const BOARD: [u8; 3] = [181, 137, 94];

fn document() -> Document {
    let pdf = pages_pdf(72.0, 72.0, &[(String::from("<< >>"), Vec::new())]);
    Document::open(pdf).expect("the page opens")
}

/// A tile of one sample a pixel of the plates `(name, sample of a place)`.
fn tile(plates: &[(&str, &dyn Fn(usize) -> u8)]) -> Tile {
    let equivalent = |name: &str| match name {
        "Cyan" => [32760, 0, 0, 0],
        "Magenta" => [0, 32760, 0, 0],
        "Yellow" => [0, 0, 32760, 0],
        "Black" => [0, 0, 0, 32760],
        _ => [0; 4],
    };
    let side = SIDE as u32;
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
            width: side,
            height: side,
        },
        plates: (plates.iter())
            .map(|(name, sample)| {
                Plate::new(
                    *name,
                    Some(equivalent(name)),
                    (0..SIDE * SIDE).map(sample).collect::<Vec<u8>>(),
                )
            })
            .collect(),
        lines: None,
        ring: None,
        free: false,
    }
}

fn ink(name: &str, kind: InkKind, opacity: u8, color: Option<[u8; 3]>) -> ShownInk {
    ShownInk {
        name: name.to_string(),
        color: color.map(WideColor::from_srgb),
        kind,
        opacity,
    }
}

fn normal(name: &str) -> ShownInk {
    ink(name, InkKind::Normal, 0, None)
}

fn simulated(inks: Vec<ShownInk>) -> ShownInks {
    ShownInks {
        inks,
        overlay: Overlay::Simulation,
        ..ShownInks::default()
    }
}

/// The simple mode's picture of `tile`, as the view makes it.
fn simple(tile: &Tile, shown: &ShownInks) -> Vec<u16> {
    let covered = cover(tile, shown);
    let laid = covered.as_ref().map_or(tile, Covered::tile);
    let composite = EngineRender.composite(&document(), laid, shown);
    let mut rgba = composite.expect("the composite").rgba;
    let beneath = Beneath {
        share: covered.as_ref().and_then(Covered::share),
        substrate: &shown.substrate,
        back: shown.back,
    };
    on_substrate(&mut rgba, tile.region, &beneath);
    rgba
}

fn simulation(tile: &Tile, shown: &ShownInks) -> Vec<u16> {
    simulate(&EngineRender, &document(), tile, shown)
        .expect("the composite")
        .expect("the tile needs its levels")
        .rgba
}

/// The picture of the inks of `shown` named in `names`, every one Normal, on white paper.
fn level(tile: &Tile, shown: &ShownInks, names: &[&str]) -> Vec<u16> {
    let inks = (shown.inks.iter())
        .filter(|ink| names.contains(&ink.name.as_str()))
        .map(|one| ShownInk {
            color: one.color,
            ..normal(&one.name)
        });
    let shown = ShownInks {
        inks: inks.collect(),
        ..ShownInks::default()
    };
    let composite = EngineRender.composite(&document(), tile, &shown);
    composite.expect("the composite").rgba
}

/// The light of a word.
fn light(c: u16) -> f64 {
    let c = f64::from(c) / 65535.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The word of a light.
fn code(light: f64) -> f64 {
    65535.0
        * if light <= 0.003_130_8 {
            12.92 * light
        } else {
            1.055 * light.powf(1.0 / 2.4) - 0.055
        }
}

/// A level's picture and its share at a place.
type Shared<'a> = (&'a [u16], &'a dyn Fn(usize) -> f64);

/// Whether a word lies within a level of 255 of `goal`.
fn near(word: u16, goal: f64) -> bool {
    (f64::from(word) - goal).abs() <= 257.0
}

/// Every channel of `rgba` lies [`near`] the light mix of `levels` by their shares at a place.
fn mixed(rgba: &[u16], levels: &[Shared<'_>]) {
    for (at, value) in rgba.iter().enumerate().filter(|(at, _)| at % 4 != 3) {
        let light = levels.iter().map(|(rgba, w)| w(at / 4) * light(rgba[at]));
        let goal = code(light.sum());
        assert!(near(*value, goal), "word {at}: {value} for {goal:.2}");
    }
}

/// Opaque inks at 0 and 100 %, laid in full or not at all but for one pixel, over and under
/// tints: every other pixel is the simple mode's, the 0 % ink Normal there. Without Opaque inks
/// the mode has nothing to do. Defects: a wrong order of the levels, a weight lost.
#[test]
fn none_and_full_are_the_simple_mode() {
    let tile = tile(&[
        ("Cyan", &|at| (at * 7 % 256) as u8),
        ("White", &|at| match at {
            500 => 100,
            _ if at / 5 % 2 == 0 => 255,
            _ => 0,
        }),
        ("Magenta", &|at| (at * 5 % 256) as u8),
        ("Black", &|at| (at * 3 % 256) as u8),
        ("Die", &|at| if at / SIDE == 9 { 180 } else { 0 }),
    ]);
    for back in [false, true] {
        let mut shown = simulated(vec![
            normal("Cyan"),
            ink("White", InkKind::Opaque, 255, Some(SHADE)),
            normal("Magenta"),
            ink("Black", InkKind::Opaque, 0, None),
            ink("Die", InkKind::Technical, 255, Some([0, 90, 200])),
        ]);
        shown.back = back;
        let ours = simulation(&tile, &shown);
        shown.overlay = Overlay::Simple;
        shown.inks[3].kind = InkKind::Normal;
        let theirs = simple(&tile, &shown);
        for (at, (ours, theirs)) in ours.chunks(4).zip(theirs.chunks(4)).enumerate() {
            assert!(at == 500 || ours == theirs, "back {back}, pixel {at}");
        }
        let kinds = [InkKind::Normal, InkKind::Technical, InkKind::Varnish];
        let inks = ["Cyan", "White", "Black"].into_iter().zip(kinds);
        let mut shown = simulated(
            inks.map(|(name, kind)| ink(name, kind, kind.opacity(), None))
                .collect(),
        );
        shown.back = back;
        let composite = simulate(&EngineRender, &document(), &tile, &shown);
        assert_eq!(composite.expect("the composite"), None, "back {back}");
    }
}

/// a white of 50 %, solid and in tints, in the color it has on white paper, over solid black
/// and over a build of three inks. Defects: a mix of the screen's values, or of ink amounts, which
/// the build alone tells from the mix in light.
#[test]
fn a_half_white_is_half_the_light() {
    let tile = tile(&[
        ("Cyan", &|_| 180),
        ("Magenta", &|at| (at / SIDE * 8) as u8),
        ("Yellow", &|_| 90),
        ("Black", &|_| 255),
        ("White", &|at| (255 - at % SIDE * 8) as u8),
    ]);
    let color = shaded([255; 3], SHADE, 128);
    for beneath in [vec!["Black"], vec!["Cyan", "Magenta", "Yellow"]] {
        let mut inks: Vec<ShownInk> = beneath.iter().map(|name| normal(name)).collect();
        inks.push(ink("White", InkKind::Opaque, 128, Some(color)));
        let shown = simulated(inks);
        let share = |at: usize| 128.0 * f64::from(tile.plates[4].samples[at]) / 65025.0;
        let all = [&beneath[..], &["White"]].concat();
        mixed(
            &simulation(&tile, &shown),
            &[
                (&level(&tile, &shown, &["White"]), &share),
                (&level(&tile, &shown, &all), &|at| 1.0 - share(at)),
            ],
        );
    }
}

/// two semi-opaque inks between two others, the print side as printed and turned. Defects:
/// the upper ink not taken from the lower one's share, the walk not reversed.
#[test]
fn two_half_inks_share_the_light() {
    let tile = tile(&[
        ("Cyan", &|_| 200),
        ("One", &|at| (at / SIDE * 8) as u8),
        ("Two", &|at| (at % SIDE * 8) as u8),
        ("Magenta", &|_| 60),
    ]);
    let mut shown = simulated(vec![
        normal("Cyan"),
        ink("One", InkKind::Opaque, 153, Some([250, 220, 60])),
        ink("Two", InkKind::Opaque, 77, Some([40, 160, 90])),
        normal("Magenta"),
    ]);
    let of = |plate: usize, opacity: f64| {
        let samples = &tile.plates[plate].samples;
        move |at: usize| opacity * f64::from(samples[at]) / 65025.0
    };
    let (one, two) = (of(1, 153.0), of(2, 77.0));
    let all = level(&tile, &shown, &["Cyan", "One", "Two", "Magenta"]);
    let rest = |at: usize| (1.0 - one(at)) * (1.0 - two(at));
    mixed(
        &simulation(&tile, &shown),
        &[
            (&level(&tile, &shown, &["Two", "Magenta"]), &two),
            (&level(&tile, &shown, &["One", "Two", "Magenta"]), &|at| {
                (1.0 - two(at)) * one(at)
            }),
            (&all, &rest),
        ],
    );
    shown.back = true;
    mixed(
        &simulation(&tile, &shown),
        &[
            (&level(&tile, &shown, &["One", "Cyan"]), &one),
            (&level(&tile, &shown, &["Two", "One", "Cyan"]), &|at| {
                (1.0 - one(at)) * two(at)
            }),
            (&all, &rest),
        ],
    );
}

/// a white of 60 % alone: on a brown board, and on a clear film seen from the back. Defects:
/// the substrate laid over the mix and not under the last level; the film's tint lost or laid
/// twice.
#[test]
fn a_white_on_a_substrate_mixes_with_it() {
    let tile = tile(&[("White", &|_| 255)]);
    let mut shown = simulated(vec![ink("White", InkKind::Opaque, 153, None)]);
    shown.substrate = Substrate {
        kind: SubstrateKind::Paper,
        color: BOARD,
    };
    for pixel in simulation(&tile, &shown).as_chunks::<4>().0 {
        for (value, board) in pixel.iter().zip(WideColor::from_srgb(BOARD).words()) {
            let goal = code(0.6 + 0.4 * light(board));
            assert!(near(*value, goal), "the board: {value} for {goal:.2}");
        }
    }
    let tint = [200, 230, 255];
    shown.substrate = Substrate {
        kind: SubstrateKind::Clear,
        color: tint,
    };
    shown.back = true;
    let untinted = Substrate {
        color: [255; 3],
        ..shown.substrate
    };
    for (at, pixel) in (simulation(&tile, &shown).as_chunks::<4>().0.iter()).enumerate() {
        let (x, y) = ((at % SIDE) as u32, (at / SIDE) as u32);
        let [cell, tint] = [untinted.at(x, y), tint].map(|of| WideColor::from_srgb(of).words());
        for ((value, cell), tint) in pixel.iter().zip(cell).zip(tint) {
            let goal = code(0.6 + 0.4 * light(cell)) * f64::from(tint) / 65535.0;
            assert!(near(*value, goal), "the film: {value} for {goal:.2}");
        }
    }
}
