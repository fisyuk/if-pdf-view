//! the tiles of a file that is not a PDF.

use std::sync::{Arc, Mutex};

use ifpdf_host::Cancel;
use ifpdf_view_document::testing::{FormulaFile, WIDE_INKS, formula, wide_profile};
use ifpdf_view_document::{Document, FormatInk, FormatPage};
use ifpdf_view_drawing::{
    Drawn, EngineRender, InkKind, Overlay, PlatesRequest, Region, Render, ShownInk, ShownInks,
    Substrate, TILE_DISK_BYTES, TileCache, TileStore, fetch, given, output_key, tile_region, work,
};

/// A region over two blocks a side of a page of a spot ink and Magenta, given in that order: each
/// tile holds its own place's samples, the process plates first, zeros where the page has none.
/// The blocks are drawn three at once, so their order is not that of the grid.
#[test]
fn the_tiles_of_a_region_over_blocks() {
    let ink = |name: &str, cmyk| FormatInk {
        name: name.to_string(),
        cmyk,
    };
    let file = Arc::new(FormulaFile {
        pages: vec![FormatPage {
            name: None,
            size: [1500.0, 1300.4],
            bleed: None,
            trim: None,
            inks: vec![0, 1],
            anchor: [0.0; 2],
        }],
        inks: vec![
            ink("Varnish", Some([0, 500, 1000, 0])),
            ink("Magenta", None),
        ],
        at_once: 3,
        asked: Mutex::default(),
    });
    let document =
        Document::of_format(file.clone(), 9, [0; 32], [7; 32], std::time::Duration::ZERO);
    let raster = EngineRender.raster(&document, 1, 72).expect("the raster");
    assert_eq!(raster, (1500, 1300), "each side rounded");
    let request = PlatesRequest {
        page: 1,
        ppi: 72,
        region: Region {
            x: 256,
            y: 0,
            width: 1500 - 256,
            height: 1300,
        },
        max_k: 4,
        kept: None,
        cancel: Cancel::new(),
        drawn: Drawn::default(),
        spots: None,
        ceiling: 1,
        rough: false,
    };
    let tiles = EngineRender.plates(&document, &request).expect("tiles");
    // The call holds of the budget only what it works on; a grant is two at least.
    let (granted, _) = work::last_grant().expect("a grant");
    let threads = work::Budget::process().threads();
    assert!(granted <= threads.clamp(2, 3), "{granted} of {threads}");
    let mut cells: Vec<_> = tiles.iter().map(|t| (t.key.column, t.key.row)).collect();
    cells.sort_unstable();
    let whole: Vec<_> = (1..6)
        .flat_map(|column| (0..6).map(move |row| (column, row)))
        .collect();
    assert_eq!(cells, whole);
    for tile in &tiles {
        assert_eq!(
            tile.region,
            tile_region(tile.key.column, tile.key.row, raster)
        );
        assert_eq!((tile.key.hash, tile.key.k), ([7; 32], 1));
        let names: Vec<_> = tile
            .plates
            .iter()
            .map(|plate| plate.name.as_str())
            .collect();
        assert_eq!(names, ["Cyan", "Magenta", "Yellow", "Black", "Varnish"]);
        assert_eq!(tile.plates[4].equivalent, Some([0, 16380, 32760, 0]));
        let Region {
            x,
            y,
            width,
            height,
        } = tile.region;
        let of = |ink: usize| -> Vec<u8> {
            (y..y + height)
                .flat_map(|y| (x..x + width).map(move |x| formula(ink, x, y)))
                .collect()
        };
        assert!(
            tile.plates[1].samples[..] == of(1),
            "{:?}: Magenta",
            tile.key
        );
        assert!(
            tile.plates[4].samples[..] == of(0),
            "{:?}: Varnish",
            tile.key
        );
        let nothing = vec![0; (width * height) as usize];
        assert!(
            tile.plates[0].samples[..] == nothing,
            "{:?}: Cyan",
            tile.key
        );
    }
    let asked = file.asked.lock().unwrap();
    assert_eq!(asked.len(), 4, "one draw a block: {asked:?}");
    let most = |[l, t, r, b]: &[u32; 4]| (r - l) <= 1024 && (b - t) <= 1024;
    assert!(asked.iter().all(most), "{asked:?}");
}

/// A page of the most spot inks a file may have comes back from the
/// disk store whole: its reader draws once.
#[test]
fn a_page_of_64_spot_inks_is_kept_on_disk() {
    let spot = |n: usize| FormatInk {
        name: format!("Spot {n}"),
        cmyk: None,
    };
    let file = Arc::new(FormulaFile {
        pages: vec![FormatPage {
            name: None,
            size: [40.0, 30.0],
            bleed: None,
            trim: None,
            inks: (0..64).collect(),
            anchor: [0.0; 2],
        }],
        inks: (0..64).map(spot).collect(),
        at_once: 1,
        asked: Mutex::default(),
    });
    let document =
        Document::of_format(file.clone(), 9, [0; 32], [8; 32], std::time::Duration::ZERO);
    let request = PlatesRequest {
        page: 1,
        ppi: 72,
        region: Region {
            x: 0,
            y: 0,
            width: 40,
            height: 30,
        },
        max_k: 4,
        kept: None,
        cancel: Cancel::new(),
        drawn: Drawn::default(),
        spots: None,
        ceiling: 1,
        rough: false,
    };
    let folder = std::env::temp_dir().join(format!("ifpdf-view-spots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    // Each time the memory's cache is a new one, so the second reads the disk.
    let [first, second] = [(); 2].map(|()| {
        let store = TileStore::open(&folder, TILE_DISK_BYTES).expect("the store");
        let cache = TileCache::new(1 << 30, Some(store.clone()));
        let tiles = fetch(&cache, &EngineRender, &document, &request).expect("tiles");
        store.settle();
        tiles
    });
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(first[0].plates.len(), 68);
    assert!(first == second, "the same tiles");
    assert_eq!(file.asked.lock().unwrap().len(), 1, "drawn once");
}



#[test]
fn an_ink_that_is_a_channel_has_the_square_of_its_pixel() {
    let file = Arc::new(FormulaFile {
        pages: vec![FormatPage {
            name: None,
            size: [40.0, 30.0],
            bleed: None,
            trim: None,
            inks: vec![0],
            anchor: [0.0; 2],
        }],
        inks: vec![FormatInk {
            name: "Varnish".to_string(),
            cmyk: Some([0, 500, 1000, 0]),
        }],
        at_once: 1,
        asked: Mutex::default(),
    });
    let press = wide_profile("A format's page", &WIDE_INKS, true);
    let press = given("Press", Arc::from(press)).expect("the profile is taken");
    let document = Document::of_format(file, 9, [0; 32], [6; 32], std::time::Duration::ZERO)
        .under(Some(press));
    let request = PlatesRequest {
        page: 1,
        ppi: 72,
        region: Region {
            x: 0,
            y: 0,
            width: 40,
            height: 30,
        },
        max_k: 1,
        kept: None,
        cancel: Cancel::new(),
        drawn: Drawn {
            output: output_key(&document),
            ..Drawn::default()
        },
        spots: None,
        ceiling: 1,
        rough: false,
    };
    let mut tiles = EngineRender.plates(&document, &request).expect("tiles");
    // The formula has no full tint.
    let varnish = &mut tiles[0].plates[4];
    varnish.samples = vec![u8::MAX; varnish.samples.len()].into();
    let own = varnish.own().expect("its tones").clone();
    let shown = ShownInks {
        inks: vec![ShownInk {
            name: "Varnish".to_string(),
            color: None,
            kind: InkKind::Normal,
            opacity: 0,
        }],
        black: false,
        back: false,
        substrate: Substrate::default(),
        overlay: Overlay::Simple,
    };
    let picture = EngineRender.composite(&document, &tiles[0], &shown);
    let picture = picture.expect("the picture");
    let solid = own.solid().words();
    let [pixel, ..] = picture.rgba.as_chunks::<4>().0 else {
        panic!("a pixel");
    };
    let near = |(a, b): (&u16, u16)| a.abs_diff(b) <= 257;
    assert!(pixel.iter().zip(solid).all(near), "{pixel:?}: {solid:?}");
}
