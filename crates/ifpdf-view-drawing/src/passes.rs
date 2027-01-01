//! Whether a plates call goes over the page's content once, and the windows of one that would not.
//! A call past the engine's bound of memory goes over it once
//! a pass and leaves nothing prepared, so that the next one is no faster: its cells are asked in
//! windows that each fit.

use ifpdf_content::{Inks, Outcome};
use ifpdf_model::Name;

use crate::colors::plates;
use crate::{
    Document, DrawError, EngineRender, PlatesRequest, REFUSED, Region, Render, asked_region,
    engine_error, engine_of, has_walk, page_of, refused, request_options, tile_region, tried_spots,
};

/// [`Render::one_pass`] of the engine: its own plan ([`ifpdf_render::passes`]) of the call that
/// [`Render::plates`] makes, by the count of spot inks the request has. Without a count (none yet, or
/// one the engine refused), for a file that is not a PDF and on any refusal `true`: the call goes as it
/// is, and refuses in its own words.
pub(crate) fn one_pass(
    render: &EngineRender,
    document: &Document,
    request: &PlatesRequest,
) -> bool {
    let spots = match document.format() {
        Some(_) => None,
        None => tried_spots(&REFUSED, document.hash(), request),
    };
    let Some(spots) = spots else {
        return true;
    };
    passes(render, document, request, spots).map_or(true, |passes| passes <= 1)
}

/// How often the call goes over the page's content. The page's own transparency is looked for in its
/// resources by the engine, and only where the call would not fit if the page composes; the content is
/// not read.
fn passes(
    render: &EngineRender,
    document: &Document,
    request: &PlatesRequest,
    spots: usize,
) -> Result<u32, DrawError> {
    let page = page_of(document, request.page)?;
    let raster = render.raster(document, request.page, request.ppi)?;
    let asked = asked_region(request, has_walk(document, request), request.region, raster);
    // The engine draws at the resolution times k, over the window times k, and averages.
    let k = u32::from(request.max_k.max(1));
    let times = |value: u32| {
        let long = || refused("draw.region", format!("{asked:?} times {k}"));
        value.checked_mul(k).ok_or_else(long)
    };
    let drawn = PlatesRequest {
        ppi: times(request.ppi)?,
        ..request.clone()
    };
    let window = Region {
        x: times(asked.x)?,
        y: times(asked.y)?,
        width: times(asked.width)?,
        height: times(asked.height)?,
    };
    // The plan does not depend on the threads.
    let mut options = request_options(document, &drawn, window, &plates(document)?, 2)?;
    // The result, a byte a pixel of every plate, is reserved whole before the render (the engine's
    // guide, "Windows of a page").
    let planes = 4 + options.render.color.spots as u64;
    let result = u64::from(asked.width) * u64::from(asked.height) * planes;
    let left = (options.render.limits.memory).checked_sub(result);
    options.render.limits.memory = left.ok_or_else(|| refused("render.limit", "memory"))?;
    let census = Outcome {
        inks: Inks {
            spots: (0..spots)
                .map(|spot| Name::new(format!("spot {spot}")))
                .collect(),
            ..Inks::default()
        },
        ..Outcome::default()
    };
    ifpdf_render::passes(engine_of(document)?, &page, &options.render, &census)
        .map_err(engine_error)
}

/// The cells of a call's `cells`, in their order, to ask now, so that the engine goes over the page
/// once where it can (`fits`, asked of a box of whole tiles): all of them where their box fits; else
/// those in the widest band of tile rows round the row of the first cell whose own box fits; all where
/// one row does not. A band stands with that row as near its middle as the box allows, so the cells
/// come center-out, as they are given.
pub fn next_window(
    cells: &[(u32, u32)],
    raster: (u32, u32),
    fits: impl Fn(Region) -> bool,
) -> Vec<(u32, u32)> {
    let all = || cells.to_vec();
    let (Some((low, high)), Some(&(_, first))) = (corners(cells), cells.first()) else {
        return all();
    };
    let (top, bottom) = (low.1, high.1);
    if fits(around(low, high, raster)) {
        return all();
    }
    // A band of an even number of rows leans to the side whose row comes sooner.
    let next = cells.iter().map(|cell| cell.1).find(|row| *row != first);
    let above = u32::from(next.is_some_and(|row| row < first));
    for rows in (1..=bottom - top).rev() {
        let from = first
            .saturating_sub((rows - 1 + above) / 2)
            .clamp(top, bottom + 1 - rows);
        let band = from..from + rows;
        let window: Vec<_> = (cells.iter().copied())
            .filter(|(_, row)| band.contains(row))
            .collect();
        // The box of the cells there: those of a margin may lie on one side of the band alone.
        if let Some((low, high)) = corners(&window)
            && fits(around(low, high, raster))
        {
            return window;
        }
    }
    all()
}

/// The least column and row of `cells` and the greatest; none without cells.
fn corners(cells: &[(u32, u32)]) -> Option<((u32, u32), (u32, u32))> {
    let first = *cells.first()?;
    Some(
        (cells.iter()).fold((first, first), |(low, high), &(column, row)| {
            (
                (low.0.min(column), low.1.min(row)),
                (high.0.max(column), high.1.max(row)),
            )
        }),
    )
}

/// The region of the tiles from `low` to `high`.
fn around(low: (u32, u32), high: (u32, u32), raster: (u32, u32)) -> Region {
    let first = tile_region(low.0, low.1, raster);
    let last = tile_region(high.0, high.1, raster);
    Region {
        x: first.x,
        y: first.y,
        width: last.x + last.width - first.x,
        height: last.y + last.height - first.y,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use ifpdf_view_document::testing::{objects_pages_pdf, pages_pdf, separation, stream};

    use super::*;
    use crate::{CUT_PAGE_BYTES, KEPT_BYTES, Kept, TILE_SIDE, Tile, center_out, tile_cells};

    /// The side of a test's page, points and, at 72 ppi, pixels.
    const SIDE: u32 = 2048;

    /// A page with `resources` of a small mark in each row of tiles, so that what the engine holds of
    /// the content, which its plan does not count, stays far under [`reserve`].
    fn page(resources: &str, content: &str) -> Document {
        let marks =
            (0..SIDE / TILE_SIDE).map(|row| format!("300 {} 99 9 re f", row * TILE_SIDE + 99));
        let content = format!(
            "{content} 0 1 0 0 k {}",
            marks.collect::<Vec<_>>().join(" ")
        );
        let pages = [(String::from(resources), content.into_bytes())];
        Document::open(pages_pdf(SIDE as f32, SIDE as f32, &pages)).expect("the page opens")
    }

    fn store(document: &Document) -> Kept {
        Kept::with_cut_pages(document, KEPT_BYTES, CUT_PAGE_BYTES)
    }

    /// A call at k 4 over the tiles `columns` × `rows` from the second of each, of a page of `spots`
    /// spot inks, under a limit of `memory` bytes.
    fn call(kept: &Kept, [columns, rows]: [u32; 2], spots: usize, memory: u64) -> PlatesRequest {
        let kept = Kept {
            memory: Some(memory),
            ..kept.clone()
        };
        PlatesRequest {
            kept: Some(kept),
            spots: Some(spots),
            ..crate::tiles::tests::need(1, 1, columns, rows)
        }
    }

    /// The memory a call over `tiles` of a page of `spots` spot inks reserves for its plates, but for
    /// that of the tiles' rings.
    fn reserve(tiles: [u32; 2], spots: usize) -> u64 {
        u64::from(tiles[0] * tiles[1] * TILE_SIDE * TILE_SIDE) * (4 + spots as u64)
    }

    /// Two limits nearer to each other than [`reserve`]: under the first `call` of `tiles` and `spots`
    /// is told to go once, under the second it is not.
    fn limits(document: &Document, tiles: [u32; 2], spots: usize) -> [u64; 2] {
        let kept = store(document);
        let fits = |memory| EngineRender.one_pass(document, &call(&kept, tiles, spots, memory));
        let (mut under, mut over) = (1 << 23, 1 << 30);
        assert!(!fits(under) && fits(over), "the bound is between");
        while over - under > 1 {
            let middle = under + (over - under) / 2;
            *(if fits(middle) { &mut over } else { &mut under }) = middle;
        }
        let third = reserve(tiles, spots) / 3;
        [over + third, over - third]
    }





    #[test]
    fn the_answer_is_the_engines() {
        let blend = "<< /ExtGState << /G << /BM /Multiply >> >> >>";
        let inks = ["One", "Two"].map(|name| separation(name, [0.0, 0.5, 1.0, 0.0]));
        let inks = format!("<< /ColorSpace << /S {} /T {} >> >>", inks[0], inks[1]);
        let spots = "/S cs 1 scn 300 300 200 200 re f /T cs 1 scn 400 400 200 200 re f";
        let rows = [
            ("four inks", "<< >>", "", 0),
            ("a blend mode", blend, "/G gs", 0),
            ("two spot inks", &inks, spots, 2),
        ];
        for (name, resources, content, spots) in rows {
            let document = page(resources, content);
            let tiles = [2, 2];
            let limits = limits(&document, tiles, spots);
            for (memory, once) in limits.into_iter().zip([true, false]) {
                let kept = store(&document);
                let request = call(&kept, tiles, spots, memory);
                assert_eq!(EngineRender.one_pass(&document, &request), once, "{name}");
                let mut hits = [0; 2];
                for hits in &mut hits {
                    EngineRender.plates(&document, &request).expect("the tiles");
                    *hits = kept.prepared_hits();
                }
                assert_eq!(hits, [0, u64::from(once)], "{name}, {memory} bytes");
            }
        }
    }





    #[test]
    fn the_engines_own_limit_and_no_count() {
        let pages = [(String::from("<< >>"), b"0 0 9 9 re f".to_vec())];
        let document = Document::open(pages_pdf(2000.0, 1600.0, &pages)).expect("the page opens");
        let [wide, high, higher] = [5888, 3328, 3584].map(|side| side / TILE_SIDE);
        let request = |rows, spots| PlatesRequest {
            ppi: 288,
            spots,
            ..crate::tiles::tests::need(4, 4, wide, rows)
        };
        let asked = |request: &PlatesRequest| EngineRender.one_pass(&document, request);
        assert!(asked(&request(high, Some(0))), "19.6 million pixels fit");
        assert!(!asked(&request(higher, Some(0))), "21.1 million do not");
        assert!(asked(&request(higher, None)), "no count, no question");
        let kept = store(&document);
        let tight = |spots| PlatesRequest {
            spots,
            ..call(&kept, [2, 2], 0, 1 << 23)
        };
        assert!(
            !asked(&tight(Some(0))) && asked(&tight(None)),
            "a tight limit"
        );
    }

    type Cells = Vec<(u32, u32)>;

    /// The windows of `cells`, taken until none is left, and the rows of each box asked.
    fn windows(cells: &[(u32, u32)], most: u32) -> (Vec<Cells>, Vec<Vec<u32>>) {
        let raster = (30 * TILE_SIDE, 30 * TILE_SIDE);
        let (mut left, mut windows, mut questions) = (cells.to_vec(), Vec::new(), Vec::new());
        while !left.is_empty() {
            let asked = RefCell::new(Vec::new());
            let window = next_window(&left, raster, |region| {
                let rows = region.height / TILE_SIDE;
                asked.borrow_mut().push(rows);
                rows <= most
            });
            assert!(!window.is_empty(), "the call goes on");
            left.retain(|cell| !window.contains(cell));
            windows.push(window);
            questions.push(asked.into_inner());
        }
        (windows, questions)
    }

    /// a call's windows hold every cell once, the first of them the first cell, and each
    /// is the widest band that fits, by the box of its own cells. Defects: a cell lost or asked twice;
    /// what is left on both sides of the middle cut finer than it must be, by a box that spans it.
    #[test]
    fn the_windows_of_a_call() {
        let region = Region {
            x: 0,
            y: 0,
            width: 22 * TILE_SIDE,
            height: 14 * TILE_SIDE,
        };
        let raster = (30 * TILE_SIDE, 30 * TILE_SIDE);
        let cells = center_out(&tile_cells(region, raster).expect("cells"), region);
        // The most rows that fit; the windows' rows; the rows asked for the first window.
        let cases: [(u32, &[u32], &[u32]); 5] = [
            (14, &[14], &[14]),
            (13, &[13, 1], &[14, 13]),
            (8, &[8, 3, 3], &[14, 13, 12, 11, 10, 9, 8]),
            (
                3,
                &[3, 3, 3, 3, 2],
                &[14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3],
            ),
            (0, &[14], &[14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1]),
        ];
        for (most, wanted, asked) in cases {
            let (windows, questions) = windows(&cells, most);
            let rows: Vec<u32> = (windows.iter())
                .map(|window| {
                    let (low, high) = corners(window).expect("cells");
                    assert_eq!(window.len() as u32, 22 * (high.1 - low.1 + 1), "whole rows");
                    high.1 - low.1 + 1
                })
                .collect();
            assert_eq!(rows, wanted, "{most} rows fit");
            assert_eq!(questions[0], asked, "{most} rows fit");
            assert_eq!(windows[0][0], cells[0], "the middle first");
            let mut all = windows.concat();
            let order = |cell| cells.iter().position(|other| other == cell);
            assert!(windows.iter().all(|window| window.is_sorted_by_key(order)));
            all.sort_unstable();
            let mut every = cells.clone();
            every.sort_unstable();
            assert_eq!(all, every, "{most} rows fit: every cell once");
        }
    }

    /// a call too large for one pass, asked in windows, gives the tiles it gives whole,
    /// each window after the first by the page the first prepared, and all of them when asked again;
    /// whole it prepares none. Defect: windows whose options differ, so that each reads the content
    /// anew.
    #[test]
    fn windows_go_by_one_prepared_page() {
        let document = page("<< >>", "");
        let [memory, _] = limits(&document, [2, 3], 0);
        let raster = (SIDE, SIDE);
        let whole = store(&document);
        let request = call(&whole, [2, 6], 0, memory);
        let cells = tile_cells(request.region, raster).expect("cells");
        let cells = center_out(&cells, request.region);
        let sorted = |mut tiles: Vec<Tile>| {
            tiles.sort_by_key(|tile| (tile.key.row, tile.key.column));
            tiles
        };
        let draw =
            |request: &PlatesRequest| EngineRender.plates(&document, request).expect("tiles");
        let wanted = sorted(draw(&request));
        draw(&request);
        assert_eq!(
            whole.prepared_hits(),
            0,
            "nothing prepared by the whole call"
        );

        let kept = store(&document);
        let request = call(&kept, [2, 6], 0, memory);
        let mut windows = 0;
        for again in [false, true] {
            let before = kept.prepared_hits();
            let (mut left, mut tiles, mut calls) = (cells.clone(), Vec::new(), 0);
            while !left.is_empty() {
                let of = |region| PlatesRequest {
                    region,
                    ..request.clone()
                };
                let fits = |region| EngineRender.one_pass(&document, &of(region));
                let window = next_window(&left, raster, fits);
                left.retain(|cell| !window.contains(cell));
                let (low, high) = corners(&window).expect("cells");
                let drawn = draw(&of(around(low, high, raster)));
                let asked = |tile: &Tile| window.contains(&(tile.key.column, tile.key.row));
                tiles.extend(drawn.into_iter().filter(asked));
                calls += 1;
            }
            windows = calls;
            let hits = kept.prepared_hits() - before;
            assert_eq!(
                hits,
                calls - u64::from(!again),
                "{calls} windows, again {again}"
            );
            // The samples stay out of a failure's message.
            assert!(sorted(tiles) == wanted, "the same tiles, again {again}");
        }
        assert!(windows > 1, "the call is cut");
    }

    /// A window of one row of tiles, served by the page a taller one prepared, has the tiles of a fresh
    /// store: an area that is no rectangle, painted by a tiling cell taller than the window, on a page
    /// with transparency. Defects: an engine that loses parts of that area, or
    /// paints beside it; one that prepares no such page.
    #[test]
    fn a_short_window_after_a_tall_one_keeps_a_tall_cell() {
        let cell = stream(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 12 36] \
             /XStep 12 /YStep 36 /Resources << >>",
            b"1 0 0 0 k 0 0 12 30 re f 0 1 0 0 k 3 6 4 18 re f",
        );
        let page = [
            "/Group << /S /Transparency /CS /DeviceCMYK >>",
            "<< /Pattern << /T 3 0 R >> /ExtGState << /G << /ca 0.5 >> >> >>",
            "/Pattern cs /T scn 4 4 60 92 re 70 4 10 92 re f /G gs 0 0 1 0 k 20 40 30 20 re f",
        ];
        let pdf = objects_pages_pdf("", vec![cell], &[page.map(String::from)]);
        let document = Document::open(pdf).expect("the page opens");
        // 1000 rows of pixels, 360 of them a cell's.
        let draw = |kept: &Kept, row, rows| {
            let request = PlatesRequest {
                ppi: 720,
                max_k: 1,
                kept: Some(kept.clone()),
                ..crate::tiles::tests::need(0, row, 4, rows)
            };
            EngineRender.plates(&document, &request).expect("tiles")
        };
        for row in 0..3 {
            let kept = store(&document);
            draw(&kept, 0, 3);
            let served = draw(&kept, row, 1);
            assert_eq!(kept.prepared_hits(), 1, "row {row}: by the prepared page");
            // The samples stay out of a failure's message.
            assert!(served == draw(&store(&document), row, 1), "row {row}");
        }
    }
}
