//! Simulate Misregistration: `testing::register_pdf()` through the
//! engine, and what is asked and when it is shown through the stub of `session_tests.rs`.

use std::sync::Arc;

use ifpdf_view_document::Tilt;
use ifpdf_view_document::testing::{
    REGISTER_ARM, REGISTER_CROSS, REGISTER_GROUND, REGISTER_INKS, REGISTER_PATCH, register_pdf,
};
use ifpdf_view_drawing::{EngineRender, Field, Region, TileCache, TileStore, ViewImage};
use ifpdf_view_qc::{Apart, Flexo, Numbers};
use serde_json::{Value, json};

use super::breaks::{gated, settle};
use super::inks::{opened, points};
use super::over::{colors, mark_by, pick, section, shown, state};
use super::{A4, Bench, Folder, Stub};
use crate::inks::DisplayColor;
use crate::session::schedule::lies_under;
use crate::view::contains;
use crate::{Arrangement, CallRule, Content, FLEXO, MISREGISTRATION, PanelView, QUALITY, Units};

const PAPER: [u8; 3] = [255; 3];

/// The tool on in a window, its distance in mm and its number.
fn shift(bench: &mut Bench, apart: f64, seed: u32) {
    bench.run("misregistration.apart", json!({ "apart": apart }));
    bench.run("misregistration.again", json!({ "seed": seed }));
    bench.run("check.pick", pick(MISREGISTRATION, true));
    settle(bench);
}

/// The window on `at`, mm from the page's top left, at `ppi`.
fn look(bench: &mut Bench, at: [f32; 2], ppi: u32) {
    let scale = f64::from(ppi) / 72.0;
    bench.run("view.zoom.set", json!({ "scale": scale }));
    let [x, y] = bench.view().origin();
    let area = bench.view().area();
    let [to_x, to_y] = at.map(|mm| -f64::from(mm) / 25.4 * f64::from(ppi));
    let by = [to_x + area.width / 2.0 - x, to_y + area.height / 2.0 - y];
    bench.run("view.pan", json!({ "dx": by[0], "dy": by[1] }));
    settle(bench);
    assert_eq!(bench.view().ppi(), ppi);
}

/// `register_pdf()` in a window of 400 × 400 under `smoothing`, "Die cut" Technical, "W" Opaque.
fn registered(folder: &Folder, smoothing: &str) -> Bench {
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    bench.run("view.smoothing.set", json!({ "mode": smoothing }));
    points(&mut bench);
    bench.session.set_area(bench.window, 400.0, 400.0, 1.0);
    bench.open(&folder.file("register.pdf", &register_pdf()));
    settle(&mut bench);
    bench.run("ink.kind", json!({ "ink": "Die cut", "kind": "technical" }));
    bench.run("ink.kind", json!({ "ink": "W", "kind": "opaque" }));
    settle(&mut bench);
    bench
}

/// The raster's pixels over a place in mm at `ppi`.
fn place([left, top, right, bottom]: [f32; 4], ppi: u32) -> Region {
    let [x, y, x1, y1] =
        [left, top, right, bottom].map(|mm| (f64::from(mm) / 25.4 * f64::from(ppi)).round() as u32);
    Region {
        x,
        y,
        width: x1 - x,
        height: y1 - y,
    }
}

/// `region` moved by `by`.
fn by(region: Region, [dx, dy]: [i32; 2]) -> Region {
    Region {
        x: region.x.checked_add_signed(dx).unwrap(),
        y: region.y.checked_add_signed(dy).unwrap(),
        ..region
    }
}

/// How far what is not paper over `region` of `image` stands from where it does in `still`: by the
/// corners of their bounds, then pixel by pixel.
fn went(still: &ViewImage, image: &ViewImage, region: Region) -> [i32; 2] {
    let corner = |image: &ViewImage| {
        let width = region.width as usize;
        let of = colors(image, region);
        let inked = of.iter().enumerate().filter(|(_, color)| **color != PAPER);
        let (x, y): (Vec<_>, Vec<_>) = inked.map(|(at, _)| (at % width, at / width)).unzip();
        [x, y].map(|at| *at.iter().min().expect("a cross") as i32)
    };
    let ([x0, y0], [x1, y1]) = (corner(still), corner(image));
    let way = [x1 - x0, y1 - y0];
    let moved = colors(image, by(region, way));
    assert!(colors(still, region) == moved, "moved whole by {way:?}");
    way
}




#[test]
fn each_ink_goes_its_own_way_whole() {
    const PPI: u32 = 576;
    let folder = Folder::new("141-t-s3a");
    let mut bench = registered(&folder, "off");
    look(&mut bench, REGISTER_CROSS, PPI);
    let [x, y] = REGISTER_CROSS;
    // The arms and what they go.
    let out = REGISTER_ARM + 0.5;
    let region = place([x - out, y - out, x + out, y + out], PPI);
    let alone = |bench: &mut Bench, ink: &str| {
        bench.run("ink.alone", json!({ "ink": ink }));
        bench.run("ink.black", json!({ "on": true }));
        settle(bench);
        shown(bench)
    };
    let plain = shown(&bench);
    let still = REGISTER_INKS.map(|ink| alone(&mut bench, ink));
    bench.run("ink.all", json!({}));
    let ways = |bench: &mut Bench| {
        let ways: Vec<[i32; 2]> = (REGISTER_INKS.iter().zip(&still))
            .map(|(ink, still)| went(still, &alone(bench, ink), region))
            .collect();
        bench.run("ink.all", json!({}));
        settle(bench);
        ways
    };
    shift(&mut bench, 0.4, 3);
    let first = shown(&bench);
    let one = ways(&mut bench);
    let far = 0.2 / 25.4 * f64::from(PPI);
    for (ink, [x, y]) in REGISTER_INKS.iter().zip(&one) {
        let went = f64::from(*x).hypot(f64::from(*y));
        if *ink == "Die cut" {
            assert_eq!(went, 0.0, "{ink}");
        } else {
            assert!(far - 1.0 <= went && went <= far, "{ink}: {went} of {far}");
        }
    }
    // "S" hidden: nothing else moves.
    let of_s = alone(&mut bench, "S");
    bench.run("ink.all", json!({}));
    bench.run("ink.visible", json!({ "ink": "S", "on": false }));
    settle(&mut bench);
    let without = shown(&bench);
    let [all, less, s] = [&first, &without, &of_s].map(|image| colors(image, region));
    assert!(all != less, "S is gone");
    let mut others = all.iter().zip(&less).zip(&s).filter(|(_, s)| **s == PAPER);
    assert!(
        others.all(|((all, less), _)| all == less),
        "the others stay"
    );
    bench.run("ink.visible", json!({ "ink": "S", "on": true }));
    settle(&mut bench);
    assert!(*shown(&bench) == *first, "S is where it was");

    bench.run("misregistration.again", json!({ "seed": 4 }));
    let other = ways(&mut bench);
    let stood = one.iter().zip(&other).filter(|(one, other)| one == other);
    assert_eq!(stood.count(), 1, "Die cut alone: {one:?}, {other:?}");

    bench.run("misregistration.again", json!({ "seed": 3 }));
    bench.run("misregistration.apart", json!({ "apart": 0 }));
    settle(&mut bench);
    assert!(*shown(&bench) == *plain, "D 0");
    bench.run("misregistration.apart", json!({ "apart": 0.4 }));
    bench.run("check.pick", pick(MISREGISTRATION, false));
    settle(&mut bench);
    assert!(*shown(&bench) == *plain, "off");
    bench.run("check.pick", pick(MISREGISTRATION, true));
    settle(&mut bench);
    assert!(*shown(&bench) == *first, "on again, the ways of before");
}

/// The longest run of paper in `line`.
fn run_of_paper(line: &[[u8; 3]]) -> usize {
    line.split(|color| *color != PAPER)
        .map(<[_]>::len)
        .max()
        .unwrap_or(0)
}



#[test]
fn a_gap_opens_past_the_trap() {
    const PPI: u32 = 576;
    let folder = Folder::new("141-t-s3b");
    let mut bench = registered(&folder, "off");
    let [left, top, right, bottom] = REGISTER_GROUND;
    let ground = [left.max(12.0), top + 1.0, right.min(28.0), bottom - 1.0];
    let ground = place(ground, PPI);
    bench.run("ink.alone", json!({ "ink": "Black" }));
    bench.run("ink.visible", json!({ "ink": "Yellow", "on": true }));
    look(&mut bench, [20.0, 10.0], PPI);
    let middle = |side: u32| ((10.0 + 10.0 * f64::from(side)) / 25.4 * f64::from(PPI)) as u32;
    let row = Region {
        y: middle(0),
        height: 1,
        ..ground
    };
    let column = Region {
        x: middle(1),
        width: 1,
        ..ground
    };
    let mut opened = 0;
    for seed in 0..20 {
        shift(&mut bench, 0.25, seed);
        let closed = colors(&shown(&bench), ground);
        assert!(
            !closed.contains(&PAPER),
            "{seed}: white at the trap's own width"
        );
        shift(&mut bench, 0.4, seed);
        let image = shown(&bench);
        opened += usize::from(colors(&image, ground).contains(&PAPER));
        let most = (0.15 / 25.4 * f64::from(PPI)).ceil() as usize;
        for line in [row, column] {
            let gap = run_of_paper(&colors(&image, line));
            assert!(gap <= most, "{seed}: {gap} of {most} pixels");
        }
    }
    assert!(opened > 0, "white in some try");
}

/// "W", Opaque over Cyan: the strip it left shows Cyan, the other side none; and a color
/// tried on Yellow is the one OK gives.
#[test]
fn an_opaque_ink_covers_where_it_stands() {
    const PPI: u32 = 576;
    let folder = Folder::new("141-t-s3d");
    let mut bench = registered(&folder, "off");
    shift(&mut bench, 0.4, 0);
    let [left, top, right, bottom] = REGISTER_PATCH;
    let (x, y) = ((left + right) / 2.0, (top + bottom) / 2.0);
    look(&mut bench, [x, y], PPI);
    let image = shown(&bench);
    let seen = |region: Region| {
        let line = colors(&image, region);
        let w = line[line.len() / 2];
        let half = line.len() / 2;
        let cyan = |part: &[[u8; 3]]| part.iter().filter(|c| **c != PAPER && **c != w).count();
        [cyan(&line[..half]), cyan(&line[half..])]
    };
    let across = place([left - 1.0, y, right + 1.0, y + 0.05], PPI);
    let down = place([x, top - 1.0, x + 0.05, bottom + 1.0], PPI);
    let apart = bench.session.apart(bench.window).expect("a document");
    let [cyan, w] = ["Cyan", "W"].map(|ink| apart.offset(ink, PPI));
    for (axis, line) in [
        (
            0,
            Region {
                height: 1,
                ..across
            },
        ),
        (1, Region { width: 1, ..down }),
    ] {
        let left = (cyan[axis] - w[axis]) as i64;
        let strips = [(-left).max(0), left.max(0)].map(|pixels| pixels as usize);
        assert_eq!(seen(line), strips, "axis {axis}: W {w:?}, Cyan {cyan:?}");
    }
    assert_ne!(cyan, w);

    look(&mut bench, [20.0, 10.0], PPI);
    let w = bench.window;
    let color = DisplayColor::Rgb([0, 90, 200]);
    let before = shown(&bench);
    bench.session.trial_start(w, "Yellow");
    bench.session.trial_color(w, color);
    settle(&mut bench);
    let tried = shown(&bench);
    bench.session.trial_end(w);
    let set = json!({ "ink": "Yellow", "r": 0, "g": 90, "b": 200 });
    bench.run("ink.color.rgb", set);
    settle(&mut bench);
    assert!(*tried != *before, "the trial shows");
    assert!(
        *tried == *shown(&bench),
        "the color tried is the one OK gives"
    );
}

/// The window's pictures at its ppi laid over each other, bottom first, over its image's region.
fn laid(bench: &Bench) -> (Region, Vec<u8>) {
    let image = shown(bench);
    let mut over = ViewImage::new(1, image.ppi, Field::page(image.raster), image.region);
    let mut covered = vec![false; over.rgba.len() / 4];
    let pictures = bench.session.pictures(bench.window);
    for picture in pictures.iter().filter(|picture| picture.ppi == image.ppi) {
        for (at, covered) in covered.iter_mut().enumerate() {
            let (x, y) = (
                image.region.x + at as u32 % image.region.width,
                image.region.y + at as u32 / image.region.width,
            );
            let of = picture.region;
            if (of.x..of.x + of.width).contains(&x) && (of.y..of.y + of.height).contains(&y) {
                let from = ((y - of.y) * of.width + x - of.x) as usize * 4;
                over.rgba[at * 4..at * 4 + 4].copy_from_slice(&picture.rgba[from..from + 4]);
                *covered = true;
            }
        }
    }
    assert!(covered.iter().all(|covered| *covered), "no gap");
    (image.region, over.rgba)
}




#[test]
fn a_pan_ends_as_a_window_opened_there() {
    const PPI: u32 = 2304;
    let folder = Folder::new("141-t-s3c");
    // Black goes left: at the old need's right edge it reads past what is held.
    let hash = ifpdf_view_document::sha256(&register_pdf());
    let seed = (0..20).find(|seed| {
        let apart = Apart {
            microns: 400,
            document: hash,
            seed: *seed,
            tilt: Tilt::NONE,
        };
        apart.offset("Black", PPI)[0] < -8
    });
    let seed = seed.expect("Black goes left in one of twenty");
    let mm = |pixels: u32| (f64::from(pixels) / f64::from(PPI) * 25.4) as f32;
    let edge = REGISTER_GROUND[1];
    let (from, to) = ([mm(1000), edge], [mm(2000), edge]);
    let need = |bench: &Bench| {
        let held = bench.view().held.as_ref().expect("a held need");
        (held.need.region, held.tiles.clone())
    };
    let mut bench = registered(&folder, "2x2");
    bench.session.set_area(bench.window, 400.0, 200.0, 1.0);
    shift(&mut bench, 0.4, seed);
    look(&mut bench, from, PPI);
    let (old, _) = need(&bench);
    bench.run("view.pan", json!({ "dx": -1000.0, "dy": 0.0 }));
    settle(&mut bench);
    let (new, tiles) = need(&bench);
    assert_eq!(old.x + old.width, new.x + 256, "one column shared");
    let row = (f64::from(edge) / 25.4 * f64::from(PPI)) as u32;
    let tile = tiles
        .iter()
        .find(|tile| tile.region.x == new.x && (tile.region.y..tile.region.y + 256).contains(&row));
    let tile = tile.expect("the shared column's tile of the edge");
    let black = tile.plate("Black").expect("Black");
    let edges = (0..256).map(|y| black.samples[y * 256]);
    let means = edges.filter(|v| (1..255).contains(v)).count();
    assert_eq!((tile.key.k, means), (2, 1), "the sharp edge is a mean");

    let mut opened = registered(&folder, "2x2");
    opened.session.set_area(opened.window, 400.0, 200.0, 1.0);
    shift(&mut opened, 0.4, seed);
    look(&mut opened, to, PPI);
    let (image, there) = (laid(&bench), laid(&opened));
    assert_eq!(image.0, there.0);
    let differ = image.1.iter().zip(&there.1).filter(|(a, b)| a != b).count();
    assert_eq!(differ, 0, "bytes differ");
}

/// `inks_pdf()` over `stub` without smoothing, the tools given, drained.
fn stubbed(stub: &Arc<Stub>, folder: &Folder, [width, height]: [f64; 2]) -> Bench {
    let mut bench = opened(stub, folder);
    bench.run("view.smoothing.set", json!({ "mode": "off" }));
    points(&mut bench);
    bench.session.set_area(bench.window, width, height, 1.0);
    bench.drain(stub);
    bench
}

/// at 4608 ppi nothing is asked for a shift the tiles held reach for: the tool on at 0.4 mm,
/// and at 10 mm Shift Again with one ink, the others shown, a smaller distance, the tool off.
#[test]
fn a_shift_asks_for_no_plates() {
    let folder = Folder::new("141-t-s4a");
    let stub = gated();
    let mut bench = stubbed(&stub, &folder, [400.0, 300.0]);
    bench.run("ink.alone", json!({ "ink": "Cyan" }));
    bench.run("misregistration.apart", json!({ "apart": 0.4 }));
    bench.run("view.zoom.set", json!({ "scale": 64.0 }));
    bench.drain(&stub);
    let calls = stub.calls();
    mark_by(&mut bench, &stub, MISREGISTRATION, true);
    assert_eq!(stub.calls(), calls, "the tool on over a fresh need");

    bench.run("misregistration.apart", json!({ "apart": 10 }));
    bench.drain(&stub);
    let calls = stub.calls();
    let mut steps = vec![("misregistration.again", json!({})); 5];
    steps.push(("ink.all", json!({})));
    steps.push(("misregistration.apart", json!({ "apart": 5 })));
    steps.push(("check.pick", pick(MISREGISTRATION, false)));
    for (id, settings) in steps {
        bench.run(id, settings.clone());
        bench.drain(&stub);
        assert_eq!(stub.calls(), calls, "{id} {settings}");
    }
}

/// a drag at 4608 ppi with the inks 10 mm apart asks as often as with the tool off, for the
/// margin runs ahead by what is read; at its end the screen is covered by an image of its own.
///
#[test]
fn a_drag_asks_as_often() {
    let dragged = |on: bool| {
        let folder = Folder::new(if on { "141-t-s4b" } else { "141-t-s4c" });
        let stub = gated();
        let mut bench = stubbed(&stub, &folder, [400.0, 300.0]);
        bench.session.set_rough(false);
        bench.run("misregistration.apart", json!({ "apart": 10 }));
        bench.run("view.zoom.set", json!({ "scale": 64.0 }));
        bench.run("check.pick", pick(MISREGISTRATION, on));
        bench.drain(&stub);
        let calls = stub.calls();
        for _ in 0..100 {
            bench.run("view.pan", json!({ "dx": -24.0, "dy": 0.0 }));
            bench.drain(&stub);
        }
        (stub.calls() - calls, bench, stub)
    };
    let (off, ..) = dragged(false);
    let (on, mut bench, stub) = dragged(true);
    assert!(
        off >= 4 && on <= off + 1,
        "{on} calls with the tool, {off} without"
    );
    assert!(bench.session.covered(bench.window));
    let image = shown(&bench);
    let visible = bench
        .view()
        .visible(&Field::page(image.raster), image.ppi)
        .expect("the page");
    assert!(contains(image.region, visible), "{:?}", image.region);

    bench.session.set_area(bench.window, 1600.0, 1000.0, 1.0);
    bench.session.poll(&bench.jobs);
    let need = bench
        .view()
        .in_flight
        .clone()
        .expect("a need of the larger window");
    let cells = ifpdf_view_drawing::tile_cells(need.region, need.field.sheet).unwrap();
    assert!((200..=238).contains(&cells.len()), "{} cells", cells.len());
    bench.drain(&stub);
    // at rest the ring around the screen may start, over a store.
    let folder = Folder::new("141-t-s4b-store");
    let store = TileStore::open(&folder.0.join("tiles"), 1 << 30).expect("the store opens");
    let cache = TileCache::new(1 << 30, Some(store));
    bench.session.set_tile_cache(cache);
    bench.session.set_around(crate::Around::One);
    assert!(bench.session.around_ready(bench.window), "the ring waits");
}

/// a need with more cells to make than a job takes, its last four those another need
/// holds in part: the image waits for their whole part, and holds no pixel of paper.
#[test]
fn no_image_from_a_part_owed() {
    let folder = Folder::new("141-t-s4d");
    let stub = Stub::new(A4, true);
    let mut bench = stubbed(&stub, &folder, [2000.0, 300.0]);
    bench.run("misregistration.apart", json!({ "apart": 2 }));
    mark_by(&mut bench, &stub, MISREGISTRATION, true);
    let goes_right = |bench: &Bench| {
        let treatment = bench.view().treatment.clone().expect("the tool is on");
        let shift = treatment.shift.clone().expect("a shift");
        let offsets = shift.offsets(1152).expect("over a pixel");
        offsets.0.iter().any(|(_, [x, _])| *x > 0)
    };
    while !goes_right(&bench) {
        bench.run("misregistration.again", json!({}));
        bench.session.poll(&bench.jobs);
    }
    bench.run("view.zoom.set", json!({ "scale": 16.0 }));
    let [x, y] = bench.view().origin();
    bench.run("view.pan", json!({ "dx": -2500.0 - x, "dy": -2100.0 - y }));
    bench.drain(&stub);
    let region = |bench: &Bench| bench.view().held.as_ref().expect("held").need.region;
    let old = region(&bench);
    let from = stub.composites();
    bench.run("view.pan", json!({ "dx": 2500.0, "dy": 0.0 }));
    bench.drain(&stub);
    let new = region(&bench);
    assert_eq!(new.x + new.width, old.x + 256, "one column shared");
    let made = stub.composed_keys(from).into_iter().map(|(key, _)| key);
    let made: Vec<u32> = made
        .filter(|key| key.ppi == 1152)
        .map(|key| key.column)
        .collect();
    let cells = ifpdf_view_drawing::tile_cells(new, (u32::MAX, u32::MAX)).unwrap();
    assert_eq!(cells.len(), 36, "more than a job takes");
    // Once all its tiles are held: 32 in one job, the shared ones, made before in part, last.
    let shared = old.x / 256;
    let (first, last) = made[made.len() - 36..].split_at(32);
    assert!(first.iter().all(|column| *column != shared), "{first:?}");
    assert_eq!(last, [shared; 4], "the shared cells last");
    let image = shown(&bench);
    let mut pixels = image.rgba.chunks(4);
    assert!(
        pixels.all(|pixel| pixel[..3].iter().all(|byte| *byte != 255)),
        "no paper"
    );
}

/// a slow page in blocks. The first block shows at once, less what its open sides read from
/// cells not there, the ground elsewhere; the second closes the strip between them.
#[test]
fn a_block_shows_before_its_neighbors() {
    const PPI: u32 = 1152;
    let folder = Folder::new("141-t-s4e");
    let stub = gated();
    let mut bench = stubbed(&stub, &folder, [600.0, 300.0]);
    bench.session.set_rough(false);
    bench.run("misregistration.apart", json!({ "apart": 2 }));
    bench.run("view.zoom.set", json!({ "scale": 8.0 }));
    mark_by(&mut bench, &stub, MISREGISTRATION, true);
    bench.session.set_call_rule(CallRule::Blocks(512));
    let calls = stub.calls();
    bench.run("view.zoom.set", json!({ "scale": 16.0 }));
    // Polls until `done`, the gates as they are.
    let until = |bench: &mut Bench, done: &dyn Fn(&Bench) -> bool| {
        let mut start = crate::hang_tests::start();
        loop {
            bench.session.poll(&bench.jobs);
            if done(bench) {
                return;
            }
            start.polled(&bench.session, "it comes");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    let treatment = bench.view().treatment.clone().expect("the tool is on");
    let offsets = treatment
        .shift
        .as_ref()
        .and_then(|shift| shift.offsets(PPI));
    let offsets = offsets.expect("over a pixel").0;
    let most = |axis: usize, sign: i32| {
        let ways = offsets
            .iter()
            .map(|(_, offset)| (sign * offset[axis]).max(0) as u32);
        ways.max().expect("inks")
    };
    let [left, right, top, bottom] = [most(0, 1), most(0, -1), most(1, 1), most(1, -1)];
    assert!(
        left > 0 && right > 0 && top > 0 && bottom > 0,
        "{offsets:?}"
    );
    // What can be shown of the blocks held: their box less what is read past its sides.
    let shows = |bench: &Bench, held: Region| {
        let of: Vec<Region> = (bench.session.pictures(bench.window).iter())
            .filter(|picture| picture.ppi == PPI)
            .map(|picture| picture.region)
            .collect();
        let part = Region {
            x: held.x + left,
            y: held.y + top,
            width: held.width - left - right,
            height: held.height - top - bottom,
        };
        let area = |region: &Region| region.width * region.height;
        assert!(
            of.iter().all(|region| contains(part, *region)),
            "{part:?}: {of:?}"
        );
        assert_eq!(
            of.iter().map(area).sum::<u32>(),
            area(&part),
            "{part:?}: {of:?}"
        );
        // an image goes from under the parts only where they hold all of it.
        let partial = bench.view().partial.as_ref().expect("the parts");
        let under = |region: Region| {
            let need = &partial.need;
            lies_under(partial, &ViewImage::new(need.page, PPI, need.field, region))
        };
        assert!(under(part) && !under(held), "{part:?} of {held:?}");
    };
    let wait = Some("Simulate Misregistration: not shown yet".to_string());
    let mut held: Option<Region> = None;
    for index in [calls, calls + 1] {
        until(&mut bench, &|_| stub.calls() > index);
        let (_, ppi, block) = stub.call(index);
        assert_eq!((ppi, block.width, block.height), (PPI, 512, 512));
        let all = held.map_or(block, |held| Region {
            x: held.x.min(block.x),
            y: held.y.min(block.y),
            width: if held.x == block.x { 512 } else { 1024 },
            height: if held.y == block.y { 512 } else { 1024 },
        });
        assert_eq!(
            all.width * all.height,
            if held.is_some() { 1 << 19 } else { 1 << 18 }
        );
        held = Some(all);
        stub.open(index);
        until(&mut bench, &|bench| {
            let view = bench.view();
            let tiles = view.held.as_ref().filter(|held| held.need.ppi == PPI);
            let cells = (all.width * all.height) as usize >> 16;
            view.composing.is_none() && tiles.is_some_and(|held| held.tiles.len() == cells)
        });
        shows(&bench, all);
        let pictures = bench.session.pictures(bench.window);
        let ground = &pictures[0];
        assert_eq!(
            (ground.region.width, ground.region.height),
            ground.raster,
            "the ground"
        );
        assert_eq!(state(&bench, bench.window).1, wait);
    }
    bench.drain(&stub);
    assert!(bench.session.on_screen(bench.window));

    // The ground's inks stand off too, by its own pixels: Black's square of the stub's plates.
    bench.run("ink.alone", json!({ "ink": "Black" }));
    bench.run("ink.black", json!({ "on": true }));
    let apart = bench.session.apart(bench.window).expect("a document");
    let mut ground = |on: bool| {
        mark_by(&mut bench, &stub, MISREGISTRATION, on);
        bench.view().ground.image.clone().expect("a ground")
    };
    let (shifted, still) = (ground(true), ground(false));
    let way = apart.offset("Black", still.ppi);
    assert_ne!(way, [0, 0], "over a pixel at {} ppi", still.ppi);
    let around = Region {
        x: 8,
        y: 8,
        width: 40,
        height: 40,
    };
    assert_eq!(went(&still, &shifted, around), way);
}

/// The distance's line in the window's section of Simulate Misregistration.
fn distance_line(bench: &Bench) -> Content {
    fn find(content: &Content) -> Option<Content> {
        match content {
            Content::Amount { key, .. } if key == "apart" => Some(content.clone()),
            Content::List(items) => items.iter().find_map(find),
            Content::Group { content, .. } => find(content),
            _ => None,
        }
    }
    let panel = bench.registrar.find_panel(QUALITY).expect("registered");
    let of = PanelView::new(&bench.session, bench.window).of(QUALITY);
    find(&panel.content(&of)).expect("the distance's line")
}

/// The distance the window's present treatment shifts by, in micrometers.
fn shifted_by(bench: &Bench) -> Option<u32> {
    let treatment = bench.view().treatment.clone()?;
    treatment.shift.as_ref().map(|shift| shift.apart.microns)
}

/// the distance's line, now the guest's, keeps its length field
/// with the key `units`, which the window's parse needs; a distance given in millimeters with
/// inches shown shifts by those millimeters.
#[test]
fn the_distance_stays_a_length() {
    let folder = Folder::new("182-press-length");
    let mut bench = registered(&folder, "off");
    bench.run("view.units", json!({ "unit": "in" }));
    bench.run("check.pick", pick(MISREGISTRATION, true));
    let Content::Amount { length, .. } = distance_line(&bench) else {
        unreachable!("an amount");
    };
    let length = length.expect("a length field");
    assert_eq!(
        (length.shown, length.key.as_str()),
        (Units::Inches, "units")
    );
    bench.run(
        "misregistration.apart",
        json!({ "apart": 0.1, "units": "mm" }),
    );
    assert_eq!(shifted_by(&bench), Some(100));
}

/// a session started from a form written with the old keys, each
/// off its default (the extensions registered first, then the stored form read, as View starts),
/// shows the old distance and Simulate Flexo's old numbers and folded graph, and its stored form
/// holds the extensions' entries alone, not the keys.
#[test]
fn press_settings_from_before() {
    let folder = Folder::new("182-press-before");
    let mut bench = registered(&folder, "off");
    let mut old: Value = serde_json::from_str(&bench.session.start_arrangement().to_json())
        .expect("the stored form");
    old["misregistration"] = json!(400);
    // Simulate Flexo's six, its stored names and the guest's.
    let flexo = [
        ("flexo_prints", "prints", json!(70)),
        ("flexo_range", "range", json!(400)),
        ("flexo_curve_prints", "curve_prints", json!(75)),
        ("flexo_curve_prints_on", "curve_prints_on", json!(true)),
        ("flexo_graph", "graph", json!(false)),
        ("flexo_whole", "whole", json!(true)),
    ];
    for (name, _, value) in &flexo {
        old[*name] = value.clone();
    }
    let old = Arrangement::from_json(&old.to_string()).expect("the old form");
    bench.session.set_start_arrangement(old);
    bench.run("check.pick", pick(MISREGISTRATION, true));
    let Content::Amount { value, .. } = distance_line(&bench) else {
        unreachable!("an amount");
    };
    assert_eq!((value, shifted_by(&bench)), (0.4, Some(400)));
    bench.run("check.pick", pick(FLEXO, true));
    let treatment = bench.view().treatment.as_deref().expect("a treatment");
    let numbers = Numbers {
        dot: 20,
        prints: 70,
        range: 400,
    };
    let by = &treatment.print.as_ref().expect("a print").by;
    assert_eq!(*by, Flexo::Numbers(numbers), "Prints at, Gain up to");
    let folded = section(&bench, bench.window).contains(&"> Graph".to_string());
    assert!(folded, "the graph folded");
    let stored: Value = serde_json::from_str(&bench.session.start_arrangement().to_json())
        .expect("the stored form");
    assert_eq!(
        stored["extension_settings"][MISREGISTRATION],
        json!({ "microns": 400 })
    );
    assert_eq!(stored.get("misregistration"), None, "the old key");
    let entry = (flexo.iter()).map(|(_, key, value)| (key.to_string(), value.clone()));
    let entry = Value::Object(entry.collect());
    assert_eq!(stored["extension_settings"][FLEXO], entry);
    for (name, _, _) in flexo {
        assert_eq!(stored.get(name), None, "the old key {name}");
    }
}
