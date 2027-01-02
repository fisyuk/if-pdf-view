//! The pages of a file that is not a PDF:
//! [`crate::EngineRender`]'s branch for a document a format's reader opened
//! ([`ifpdf_view_document::FormatFile`]). A region is asked block by block, the blocks in parallel
//! on the threads of the process's budget, and each block's plates are cut into tiles as the
//! engine's are ([`cut_tiles`]). A tile begins with the four process plates, zeros where the page
//! has none, then the page's spot inks in the file's order. The samples are means over the pixel,
//! so k is 1.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use ifpdf_view_document::{Document, FormatError, FormatFile, FormatInk, FormatPage, Tilt};

use crate::cover::laid;
use crate::tiles::{Plate, PlatesRequest, Ring, Samples, Tile, TileKey, tile_cells, tile_region};
use crate::{DrawError, PageBoxes, Region, ShownBox, ShownRect, TILE_SIDE, refused, work};

/// The most tiles a side of a block has: 1024 × 1024 pixels.
const BLOCK_TILES: u32 = 4;

/// The process plates' names and CMYK equivalents, as the engine names them.
const PROCESS: [(&str, [u16; 4]); 4] = [
    ("Cyan", [32760, 0, 0, 0]),
    ("Magenta", [0, 32760, 0, 0]),
    ("Yellow", [0, 0, 32760, 0]),
    ("Black", [0, 0, 0, 32760]),
];

/// A plane of a region: its name, its CMYK equivalent and its samples, row by row.
pub(crate) type Plane = (String, Option<[u16; 4]>, Vec<u8>);

/// The tiles `cells` of a raster cut out of the planes of `region`, each keyed by `key`; at a k of
/// 2 or more each with its ring, which `region` then holds.
pub(crate) fn cut_tiles(
    cells: &[(u32, u32)],
    raster: (u32, u32),
    region: Region,
    planes: &[Plane],
    key: impl Fn(u32, u32) -> TileKey,
) -> Vec<Tile> {
    let stride = region.width as usize;
    // Most planes of a page of many inks are empty in the whole region: nothing of them is copied.
    let laid: Vec<bool> = planes.iter().map(|(.., samples)| laid(samples)).collect();
    (cells.iter())
        .map(|&(column, row)| {
            let cell = tile_region(column, row, raster);
            let left = (cell.x - region.x) as usize;
            let top = (cell.y - region.y) as usize;
            let span = cell.width as usize;
            let plates = planes
                .iter()
                .zip(&laid)
                .map(|((name, equivalent, samples), laid)| {
                    if !laid {
                        let empty = Samples::empty(span * cell.height as usize);
                        return Plate::new(name.clone(), *equivalent, empty);
                    }
                    let mut cut = Vec::with_capacity(span * cell.height as usize);
                    for line in top..top + cell.height as usize {
                        let from = line * stride + left;
                        cut.extend_from_slice(samples.get(from..from + span).unwrap_or_default());
                    }
                    Plate::new(name.clone(), *equivalent, cut)
                })
                .collect();
            let key = key(column, row);
            let ring = (key.k >= 2).then(|| Ring::cut(cell, raster, region, planes, &laid));
            Tile {
                key,
                region: cell,
                plates,
                lines: None,
                ring: ring.flatten(),
                free: false,
            }
        })
        .collect()
}

fn page_of(file: &dyn FormatFile, page: usize) -> Result<&FormatPage, DrawError> {
    page.checked_sub(1)
        .and_then(|index| file.pages().get(index))
        .ok_or_else(|| refused("draw.page", "no such page"))
}

/// The page's sides in points.
pub(crate) fn size(file: &dyn FormatFile, page: usize) -> Result<[f64; 2], DrawError> {
    Ok(page_of(file, page)?.size)
}

/// The raster at `ppi` of the page turned by `tilt`: each side of the box about it × ppi / 72, rounded,
/// at least 1.
pub(crate) fn raster(
    file: &dyn FormatFile,
    page: usize,
    tilt: Tilt,
    ppi: u32,
) -> Result<(u32, u32), DrawError> {
    let [width, height] = tilt.size(page_of(file, page)?.size);
    let side = |points: f64| (points * f64::from(ppi) / 72.0).round().max(1.0) as u32;
    Ok((side(width), side(height)))
}

/// The page's boxes: media and crop the page itself, an absent bleed or trim the crop box, not
/// declared (ISO 32000-2:2020, 14.11.2), as is art. The default user space of such a page has its
/// origin at the bottom left, y up, as a PDF page's from 0 0.
pub(crate) fn boxes(file: &dyn FormatFile, page: usize) -> Result<PageBoxes, DrawError> {
    let page = page_of(file, page)?;
    let [width, height] = page.size;
    let whole = [0.0, 0.0, width, height];
    let shown = |rect: Option<[f64; 4]>, declared: bool| {
        let [left, top, right, bottom] = rect.unwrap_or(whole);
        ShownBox {
            rect: ShownRect {
                left,
                top,
                right,
                bottom,
            },
            declared: declared || rect.is_some(),
        }
    };
    Ok(PageBoxes {
        media: shown(None, true),
        crop: shown(None, false),
        bleed: shown(page.bleed, false),
        trim: shown(page.trim, false),
        art: shown(None, false),
        shown: shown(None, false).rect,
        rotate: 0,
        user_unit: 1.0,
        device: [1.0, 0.0, 0.0, -1.0, 0.0, height],
    })
}

/// The tiles of the request's region, asked of the file's reader.
pub(crate) fn plates(
    document: &Document,
    file: &dyn FormatFile,
    request: &PlatesRequest,
) -> Result<Vec<Tile>, DrawError> {
    crate::same_tilt(document, request)?;
    // The upright page of a reader that knows no angle is never given out for a turned one.
    if document.tilt() != Tilt::NONE && !file.turns() {
        return Err(refused(
            "draw.tilt",
            "the format's reader draws upright pages alone",
        ));
    }
    let page = page_of(file, request.page)?;
    let raster = raster(file, request.page, document.tilt(), request.ppi)?;
    let region = request.region;
    let cells = tile_cells(region, raster)?;
    let blocks = blocks(&cells, raster);
    let hash = document.hash();
    let key = |column, row| TileKey {
        hash,
        options: request.drawn.options(),
        page: request.page,
        ppi: request.ppi,
        k: 1,
        column,
        row,
    };
    let draw = |cells: &Vec<(u32, u32)>| -> Result<Vec<Tile>, DrawError> {
        if crate::canceled(&request.cancel) {
            return Err(DrawError::Canceled);
        }
        let Some(block) = around(cells, raster) else {
            return Ok(Vec::new());
        };
        let corners = [
            block.x,
            block.y,
            block.x + block.width,
            block.y + block.height,
        ];
        let drawn = file
            .draw(
                request.page,
                request.ppi,
                document.tilt(),
                corners,
                &request.cancel,
            )
            .map_err(|error| match error {
                FormatError::Refused { code, args } => DrawError::Reader { code, args },
                _ => DrawError::Canceled,
            })?;
        let planes = planes(file.inks(), page, drawn, block)?;
        Ok(cut_tiles(cells, raster, block, &planes, key))
    };
    let budget = work::Budget::process();
    // The threads it works on, no more: what a grant holds the other calls have not.
    let most = file.at_once().min(blocks.len());
    let grant = budget.call(budget.threads().min(most), &request.cancel);
    let threads = grant.threads().min(most);
    in_parallel(&blocks, threads, draw)
}

/// `cells` in blocks of at most [`BLOCK_TILES`] a side, counted from the first cell.
fn blocks(cells: &[(u32, u32)], raster: (u32, u32)) -> Vec<Vec<(u32, u32)>> {
    let Some(whole) = around(cells, raster) else {
        return Vec::new();
    };
    let first = (whole.x / TILE_SIDE, whole.y / TILE_SIDE);
    let mut blocks: BTreeMap<(u32, u32), Vec<(u32, u32)>> = BTreeMap::new();
    for &(column, row) in cells {
        let at = (
            (row - first.1) / BLOCK_TILES,
            (column - first.0) / BLOCK_TILES,
        );
        blocks.entry(at).or_default().push((column, row));
    }
    blocks.into_values().collect()
}

/// The rectangle the tiles `cells`, a whole rectangle of the grid row by row, cover.
fn around(cells: &[(u32, u32)], raster: (u32, u32)) -> Option<Region> {
    let [first, last] = [cells.first()?, cells.last()?].map(|c| tile_region(c.0, c.1, raster));
    Some(Region {
        x: first.x,
        y: first.y,
        width: last.x + last.width - first.x,
        height: last.y + last.height - first.y,
    })
}

/// The planes of a tile out of the page's plates: the four process ones, zeros where the page has
/// none, then its spot inks in the file's order.
fn planes(
    inks: &[FormatInk],
    page: &FormatPage,
    drawn: Vec<Vec<u8>>,
    block: Region,
) -> Result<Vec<Plane>, DrawError> {
    let samples = block.width as usize * block.height as usize;
    if drawn.len() != page.inks.len() || drawn.iter().any(|plate| plate.len() != samples) {
        return Err(refused(
            "draw.region",
            format!("the reader's plates are not those of {block:?}"),
        ));
    }
    let mut process: [Option<Vec<u8>>; 4] = Default::default();
    let mut spots: Vec<(usize, Plane)> = Vec::new();
    for (&index, plate) in page.inks.iter().zip(drawn) {
        let Some(ink) = inks.get(index) else {
            return Err(refused("draw.region", "the page names no such ink"));
        };
        match ink.process().and_then(|at| process.get_mut(at)) {
            Some(place) => *place = Some(plate),
            None => {
                let equivalent = (ink.cmyk).map(|cmyk| cmyk.map(fraction));
                spots.push((index, (ink.name.clone(), equivalent, plate)));
            }
        }
    }
    spots.sort_by_key(|(index, _)| *index);
    Ok((PROCESS.iter().zip(process))
        .map(|((name, equivalent), plate)| {
            let plate = plate.unwrap_or_else(|| vec![0; samples]);
            ((*name).to_string(), Some(*equivalent), plate)
        })
        .chain(spots.into_iter().map(|(_, plane)| plane))
        .collect())
}

/// Tenths of a percent as a plate's equivalent, 0 to 32760.
fn fraction(tenths: u32) -> u16 {
    u16::try_from((tenths.min(1000) * 32760 + 500) / 1000).unwrap_or(32760)
}

/// The tiles of every block, `threads` blocks at once, the calling thread among them; the first
/// failure ends the rest.
fn in_parallel(
    blocks: &[Vec<(u32, u32)>],
    threads: usize,
    draw: impl Fn(&Vec<(u32, u32)>) -> Result<Vec<Tile>, DrawError> + Sync,
) -> Result<Vec<Tile>, DrawError> {
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let done: Mutex<Result<Vec<Tile>, DrawError>> = Mutex::new(Ok(Vec::new()));
    let worker = || {
        while !failed.load(Ordering::Relaxed) {
            let Some(block) = blocks.get(next.fetch_add(1, Ordering::Relaxed)) else {
                return;
            };
            let drawn = draw(block);
            let mut done = done.lock().unwrap_or_else(PoisonError::into_inner);
            match (done.as_mut(), drawn) {
                (Ok(tiles), Ok(drawn)) => tiles.extend(drawn),
                (Ok(_), Err(error)) => {
                    failed.store(true, Ordering::Relaxed);
                    *done = Err(error);
                }
                (Err(_), _) => {}
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(worker);
        }
        worker();
    });
    done.into_inner().unwrap_or_else(PoisonError::into_inner)
}
