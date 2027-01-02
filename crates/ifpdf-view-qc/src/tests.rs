


use std::collections::BTreeMap;
use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_view_document::testing::{
    ACV_UNTOUCHED, CSV_POINTS, MADE_ACV, MADE_POINTS, acv_file, amp_file, amp_untouched,
    curve_file, made_acv, made_amp, made_amp_tables, made_csv, made_curve, mm, pages_pdf,
};
use ifpdf_view_document::{Document, Tilt};
use ifpdf_view_drawing::{
    Drawn, EngineRender, InkKind, PREVIEW_OPTIONS, Plate, PlatesRequest, Print, Region, Render,
    ShownInk, ShownInks, TILE_SIDE, Tile, TileCache, TileKey, fetch, print, tile_region,
};

use super::*;

/// each level reads apart and within half a tenth's step of its value; sums over many
/// pixels in 64 bits; the file's 37 % and 50 % as their levels read.
#[test]
fn percent_rounds_half_up() {
    let mut last = None;
    for v in 0..=255u64 {
        let t = tenths(v, 1);
        assert!(
            last.is_none_or(|last| t > last),
            "v {v}: {t} after {last:?}"
        );
        assert!((t as f64 * 0.255 - v as f64).abs() <= 0.1275, "v {v}: {t}");
        last = Some(t);
    }
    for n in [3u64, 1 << 24] {
        for sum in [0, 1, n * 255 / 2, n * 255] {
            let t = tenths(sum, n);
            let off = (t as f64 * 0.255 * n as f64 - sum as f64).abs();
            assert!(off <= 0.1275 * n as f64, "n {n}, Σ {sum}: {t}");
        }
    }
    // Levels, not tints: the engine's plates give a file's tint p as v = ⌊s / 256⌋ of its 16-bit
    // sample s, so 37 % is v = 94 and 50 % is v = 127 ("49.8"); v = 128, the level above,
    // reads "50.2".
    assert_eq!(percent(94, 1), "36.9");
    assert_eq!(percent(128, 1), "50.2");
}

const PPI: u32 = 144;
const RASTER: (u32, u32) = (1000, 700);


fn c(x: u32, y: u32) -> u8 {
    ((x + 2 * y) % 256) as u8
}

fn s(x: u32, y: u32) -> u8 {
    255 - ((3 * x + y) % 256) as u8
}

fn t(x: u32, _: u32) -> u8 {
    255 - (x % 256) as u8
}

/// A plate's value at raster pixel (x, y).
type Value = fn(u32, u32) -> u8;

const PLATES: [(&str, Value); 3] = [("C", c), ("S", s), ("T", t)];


fn tiles() -> Vec<Arc<Tile>> {
    let mut tiles = Vec::new();
    for row in 0..RASTER.1.div_ceil(TILE_SIDE) {
        for column in 0..RASTER.0.div_ceil(TILE_SIDE) {
            let region = tile_region(column, row, RASTER);
            let plates = PLATES
                .iter()
                .map(|(name, value)| {
                    Plate::new(
                        *name,
                        None,
                        (region.y..region.y + region.height)
                            .flat_map(|y| (region.x..region.x + region.width).map(move |x| (x, y)))
                            .map(|(x, y)| value(x, y))
                            .collect::<Vec<u8>>(),
                    )
                })
                .collect();
            let key = TileKey {
                hash: [0; 32],
                options: PREVIEW_OPTIONS,
                page: 1,
                ppi: PPI,
                k: 1,
                column,
                row,
            };
            tiles.push(Arc::new(Tile {
                key,
                region,
                plates,
                lines: None,
                ring: None,
                free: false,
            }));
        }
    }
    tiles
}

fn inks() -> Vec<Ink> {
    ["C", "S", "T"]
        .map(|name| Ink {
            name: name.to_string(),
            counted: name != "T",
        })
        .to_vec()
}

/// The brute force over the formulas: the pixels whose centers lie in `rect`,
/// each plate's sum, the counted total's sum and maximum.
fn brute(rect: [f64; 4]) -> (u64, [u64; 3], u64, u32) {
    let [a, b, c_, d] = rect;
    let (x0, x1, y0, y1) = (a.min(c_), a.max(c_), b.min(d), b.max(d));
    let (mut pixels, mut sums, mut total, mut most) = (0, [0u64; 3], 0, 0);
    for y in 0..RASTER.1 {
        for x in 0..RASTER.0 {
            let center = |i: u32| (f64::from(i) + 0.5) * 72.0 / f64::from(PPI);
            let (cx, cy) = (center(x), center(y));
            if !(x0 <= cx && cx < x1 && y0 <= cy && cy < y1) {
                continue;
            }
            pixels += 1;
            let values = PLATES.map(|(_, value)| value(x, y));
            for (sum, v) in sums.iter_mut().zip(values) {
                *sum += u64::from(v);
            }
            let counted = u32::from(values[0]) + u32::from(values[1]);
            total += u64::from(counted);
            most = most.max(counted);
        }
    }
    (pixels, sums, total, most)
}

fn sums_of(reading: &Reading) -> [u64; 3] {
    ["C", "S", "T"].map(|name| reading.sums[name])
}

/// a pixel on each side of a tile seam, the point's pixel, areas across the tiles
/// against the brute force, a rectangle under a pixel, one past the edge, two abutting, cancel.
#[test]
fn readings_over_tiles() {
    let tiles = tiles();
    let inks = inks();
    let cancel = Cancel::new();
    let center = |x: u32, y: u32| [x, y].map(|i| (f64::from(i) + 0.5) * 72.0 / f64::from(PPI));
    for (x, y) in [(TILE_SIDE - 1, 0), (TILE_SIDE, 0)] {
        let region = pixel_region(center(x, y), PPI, RASTER).expect("on the raster");
        assert_eq!(
            (region.x, region.y, region.width, region.height),
            (x, y, 1, 1)
        );
        let reading = read(1, PPI, &tiles, region, &inks, &cancel).expect("read");
        assert_eq!(reading.pixels, 1);
        let values = PLATES.map(|(_, value)| u64::from(value(x, y)));
        assert_eq!(sums_of(&reading), values, "({x}, {y})");
        assert_eq!(reading.total_sum, values[0] + values[1]);
        assert_eq!(u64::from(reading.total_max), values[0] + values[1]);
    }
    let pixel = |at: [f64; 2]| pixel_region(at, PPI, RASTER).map(|r| (r.x, r.y));
    let scale = f64::from(PPI) / 72.0;
    let at = [123.3, 45.6];
    let want = at.map(|s| (s * scale).floor() as u32);
    assert_eq!(pixel(at), Some((want[0], want[1])));
    let far = [f64::from(RASTER.0) / scale, f64::from(RASTER.1) / scale];
    assert_eq!(pixel(far), Some((RASTER.0 - 1, RASTER.1 - 1)));
    assert_eq!(pixel([far[0] + 0.51 / scale, 1.0]), None);
    assert_eq!(pixel([1.0, far[1] + 0.51 / scale]), None);
    assert_eq!(pixel([-0.1, 1.0]), None);
    assert_eq!(pixel([-1e-4, 1.0]).map(|p| p.0), Some(0));

    let areas = [
        [200.2, 150.3, 300.7, 260.1],
        [300.7, 260.1, 200.2, 150.3],
        [480.0, 340.0, 520.0, 360.0],
        [0.0, 0.0, 500.0, 350.0],
    ];
    for rect in areas {
        let region = area_region(rect, PPI, RASTER).expect("an area");
        let reading = read(1, PPI, &tiles, region, &inks, &cancel).expect("read");
        let (pixels, sums, total, most) = brute(rect);
        assert_eq!(reading.pixels, pixels, "{rect:?}");
        assert_eq!(sums_of(&reading), sums, "{rect:?}");
        assert_eq!(reading.total_sum, total, "{rect:?}");
        assert_eq!(reading.total_max, most, "{rect:?}");
    }

    let small = [100.1, 100.1, 100.3, 100.3];
    assert_eq!(
        area_region(small, PPI, RASTER),
        pixel_region([100.2, 100.2], PPI, RASTER)
    );
    let past = area_region([480.0, 340.0, 520.0, 360.0], PPI, RASTER).expect("an area");
    assert_eq!(past.x + past.width, RASTER.0);
    assert_eq!(past.y + past.height, RASTER.1);
    let left = area_region([10.0, 10.0, 20.25, 30.0], PPI, RASTER).expect("an area");
    let right = area_region([20.25, 10.0, 30.0, 30.0], PPI, RASTER).expect("an area");
    let both = area_region([10.0, 10.0, 30.0, 30.0], PPI, RASTER).expect("an area");
    assert_eq!(left.x + left.width, right.x, "{left:?} {right:?}");
    assert_eq!(left.width + right.width, both.width);

    let canceled = Cancel::new();
    canceled.cancel();
    let region = area_region(areas[0], PPI, RASTER).expect("an area");
    assert_eq!(
        read(1, PPI, &tiles, region, &inks, &canceled),
        Err(Canceled)
    );
}

/// The raster of a page is the nearest whole number of pixels to a side, so the page may reach half
/// a pixel past it: there, on each edge and in the corner, the last pixel is read, and not farther.
#[test]
fn the_last_pixel_is_read_to_the_edge_of_the_page() {
    let page = [595.0, 842.0];
    for ppi in [300, 1200] {
        let scale = f64::from(ppi) / 72.0;
        let raster = page.map(|side| (side * scale).round() as u32);
        let pixel = |at| pixel_region(at, ppi, (raster[0], raster[1])).map(|one| [one.x, one.y]);
        let last = raster.map(|side| side - 1);
        assert_eq!(pixel([page[0], 0.0]), Some([last[0], 0]), "right at {ppi}");
        assert_eq!(pixel([0.0, page[1]]), Some([0, last[1]]), "bottom at {ppi}");
        assert_eq!(pixel(page), Some(last), "the corner at {ppi}");
        let to = |past: f64| raster.map(|side| (f64::from(side) + past) / scale);
        assert_eq!(pixel(to(0.49)), Some(last), "half a pixel past at {ppi}");
        let [x, y] = to(0.51);
        for beyond in [[x, 0.0], [0.0, y], [x, y]] {
            assert_eq!(pixel(beyond), None, "{beyond:?} at {ppi}");
        }
    }
}

/// An A4 page's raster at a ppi, as the engine counts it (⌈side · ppi / 72⌉).
fn a4(ppi: u32) -> (u32, u32) {
    let side = |pt: f64| (pt * f64::from(ppi) / 72.0).ceil() as u32;
    (side(595.276), side(841.89))
}

/// The bytes of the tiles of a region × plates, each tile as `tile_region` clips it.
fn bytes(rect: [f64; 4], ppi: u32, plates: u64) -> u64 {
    let raster = a4(ppi);
    let region = area_region(rect, ppi, raster).expect("an area");
    let first = (region.x / TILE_SIDE, region.y / TILE_SIDE);
    let last = (
        (region.x + region.width - 1) / TILE_SIDE,
        (region.y + region.height - 1) / TILE_SIDE,
    );
    let mut pixels = 0u64;
    for row in first.1..=last.1 {
        for column in first.0..=last.0 {
            let tile: Region = tile_region(column, row, raster);
            pixels += u64::from(tile.width) * u64::from(tile.height);
        }
    }
    pixels * plates
}

/// a small area keeps the setting; a whole A4 page of 68 plates drops to the largest ppi
/// whose tiles fit.
#[test]
fn held_reading_is_capped() {
    let square = [100.0, 100.0, 100.0 + 28.35, 100.0 + 28.35];
    assert_eq!(held_ppi(square, 300, 7, a4), 300);
    assert_eq!(held_ppi(square, 1200, 7, a4), 1200);
    let page = [0.0, 0.0, 595.276, 841.89];
    let ppi = held_ppi(page, 300, 68, a4);
    assert!(ppi < 300, "{ppi}");
    assert!(bytes(page, ppi, 68) <= METER_BYTES, "{ppi}");
    assert!(bytes(page, ppi + 1, 68) > METER_BYTES, "{ppi}");
}

/// A tile of `width` × 1 pixels at the raster's corner with the given planes.
fn strip(width: u32, planes: Vec<(String, Vec<u8>)>) -> Tile {
    Tile {
        key: TileKey {
            hash: [0; 32],
            options: PREVIEW_OPTIONS,
            page: 1,
            ppi: PPI,
            k: 1,
            column: 0,
            row: 0,
        },
        region: Region {
            x: 0,
            y: 0,
            width,
            height: 1,
        },
        plates: planes
            .into_iter()
            .map(|(name, samples)| Plate::new(name, None, samples))
            .collect(),
        lines: None,
        ring: None,
        free: false,
    }
}



#[test]
fn the_places_over_the_limit() {
    let names = |count: usize| (0..count).map(|i| format!("P{i}")).collect::<Vec<String>>();
    let what = |counted: Vec<String>, limit: u32| Over {
        counted,
        limit,
        sums: None,
    };
    let planes = names(4)
        .into_iter()
        .zip([[255, 255], [255, 255], [255, 255], [0, 1]].map(Vec::from));
    let edge = strip(2, planes.collect());
    assert_eq!(over(&edge, &what(names(4), LIMIT[0])), [0, 255]);

    let counted = what(vec!["C".to_string(), "S".to_string()], 100);
    let (mut marked, mut all) = (0, 0);
    for tile in tiles() {
        let r = tile.region;
        let want: Vec<u8> = (r.y..r.y + r.height)
            .flat_map(|y| (r.x..r.x + r.width).map(move |x| (x, y)))
            .map(|(x, y)| u32::from(c(x, y)) + u32::from(s(x, y)))
            .map(|total| if 100 * total > 255 * 100 { 255 } else { 0 })
            .collect();
        marked += want.iter().filter(|v| **v == 255).count();
        all += want.len();
        assert!(over(&tile, &counted) == want, "the tile at {r:?}");
    }
    assert!(0 < marked && marked < all, "both sides: {marked} of {all}");

    let full = names(258).into_iter().map(|name| (name, vec![255]));
    let deep = strip(1, full.collect());
    assert_eq!(over(&deep, &what(names(258), LIMIT[2])), [255]);
}

/// the masks by a page's sums against the definition worked out pixel by pixel:
/// a pixel of the view is marked where a pixel of the measurement under it is over. On 2 × 2
/// blocks of 512 with ragged far edges, at view ppis under, at and over the measurement's. With
/// cells of one pixel the two are equal; with 3, which divides neither 512 nor the page, no place
/// is missing and each mark more lies within a cell of one.
#[test]
fn the_sums_mark_every_place_under_a_pixel() {
    const SIDE: u32 = 512;
    let page: Vec<Tile> = tiles().iter().map(|tile| (**tile).clone()).collect();
    let left_out = std::collections::BTreeSet::from(["T".to_string()]);
    let sums = |cell: u32| {
        let blocks = (0..2).flat_map(|row| (0..2).map(move |column| (column, row)));
        let blocks = blocks.map(|(column, row)| {
            let (x, y) = (column * SIDE, row * SIDE);
            let region = Region {
                x,
                y,
                width: SIDE.min(RASTER.0 - x),
                height: SIDE.min(RASTER.1 - y),
            };
            block_sums(&page, region, cell, &left_out)
        });
        let sums = Sums::new((1, PPI), RASTER, SIDE, cell, blocks.collect());
        Some(PageSums(Arc::new(sums.expect("every block is there"))))
    };
    let what = |limit: u32, sums: Option<PageSums>| Over {
        counted: vec!["C".to_string(), "S".to_string()],
        limit,
        sums,
    };
    let bare = |ppi: u32, region: Region| {
        let mut tile = strip(1, Vec::new());
        (tile.key.ppi, tile.region) = (ppi, region);
        tile
    };
    let total = |x: u32, y: u32| u32::from(c(x, y)) + u32::from(s(x, y));
    // The view's pixels: few to the page, one to one, and many to a pixel of the measurement, there
    // at the edge between two blocks and at the page's far corner, a pixel past it too.
    let at = |ppi: u32, x: u32, y: u32, width: u32, height: u32| {
        let (x, y) = (x * ppi / PPI, y * ppi / PPI);
        (
            ppi,
            Region {
                x,
                y,
                width,
                height,
            },
        )
    };
    let views = [
        at(50, 0, 0, 348, 244),
        at(PPI, 0, 0, 1000, 700),
        at(400, 480, 480, 300, 300),
        at(400, 900, 600, 279, 279),
    ];
    // 2 pixels of 1000 are over 195 %, so that a place stands alone.
    let limit = 195;
    let over_at: Vec<bool> = (0..RASTER.1)
        .flat_map(|y| (0..RASTER.0).map(move |x| (x, y)))
        .map(|(x, y)| 100 * total(x, y) > 255 * limit)
        .collect();
    // Whether a pixel of the measurement is over among those under a view's, `more` around them.
    let under = |ppi: u32, (x, y): (u32, u32), more: u32| {
        let along = |at: u32, length: u32| {
            let first = (at * PPI / ppi).min(length - 1);
            let last = (((at + 1) * PPI).div_ceil(ppi) - 1).min(length - 1);
            first.saturating_sub(more)..=(last + more).min(length - 1)
        };
        along(y, RASTER.1).any(|y| {
            let row = (y * RASTER.0) as usize;
            along(x, RASTER.0).any(|x| over_at[row + x as usize])
        })
    };
    for cell in [1, 3] {
        let sums = sums(cell);
        for (ppi, r) in views {
            let mask = over(&bare(ppi, r), &what(limit, sums.clone()));
            assert_eq!(mask.len(), (r.width * r.height) as usize);
            let (mut marked, mut more) = (0, 0);
            let places =
                (r.y..r.y + r.height).flat_map(|y| (r.x..r.x + r.width).map(move |x| (x, y)));
            for (place, byte) in places.zip(&mask) {
                let want = under(ppi, place, 0);
                marked += usize::from(want);
                let at = format!("cell {cell}, {ppi} ppi, {place:?}");
                if *byte == 0 {
                    assert!(!want, "{at}: a place is lost");
                } else if !want {
                    more += 1;
                    assert!(
                        cell > 1 && under(ppi, place, cell - 1),
                        "{at}: no place near"
                    );
                }
            }
            assert!(0 < marked && marked < mask.len(), "{ppi} ppi: {marked}");
            assert_eq!(more > 0, cell > 1, "cell {cell}, {ppi} ppi: {more} more");
        }
    }
    // (205, 153) holds two full plates: at 200 % it is not over.
    assert_eq!(total(205, 153), 510);
    let whole = bare(views[0].0, views[0].1);
    let marks = |limit: u32| over(&whole, &what(limit, sums(1))).contains(&255);
    assert_eq!((marks(200), marks(199)), (false, true), "at the limit");
    // A tile of another page is read by its own samples.
    let mut other = page[0].clone();
    other.key.page = 2;
    let by = |sums: Option<PageSums>| over(&other, &what(limit, sums));
    assert_eq!(by(sums(3)), by(None), "of another page");
}

/// `dot` of a tint is the sample the engine's plate holds for it: squares of
/// DeviceCMYK cyan at every whole percent to 50 and at tints between them.
#[test]
fn the_dot_is_the_engines_sample() {
    let tints: Vec<u32> = (1..=50)
        .map(|percent| percent * 10)
        .chain([3, 4, 15, 24, 88])
        .collect();
    // Squares of 8 mm, ten a row, in cells of 10 mm.
    let corner = |index: usize| [(index % 10) as f32, (index / 10) as f32].map(|at| 10.0 * at);
    let page = [100.0, 60.0];
    let content: String = tints
        .iter()
        .enumerate()
        .map(|(index, tenths)| {
            let [left, top] = corner(index);
            let tint = format!("{}.{:03}", tenths / 1000, tenths % 1000);
            let (x, y) = (mm(left + 1.0), mm(page[1] - top - 9.0));
            format!("{tint} 0 0 0 k {x} {y} {} {} re f\n", mm(8.0), mm(8.0))
        })
        .collect();
    let pdf = pages_pdf(
        mm(page[0]),
        mm(page[1]),
        &[("<< >>".to_string(), content.into_bytes())],
    );
    let document = Document::open(pdf).expect("the page opens");
    let raster = EngineRender.raster(&document, 1, 72).expect("the raster");
    let request = PlatesRequest {
        page: 1,
        ppi: 72,
        region: Region {
            x: 0,
            y: 0,
            width: raster.0,
            height: raster.1,
        },
        max_k: 1,
        kept: None,
        cancel: Cancel::new(),
        drawn: Drawn::default(),
        spots: None,
        ceiling: 1,
        rough: false,
    };
    let cache = TileCache::new(1 << 30, None);
    let tiles = fetch(&cache, &EngineRender, &document, &request).expect("the plates");
    let cyan = [Ink {
        name: "Cyan".to_string(),
        counted: true,
    }];
    let off: Vec<(u32, u64, u8)> = tints
        .iter()
        .enumerate()
        .filter_map(|(index, tenths)| {
            let center = corner(index).map(|at| f64::from(mm(at + 5.0)));
            let region = pixel_region(center, 72, raster).expect("on the page");
            let reading = read(1, 72, &tiles, region, &cyan, &Cancel::new()).expect("read");
            let v = reading.sums.get("Cyan").copied().unwrap_or(0);
            (v != u64::from(dot(*tenths))).then_some((*tenths, v, dot(*tenths)))
        })
        .collect();
    assert!(off.is_empty(), "tenths, the engine's, `dot`'s: {off:?}");
}



#[test]
fn the_places_with_a_weak_ink() {
    // Cyan, Magenta, Yellow in percent, and whether the place is marked.
    let cases = [
        ([0, 0, 0], false),
        ([1, 0, 0], true),
        ([80, 1, 0], true),
        ([1, 1, 0], true),
        ([2, 0, 0], false),
        ([30, 20, 10], false),
    ];
    let names = ["Cyan", "Magenta", "Yellow"].map(String::from);
    let planes = names.iter().enumerate().map(|(ink, name)| {
        let samples = cases.iter().map(|(tints, _)| dot(tints[ink] * 10));
        (name.clone(), samples.collect())
    });
    let tile = strip(cases.len() as u32, planes.collect());
    let marks = |tenths: u32| {
        let what = Weak {
            inks: names
                .iter()
                .map(|ink| (ink.clone(), Some(dot(tenths))))
                .collect(),
        };
        Marks::Weak(what).mask(&tile)
    };
    let want = cases.map(|(_, marked)| if marked { 255 } else { 0 });
    assert_eq!(marks(DOT[0]), want, "at 2 %");
    assert_eq!(marks(0), [0; 6], "at 0 %");
}

/// the rule, a pixel a case: the number of the asked inks
/// with a sample over 0, the least one too; 255 for 255 and more.
#[test]
fn the_places_where_inks_overlap() {
    // The samples of Cyan, Magenta, Yellow and "S", which is not asked, and the number.
    let cases = [
        ([0, 0, 0, 0], 0),
        ([255, 0, 0, 0], 1),
        ([1, 255, 0, 0], 2),
        ([0, 1, 1, 0], 2),
        ([90, 128, 255, 0], 3),
        ([0, 0, 200, 200], 1),
    ];
    let planes = ["Cyan", "Magenta", "Yellow", "S"].iter().enumerate();
    let planes = planes.map(|(ink, name)| {
        let samples = cases.iter().map(|(samples, _)| samples[ink]);
        (name.to_string(), samples.collect())
    });
    let tile = strip(cases.len() as u32, planes.collect());
    // "Black" has no plate in the tile.
    let inks = ["Black", "Cyan", "Magenta", "Yellow"].map(String::from);
    let what = Overlap {
        inks: inks.to_vec(),
    };
    assert_eq!(Marks::Overlap(what).mask(&tile), cases.map(|(_, n)| n));

    let names: Vec<String> = (0..300).map(|ink| format!("Ink {ink}")).collect();
    let deep = strip(
        1,
        names.iter().map(|name| (name.clone(), vec![9])).collect(),
    );
    assert_eq!(overlap(&deep, &Overlap { inks: names }), [255], "300 inks");
}

/// Numbers in tenths of a percent.
fn numbers([dot, prints, range]: [u32; 3]) -> Flexo {
    Flexo::Numbers(Numbers { dot, prints, range })
}



#[test]
fn the_print_of_a_sample() {
    let file = [0, 10, 20, 30, 50, 100, 250, 500, 750];
    let result = [0, 0, 50, 59, 78, 125, 266, 500, 750];
    let table = numbers([20, 50, 500]).table("Cyan");
    for (tint, want) in file.into_iter().zip(result) {
        let (out, want) = (table[usize::from(dot(tint))], dot(want));
        assert!(out.abs_diff(want) <= 1, "{tint}: {out} for {want}");
    }
    let same = |table: &[u8; 256], from: u8| (from..=255).all(|v| table[usize::from(v)] == v);
    assert!(same(&table, dot(500)), "from Gain up to on");
    // The dot past both numbers: the range ends under it.
    assert!(same(&numbers([500, 50, 400]).table("Cyan"), dot(500)));
    assert!(
        same(&numbers([0, 50, 500]).table("Cyan"), 0),
        "no minimum dot"
    );
    // Prints at under the dot: the larger rules.
    let over = numbers([60, 50, 500]).table("Cyan");
    assert_eq!(over[usize::from(dot(60))], dot(60));
}

/// an ink is lost on the print exactly where Highlight Break marks it at the same minimum
/// dot, every sample of it beside a strong one that stays. By a curve per ink each is lost under
/// its own number, and one that never prints everywhere, its solid too.
#[test]
fn lost_is_marked() {
    let names = ["Cyan", "Black"].map(String::from);
    let every = (0..=u8::MAX).collect::<Vec<u8>>();
    let beside = vec![200; 256];
    let samples = [
        [&every[..], &beside].concat(),
        [&beside[..], &every].concat(),
    ];
    let tile = strip(512, names.iter().cloned().zip(samples.clone()).collect());
    let ink = |name: &String| ShownInk {
        name: name.clone(),
        color: None,
        kind: InkKind::Normal,
        opacity: 0,
    };
    let shown = ShownInks {
        inks: names.iter().map(ink).collect(),
        ..ShownInks::default()
    };
    let by = |curve: &Arc<Curve>, dot, prints| {
        Flexo::Curve(Curved {
            curve: Arc::clone(curve),
            compensated: true,
            dot,
            prints,
            inks: BTreeMap::new(),
        })
    };
    let made = Arc::new(curve(&made_curve(3)));
    // Straight lines, Cyan's and Black's own, the rest untouched: Cyan prints from ink 26 of 255,
    // 10.2 %, Black from 16, 6.3 %; or Black never.
    let own = |black: &[[u16; 2]]| {
        let same = ACV_UNTOUCHED;
        let curves = [same, &[[0, 0], [230, 255]], same, same, black];
        Arc::new(curve(&acv_file(4, &curves)))
    };
    let later = by(&own(&[[0, 0], [240, 255]]), 20, None);
    let never = by(&own(&[[0, 255], [255, 255]]), 20, Some(50));
    let from = |ink| later.table(ink).iter().position(|out| *out > 0);
    assert_eq!(["Cyan", "Black"].map(from), [Some(26), Some(16)]);
    assert_eq!(never.table("Black"), [0; 256], "its solid too");

    let ways = [[20, 50, 500], [4, 50, 500], [500, 50, 400]].map(numbers);
    let one = [31, 50].map(|dot| by(&made, dot, None));
    for of in ways.into_iter().chain(one).chain([later, never]) {
        let tables = (names.iter()).map(|name| (name.clone(), Arc::new(of.table(name))));
        let by = Print {
            tables: tables.collect(),
        };
        let out = print(&tile, &shown, &by).expect("the print differs");
        let own = |name: &String| (name.clone(), of.dot_of(name, of.dot()).map(dot));
        let what = Weak {
            inks: names.iter().map(own).collect(),
        };
        let printed = names
            .each_ref()
            .map(|name| &out.plate(name).expect("shown").samples);
        let lost = (0..512).map(|at| {
            let mut inks = samples.iter().zip(printed);
            inks.any(|(file, out)| file[at] > 0 && out[at] == 0)
        });
        let marked = weak(&tile, &what);
        assert!(lost.eq(marked.iter().map(|mark| *mark == 255)), "{of:?}");
    }
}

/// A curve read, or the test fails with its refusal.
fn curve(bytes: &[u8]) -> Curve {
    Curve::read(bytes).unwrap_or_else(|refused| panic!("{refused:?}"))
}

/// Lines of text, a line a point.
fn lines(points: &[[f64; 2]]) -> Vec<u8> {
    points
        .iter()
        .map(|[x, y]| format!("{x};{y}\n"))
        .collect::<String>()
        .into_bytes()
}

/// the made file through both of its prints, at percents computed from its
/// points and its compensation by hand; its first printing points.
#[test]
fn the_made_file_reads() {
    let made = curve(&made_curve(3));
    let at = [2.0, 5.0, 10.0, 20.0, 50.0, 75.0];
    let points = [2.88, 7.2, 14.4, 25.05, 51.85, 72.45];
    let compensated = [0.0, 4.97, 10.16, 20.5, 50.41, 75.12];
    for (x, [plain, plates]) in at
        .into_iter()
        .zip(points.into_iter().zip(compensated).map(<[f64; 2]>::from))
    {
        for (out, want) in [
            (made.on_print(Of::Common, x, false), plain),
            (made.on_print(Of::Common, x, true), plates),
        ] {
            assert!((out - want).abs() <= 0.02, "{x}: {out} for {want}");
        }
    }
    assert_eq!(
        (made.first(Of::Common, false), made.first(Of::Common, true)),
        (0, 31)
    );
    assert!(made.compensates() && !made.newer() && !made.weakens());
    assert_eq!(made.points(), MADE_POINTS);
}

/// The percent of `ink` of 255.
fn of_255(ink: f64) -> f64 {
    ink * 100.0 / 255.0
}

/// the made `.acv` file. By its own points each ink's curve puts out the value
/// 195, which the common curve makes 215, 40 of 255 of ink: Cyan from the value 155, Magenta 205,
/// Yellow 120, Black 225, and the common curve alone from 195. Between points a natural cubic
/// spline: of three at even steps with the outputs a, b, c its second derivative at the middle one
/// is 3 (a − 2b + c) / 2h², so at the middle of the first step it is
/// (a + b) / 2 − 3 (a − 2b + c) / 32: of (3, 0), (129, 200), (255, 255) at 66
/// 100 + 3 · 145 / 32 = 113.59375, where a straight line has 100.
#[test]
fn the_made_acv_reads() {
    let made = curve(&made_acv(5));
    assert!(made.per_ink() && !made.past() && !made.weakens() && !made.compensates());
    let near = |out: f64, want: f64, what: &str| {
        assert!((out - want).abs() <= 0.02, "{what}: {out} for {want}");
    };
    for (of, value) in [
        (Of::Cyan, 155.0),
        (Of::Magenta, 205.0),
        (Of::Yellow, 120.0),
        (Of::Black, 225.0),
        (Of::Common, 195.0),
    ] {
        let out = made.on_print(of, of_255(255.0 - value), false);
        near(out, of_255(40.0), &format!("{of:?}"));
    }
    let bent: &[[u16; 2]] = &[[3, 0], [129, 200], [255, 255]];
    let bent = curve(&acv_file(5, &[ACV_UNTOUCHED, bent]));
    let out = bent.on_print(Of::Cyan, of_255(255.0 - 66.0), false);
    near(out, of_255(255.0 - 113.59375), "between points");
    assert_eq!(curve(&made_acv(4)), made, "of version 4");
}

/// An `.amp` read, or the test fails with its refusal.
fn tables_read(bytes: &[u8]) -> Curve {
    Curve::read_amp(bytes).unwrap_or_else(|refused| panic!("{refused:?}"))
}

/// the made `.amp` file. By its tables, ink k of 255 is the value 255 − k; the
/// common table leaves a value up to 240 and makes any over it 255, after the ink's own. Cyan's
/// 204 is 204² / 255 = 163, ink 92; Magenta's 153 is 255 − 102² / 255 = 215, ink 40, its 193 is
/// 240, ink 15, and its 195 is 241, over the common table's jump: none. Yellow's 125 and 135 are
/// turned to 135 and 125, ink 120 and 130; Black's 100 stays, ink 155.
#[test]
fn the_made_amp_reads() {
    let made = tables_read(&made_amp());
    assert!(made.per_ink() && !made.past() && !made.compensates() && made.is_sound());
    for (of, value, ink) in [
        (Of::Cyan, 204.0, 92.0),
        (Of::Magenta, 153.0, 40.0),
        (Of::Magenta, 193.0, 15.0),
        (Of::Magenta, 195.0, 0.0),
        (Of::Yellow, 125.0, 120.0),
        (Of::Yellow, 135.0, 130.0),
        (Of::Black, 100.0, 155.0),
    ] {
        let out = made.on_print(of, of_255(255.0 - value), false);
        assert!((out - of_255(ink)).abs() <= 0.02, "{of:?} {value}: {out}");
    }
    // The jump stays one: none below ink 15, then the file's own tint, at every ink.
    for ink in 0..=255 {
        let out = made.on_print(Of::Common, of_255(f64::from(ink)), false);
        let want = if ink < 15 { 0.0 } else { f64::from(ink) };
        assert!((out - of_255(want)).abs() <= 0.02, "ink {ink}: {out}");
    }
}

/// on the page a cut-off of a table leaves no sample under it and keeps the first
/// over it, whichever way the tenth of a percent nearest its step lies.
#[test]
fn a_cut_off_stays_one_on_the_page() {
    for cut in [7, 10, 32, 203] {
        let table = std::array::from_fn(|v| if v > 255 - cut { 255 } else { v as u8 });
        let by = Flexo::Curve(Curved {
            curve: Arc::new(tables_read(&amp_file(&[amp_untouched(), table]))),
            compensated: false,
            dot: 0,
            prints: None,
            inks: BTreeMap::new(),
        });
        let first = by.table("Cyan").iter().position(|out| *out > 0);
        assert_eq!(first, Some(cut));
    }
}

/// by the number of its tables a file is the file of five with the tables not named
/// untouched; a later table that changes something is left out and said.
#[test]
fn an_amp_by_the_number_of_its_tables() {
    let [common, cyan, magenta, yellow, _] = made_amp_tables();
    let same = amp_untouched();
    let black: [u8; 256] = std::array::from_fn(|v| (v / 2) as u8);
    let five = |tables: [[u8; 256]; 5]| tables_read(&amp_file(&tables));
    let few = [common, cyan, magenta, yellow, black];
    for (count, want) in [
        (1, [common, same, same, same, same]),
        (2, [common, cyan, same, same, same]),
        (4, [common, cyan, magenta, yellow, same]),
    ] {
        assert_eq!(tables_read(&amp_file(&few[..count])), five(want), "{count}");
    }
    let three = tables_read(&amp_file(&[cyan, magenta, yellow]));
    assert_eq!(three, five([same, cyan, magenta, yellow, same]), "three");
    for (sixth, past) in [(same, false), (cyan, true)] {
        let six = [&few[..], &[sixth]].concat();
        let read = tables_read(&amp_file(&six));
        assert_eq!(read.past(), past);
        for of in Of::PROCESS.into_iter().chain([Of::Common]) {
            let table = |curve: &Curve| {
                (0..=255)
                    .map(|ink| curve.on_print(of, of_255(f64::from(ink)), false))
                    .collect::<Vec<f64>>()
            };
            assert_eq!(table(&read), table(&five(few)), "{of:?}");
        }
    }
    let nineteen = [&few[..], &[same; 14]].concat();
    assert_eq!(tables_read(&amp_file(&nineteen)), five(few), "19");
}

/// the refusals of an `.amp` file.
#[test]
fn tables_that_are_no_curve() {
    let [common, cyan, ..] = made_amp_tables();
    let same = amp_untouched();
    // Nothing prints under 61 %: every value over 100 becomes none.
    let late: [u8; 256] = std::array::from_fn(|v| if v > 100 { 255 } else { v as u8 });
    let only_sixth = [&[same; 5][..], &[cyan]].concat();
    let whole = made_amp();
    let refused = [
        (Vec::new(), Refused::Damaged),
        (whole[..255].to_vec(), Refused::Damaged),
        ([&whole[..], &[0]].concat(), Refused::Damaged),
        (amp_file(&[common; 20]), Refused::Damaged),
        (amp_file(&[same]), Refused::Points),
        (amp_file(&[same; 5]), Refused::Points),
        (amp_file(&only_sixth), Refused::Points),
        (amp_file(&[late]), Refused::Nothing),
        (vec![0; (CURVE_BYTES / 256 + 1) * 256], Refused::Form),
    ];
    for (bytes, want) in refused {
        assert_eq!(Curve::read_amp(&bytes), Err(want), "{} bytes", bytes.len());
    }
}

/// bytes that begin as another form does are tables all the same.
#[test]
fn an_amp_that_begins_like_another_form() {
    let begins = |first: &[u8], count: usize| {
        let mut table = amp_untouched();
        table[..first.len()].copy_from_slice(first);
        let mut tables = vec![amp_untouched(); count];
        tables[0] = table;
        amp_file(&tables)
    };
    for (first, count) in [
        (&[0, 4][..], 1),
        (&[0, 5][..], 1),
        (&[0xCC, 0xCF, 0xCB, 0xC0][..], 5),
        (&[0, 0, 0, 0][..], 2),
    ] {
        let bytes = begins(first, count);
        let read = tables_read(&bytes);
        let out = read.on_print(Of::Common, 100.0, false);
        let want = of_255(255.0 - f64::from(first[0]));
        assert!((out - want).abs() <= 0.02, "{first:?}: {out}");
    }
}

/// beyond a curve's first and last points it stays at their values, and where
/// its spline runs over 255 it is cut: at the value 135 the one here comes to about 260.
#[test]
fn an_acv_past_its_ends() {
    let points: &[[u16; 2]] = &[[20, 40], [100, 250], [170, 250], [230, 240]];
    let made = curve(&acv_file(4, &[points]));
    let print = |value: f64| made.on_print(Of::Common, of_255(255.0 - value), false);
    for (value, out) in [(20.0, 40.0), (7.0, 40.0), (0.0, 40.0), (255.0, 240.0)] {
        assert!(
            (print(value) - of_255(255.0 - out)).abs() <= 0.02,
            "{value}"
        );
    }
    assert_eq!(print(135.0), 0.0, "over 255");
    assert!(made.is_sound());
    let by = Flexo::Curve(Curved {
        curve: Arc::new(made),
        compensated: false,
        dot: 0,
        prints: None,
        inks: BTreeMap::new(),
    });
    assert_eq!(by.table("Cyan")[0], 0, "no ink stays no ink");
}

/// the points under the least minimum dot are passed over, so neither a compensation that
/// changes nothing nor a curve that prints its every tenth double has a first printing point.
#[test]
fn no_false_first_printing_point() {
    let even = (0..256)
        .map(|i| f64::from(i) * 100.0 / 255.0)
        .collect::<Vec<f64>>();
    let same = curve(&curve_file(
        &[[0.0, 0.0], [50.0, 50.0], [100.0, 100.0]],
        &even,
        3,
    ));
    let mut tenths = (1..=20)
        .map(|t| [f64::from(t) / 10.0, f64::from(t) / 5.0])
        .collect::<Vec<_>>();
    tenths.push([100.0, 100.0]);
    let double = curve(&lines(&tenths));
    for (name, of) in [("compensation", &same), ("tenths", &double)] {
        assert_eq!(
            [of.first(Of::Common, false), of.first(Of::Common, true)],
            [0, 0],
            "{name}"
        );
    }
}

/// the made CSV written in other ways is the same curve.
#[test]
fn a_csv_written_in_other_ways() {
    let want = curve(&made_csv());
    let by = |separator: &str, decimal: &str| {
        let line = |[x, y]: [f64; 2]| format!("{x}{decimal}0{separator}{y}{decimal}0\n");
        CSV_POINTS.map(line).concat()
    };
    let utf16 = |big: bool| {
        let text = by(";", ".");
        let units = std::iter::once(0xFEFF).chain(text.encode_utf16());
        let pair = |u: u16| {
            if big {
                u.to_be_bytes()
            } else {
                u.to_le_bytes()
            }
        };
        units.flat_map(pair).collect::<Vec<u8>>()
    };
    let mut shuffled = CSV_POINTS.to_vec();
    shuffled.reverse();
    shuffled.retain(|p| p[0] != 5.0);
    shuffled.splice(2..2, [[5.0, 11.0], [5.0, 13.0]]);
    let ways = [
        ("tab", by("\t", ".").into_bytes()),
        ("semicolon", by(";", ".").into_bytes()),
        ("comma", by(",", ".").into_bytes()),
        ("decimal comma", by(";", ",").into_bytes()),
        (
            "heading with a comma",
            format!("File, print\n{}", by(";", ",")).into_bytes(),
        ),
        (
            "percent signs",
            CSV_POINTS
                .map(|[x, y]| format!("{x} %;{y}%\n"))
                .concat()
                .into_bytes(),
        ),
        (
            "byte order mark",
            [&[0xEF, 0xBB, 0xBF][..], by(";", ".").as_bytes()].concat(),
        ),
        ("UTF-16 little end first", utf16(false)),
        ("UTF-16 big end first", utf16(true)),
        (
            "CRLF, empty cells",
            by(";", ".").replace('\n', ";;\r\n").into_bytes(),
        ),
        ("out of order, twice", lines(&shuffled)),
    ];
    for (name, bytes) in ways {
        assert_eq!(Curve::read(&bytes).as_ref(), Ok(&want), "{name}");
    }
}

/// a file of each kind of refusal, the near misses
/// beside them.
#[test]
fn files_that_are_no_curve() {
    let mut new_form = made_curve(3);
    new_form[0x1FF] = 0x13;
    let negative = curve_file(&[[0.0, 0.0], [-1.0, 5.0], [100.0, 100.0]], &[], 3);
    let many = (0..=1001)
        .map(|t| [f64::from(t) / 20.0, f64::from(t) / 20.0])
        .collect::<Vec<_>>();
    // The `.acv` form.
    let steps = |count: u16| (0..count).map(|i| [i, i + 1]).collect::<Vec<[u16; 2]>>();
    let acv = |points: &[[u16; 2]]| acv_file(4, &[points]);
    let one = &MADE_ACV[..1];
    // By this common curve the file prints from 61 %, by Cyan's over it from 34 %.
    let late: &[[u16; 2]] = &[[0, 0], [100, 255]];
    let sooner: &[[u16; 2]] = &[[0, 0], [255, 150]];
    let refused = [
        (acv(&steps(1)), Refused::Damaged),
        (acv(&steps(20)), Refused::Damaged),
        (acv(&[[0, 0], [255, 256]]), Refused::Damaged),
        (acv(&[[0, 0], [256, 255]]), Refused::Damaged),
        (acv(&[[0, 0], [90, 80], [90, 95]]), Refused::Damaged),
        (acv(&[[0, 0], [90, 80], [40, 95]]), Refused::Damaged),
        (acv_file(4, &[]), Refused::Damaged),
        (acv_file(4, &one.repeat(20)), Refused::Damaged),
        ([made_acv(4), vec![0]].concat(), Refused::Damaged),
        ([made_acv(4), vec![0; 2]].concat(), Refused::Damaged),
        (made_acv(1), Refused::Form),
        (made_acv(2), Refused::Form),
        (acv_file(4, &[ACV_UNTOUCHED; 5]), Refused::Points),
        (acv(late), Refused::Nothing),
        (b"1;3\n".repeat(300_000), Refused::Form),
        (vec![0x31, 0x3B, 0x80, 0x0A], Refused::Form),
        (new_form, Refused::Form),
        (b"<?xml version=\"1.0\"?><curve/>".to_vec(), Refused::Xml),
        (vec![0; 512], Refused::Short),
        (b"File;Print\n1;3\n\n2;x\n".to_vec(), Refused::Line(4)),
        (b"1;3\n101;5\n".to_vec(), Refused::Line(2)),
        (b"1;3\n50;105.1\n".to_vec(), Refused::Line(2)),
        (b"1;3\n2;-6\n".to_vec(), Refused::Line(2)),
        (b"1;3\n2;6e0\n".to_vec(), Refused::Line(2)),
        (b"1;3;4\n".to_vec(), Refused::Columns(1)),
        (b"0;0\n0.5;0.6\n1;1\n".to_vec(), Refused::Fractions),
        (negative, Refused::Damaged),
        (b"0;0\n100;100\n".to_vec(), Refused::Points),
        (lines(&many), Refused::Many),
        (b"0;0\n60;0\n61;5\n".to_vec(), Refused::Nothing),
    ];
    for (bytes, want) in refused {
        assert_eq!(Curve::read(&bytes), Err(want));
    }
    let print = curve(b"1;3\n50;105\n");
    assert_eq!(
        print.on_print(Of::Common, 50.0, false),
        100.0,
        "105 on the print is 100"
    );
    assert!(
        Curve::read(b"0;0\n0.5;0.6\n1.5;1.6\n").is_ok(),
        "parts of 1.5"
    );
    let one_prints = curve(&acv_file(4, &[late, sooner]));
    let firsts = [Of::Common, Of::Cyan].map(|of| one_prints.first(of, false) / 10);
    assert_eq!((firsts, one_prints.is_sound()), ([61, 33], true));
    for (sixth, past) in [(ACV_UNTOUCHED, false), (late, true)] {
        let six = [&MADE_ACV[..], &[sixth]].concat();
        assert_eq!(curve(&acv_file(4, &six)).past(), past);
    }
}

/// the made file cut at every length, and each number of its two lists' heads at -1, the
/// least and the greatest: a curve or a refusal, never the end of the program.
#[test]
fn broken_never_ends_the_program() {
    let made = made_curve(3);
    for length in 0..made.len() {
        let _ = Curve::read(&made[..length]);
    }
    for at in (0x200..=0x214).step_by(4) {
        for n in [-1, i32::MIN, i32::MAX] {
            let mut broken = made.clone();
            broken[at..at + 4].copy_from_slice(&n.to_be_bytes());
            let _ = Curve::read(&broken);
        }
    }
    let made = made_acv(4);
    for length in 0..made.len() {
        assert!(Curve::read(&made[..length]).is_err(), "cut at {length}");
    }
    // Cut at the end of a table, an `.amp` file is one of fewer tables.
    let made = made_amp();
    for length in 0..made.len() {
        let whole = length > 0 && length % 256 == 0;
        assert_eq!(
            Curve::read_amp(&made[..length]).is_ok(),
            whole,
            "cut at {length}"
        );
    }
}

/// a curve that mostly weakens the ink is told apart; a zero up to 3 % prints from 4.
#[test]
fn a_curve_that_weakens() {
    let exchanged = CSV_POINTS.map(|[x, y]| [y, x]);
    let gains = [[10.0, 10.0], [25.0, 17.0], [50.0, 20.0], [75.0, 15.0]];
    assert!(!curve(&made_csv()).weakens());
    assert!(curve(&lines(&exchanged)).weakens());
    assert!(curve(&lines(&gains)).weakens());
    let zero = curve(b"1;0\n2;0\n3;0\n4;9\n");
    assert_eq!(zero.first(Of::Common, false), 40);
}



#[test]
fn the_print_by_a_curve() {
    let by = |prints| {
        Flexo::Curve(Curved {
            curve: Arc::new(curve(&made_csv())),
            compensated: false,
            dot: 30,
            prints,
            inks: BTreeMap::new(),
        })
        .table("Cyan")
    };
    let check = |table: [u8; 256], rows: &[(u32, u32)]| {
        for (tint, want) in rows {
            let (out, want) = (table[usize::from(dot(10 * tint))], dot(10 * want));
            assert!(out.abs_diff(want) <= 1, "{tint}: {out} for {want}");
        }
    };
    let rows = [
        (1, 0),
        (2, 0),
        (3, 8),
        (5, 12),
        (10, 20),
        (25, 42),
        (50, 70),
        (75, 90),
    ];
    check(by(None), &rows);
    check(by(Some(100)), &[(1, 0), (2, 0), (3, 10), (5, 12)]);
}

/// how far and which way the inks go. No pair ever stands further apart than D, in
/// integers; from a pixel on every ink moves; D doubled goes the same way twice as far; the way is
/// one at every zoom; another number, file or name has another.
#[test]
fn no_two_inks_further_apart_than_d() {
    const INKS: [&str; 4] = ["Cyan", "Black", "PANTONE 485 C", "Лак"];
    let apart = |microns: u32, file: u8, seed: u32| Apart {
        microns,
        document: [file; 32],
        seed,
        tilt: Tilt::NONE,
    };
    let mut ways = std::collections::HashSet::new();
    for seed in 0..200 {
        let [near, far] = [200, 400].map(|microns| apart(microns, 7, seed));
        for ink in INKS {
            for ppi in [264, 4608] {
                let [x, y] = near.offset(ink, ppi).map(i128::from);
                let d = 200 * i128::from(ppi);
                // D in pixels is microns · ppi / 25400.
                let twice = (2 * x).pow(2) + (2 * y).pow(2);
                assert!(
                    twice * 25_400 * 25_400 <= d * d,
                    "{seed} {ink} {ppi}: {x}, {y}"
                );
                assert_ne!((x, y), (0, 0), "{seed} {ink} {ppi}: stands still");
            }
            assert_eq!((near.reach(252), near.offset(ink, 252)), (0, [0, 0]));
            let deep = near.offset(ink, 4608);
            let coarse = near.offset(ink, 264);
            let same = |[a, b]: [f64; 2], most: f64| (a * a + b * b).sqrt() <= most;
            let twice: [f64; 2] =
                std::array::from_fn(|i| f64::from(far.offset(ink, 4608)[i] - 2 * deep[i]));
            assert!(
                same(twice, 3.0),
                "{seed} {ink}: {twice:?} from twice as far"
            );
            let scaled: [f64; 2] =
                std::array::from_fn(|i| f64::from(deep[i]) * 264.0 / 4608.0 - f64::from(coarse[i]));
            assert!(
                same(scaled, 1.0),
                "{seed} {ink}: {scaled:?} at another zoom"
            );
            ways.insert(deep);
        }
    }
    // 800 ways over a circle of about 114 pixels around.
    assert!(ways.len() > 80, "{} ways", ways.len());
    let of = |file, seed, ink| apart(200, file, seed).offset(ink, 4608);
    let one = of(7, 0, INKS[0]);
    assert_eq!(one, of(7, 0, INKS[0]), "the same three, the same way");
    for other in [of(7, 1, INKS[0]), of(8, 0, INKS[0]), of(7, 0, INKS[1])] {
        assert_ne!(one, other, "another number, file or ink");
    }
}
