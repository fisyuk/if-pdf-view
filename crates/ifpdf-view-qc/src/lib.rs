//! Quality control of a page:
//! values of the plates at a point and over an area, each ink's and the total coverage
//! of the counted inks, the places whose total coverage is over a limit, the places where an ink
//! is weaker than the minimum dot, and the places where
//! inks lie over each other. It reads the 8-bit plates
//! of the tiles, never the screen's composite, and has no interface: the commands and the
//! Window show what it reads. And the print of the highlights by three numbers (`flexo.rs`) or by
//! a curve of the press read from a file (`curve.rs`), as a table of samples; and how far each
//! ink stands from its place when the inks do not meet
//! (`misregistration.rs`). And the inside of a die line, the faces an ink's lines bound
//! on a page (`die.rs`). And where a line of the Size Gauge catches the artwork's edge, on the
//! page's painted edges (`edge.rs`). And the tree of the forms placed on a page with their layout
//! data, which the Objects drawer shows (`layout.rs`). And the total coverage of a whole page at
//! the measurement resolution, by which the places over the limit are marked at any zoom
//! (`sums.rs`). And the places where two pages differ, which `ifpdf-view-compare` finds, as a mask of a
//! tile.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_view_compare::{Side, Unlike};
use ifpdf_view_drawing::{Region, Tile, tile_cells, tile_region};

mod curve;
mod die;
mod edge;
mod flexo;
pub mod layout;
mod misregistration;
pub mod snap;
mod sums;

pub use curve::{CURVE_BYTES, Curve, Of, Refused};
pub use die::{DIE_TOLERANCE, DieCut, DieError, DieFace, die_cut};
pub use edge::{
    ALONG, BUDGET, HALF, LATE_BUDGET, LEAST, MOVE_BUDGET, REACH, SAME, Strip, TOLERANCE, caught,
    normal, strip_box,
};
pub use flexo::{Curved, Flexo, Numbers, PRINTS, RANGE};
pub use misregistration::{APART, Apart};
pub use sums::{PageSums, Sums, block_sums, cell_for, sums_bytes};

/// An ink read: its colorant name and whether it counts in the total coverage.
///
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ink {
    pub name: String,
    pub counted: bool,
}

/// What a reading found over its region of the page raster at its ppi.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// The page, from 1.
    pub page: usize,
    pub ppi: u32,
    pub region: Region,
    /// The pixels read.
    pub pixels: u64,
    /// Per ink with a plate in the tiles read, Σ v over the pixels.
    pub sums: BTreeMap<String, u64>,
    /// Σ over the pixels of the counted inks' Σ v.
    pub total_sum: u64,
    /// The maximum over the pixels of the counted inks' Σ v.
    pub total_max: u32,
}

/// A reading stopped by its cancel flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Canceled;

/// The measurement resolution in ppi: the default, the least, the most.
pub const METER_PPI: [u32; 3] = [300, 72, 1200];

/// The most bytes of plates a held reading asks.
pub const METER_BYTES: u64 = 256 << 20;

/// How far past an edge of the shown box a point given by number may lie, points: the engine
/// gives a page's side in `f32`, and half its step (2⁻¹¹ = 4.88e-4 pt for a side in
/// [8192, 16384) pt, less below) moves the shown edge off the exact one.
pub const SHOWN_EPSILON: f64 = 5e-4;

/// How far past its raster a page may reach, pixels: the raster has a whole number of them, the
/// nearest to the page's side.
const ROUNDED: f64 = 0.5;

/// The raster pixel of a shown coordinate `s` (points) on a side of `side` pixels at `ppi`:
/// ⌊s · ppi / 72⌋, pixel 0 for one up to [`SHOWN_EPSILON`] before 0, the last pixel for one up to
/// [`ROUNDED`] past the raster, `None` farther out.
fn pixel_of(s: f64, ppi: u32, side: u32) -> Option<u32> {
    if !s.is_finite() || s < -SHOWN_EPSILON || side == 0 {
        return None;
    }
    let s = s.max(0.0);
    let at = s * f64::from(ppi) / 72.0;
    if at > f64::from(side) + ROUNDED {
        return None;
    }
    Some((at.floor() as u32).min(side - 1))
}

/// The one pixel under `at`, a shown point (points from the shown box's top left, y down), of a
/// raster of `raster` pixels at `ppi`.
pub fn pixel_region(at: [f64; 2], ppi: u32, raster: (u32, u32)) -> Option<Region> {
    let x = pixel_of(at[0], ppi, raster.0)?;
    let y = pixel_of(at[1], ppi, raster.1)?;
    Some(Region {
        x,
        y,
        width: 1,
        height: 1,
    })
}

/// The pixels whose centers lie in the rectangle `rect` (shown points, two opposite corners in
/// any order: x0 ≤ center < x1 and likewise in y), clipped to the raster; with none, the one
/// pixel under the rectangle's center.
pub fn area_region(rect: [f64; 4], ppi: u32, raster: (u32, u32)) -> Option<Region> {
    if rect.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let [a, b, c, d] = rect;
    let scale = f64::from(ppi) / 72.0;
    // Pixel i's center is i + 0.5: it lies in [lo, hi) for i from ⌈lo − 0.5⌉ before ⌈hi − 0.5⌉.
    let span = |p: f64, q: f64| {
        let (lo, hi) = (p.min(q) * scale, p.max(q) * scale);
        ((lo - 0.5).ceil(), (hi - 0.5).ceil())
    };
    let (x0, x1) = span(a, c);
    let (y0, y1) = span(b, d);
    if x0 >= x1 || y0 >= y1 {
        return pixel_region([(a + c) / 2.0, (b + d) / 2.0], ppi, raster);
    }
    let clip = |v: f64, side: u32| v.clamp(0.0, f64::from(side)) as u32;
    let (x0, x1) = (clip(x0, raster.0), clip(x1, raster.0));
    let (y0, y1) = (clip(y0, raster.1), clip(y1, raster.1));
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    Some(Region {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// The bytes of the plates of the tiles meeting `rect`'s region at `ppi`, as [`tile_region`]
/// clips them at the raster's edge.
fn held_bytes(rect: [f64; 4], ppi: u32, plates: usize, raster: (u32, u32)) -> u64 {
    let Some(region) = area_region(rect, ppi, raster) else {
        return 0;
    };
    let Ok(cells) = tile_cells(region, raster) else {
        return 0;
    };
    let pixels = cells
        .into_iter()
        .map(|(column, row)| {
            let tile = tile_region(column, row, raster);
            u64::from(tile.width) * u64::from(tile.height)
        })
        .fold(0u64, u64::saturating_add);
    pixels.saturating_mul(u64::try_from(plates).unwrap_or(u64::MAX))
}

/// The ppi a held reading of `rect` (shown points) is made at: `ppi`, the
/// setting, when the tiles of its region at it, × `plates` bytes, are at most [`METER_BYTES`];
/// else the largest ppi below it that fits. `raster_at` gives the page raster at a ppi.
pub fn held_ppi(
    rect: [f64; 4],
    ppi: u32,
    plates: usize,
    raster_at: impl Fn(u32) -> (u32, u32),
) -> u32 {
    let ppi = ppi.max(1);
    let fits = |d: u32| held_bytes(rect, d, plates, raster_at(d)) <= METER_BYTES;
    let first = held_bytes(rect, ppi, plates, raster_at(ppi));
    if first <= METER_BYTES {
        return ppi;
    }
    // The bytes grow about as the square of the ppi: start near the estimate, then step to the
    // largest ppi that fits and whose next one does not.
    let estimate = f64::from(ppi) * (METER_BYTES as f64 / first as f64).sqrt();
    let mut d = (estimate.floor() as u32).clamp(1, ppi - 1);
    if fits(d) {
        while d + 1 < ppi && fits(d + 1) {
            d += 1;
        }
    } else {
        while d > 1 && !fits(d) {
            d -= 1;
        }
    }
    d
}

/// The intersection of two regions, if not empty.
fn meet(a: Region, b: Region) -> Option<Region> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x.saturating_add(a.width)).min(b.x.saturating_add(b.width));
    let y1 = (a.y.saturating_add(a.height)).min(b.y.saturating_add(b.height));
    (x0 < x1 && y0 < y1).then(|| Region {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// Reads `region` of page `page`'s raster at `ppi` from `tiles` (each pixel once; a tile of
/// another page or ppi is passed over): per ink of `inks` with a plate in a tile read its Σ v,
/// and the counted inks' total. The cancel flag is polled between tiles. A tile missing for part
/// of the region is the caller's error; a plate a tile lacks counts 0 there.
pub fn read(
    page: usize,
    ppi: u32,
    tiles: &[Arc<Tile>],
    region: Region,
    inks: &[Ink],
    cancel: &Cancel,
) -> Result<Reading, Canceled> {
    let mut sums: BTreeMap<String, u64> = BTreeMap::new();
    let mut pixels = 0u64;
    let mut total_sum = 0u64;
    let mut total_max = 0u32;
    let mut seen: Vec<(u32, u32)> = Vec::new();
    let mut totals: Vec<u32> = Vec::new();
    for tile in tiles
        .iter()
        .filter(|tile| tile.key.page == page && tile.key.ppi == ppi)
    {
        if cancel.is_cancelled() {
            return Err(Canceled);
        }
        let Some(cut) = meet(tile.region, region) else {
            continue;
        };
        let cell = (tile.key.column, tile.key.row);
        if seen.contains(&cell) {
            continue;
        }
        seen.push(cell);
        let width = cut.width as usize;
        let stride = tile.region.width as usize;
        let left = (cut.x - tile.region.x) as usize;
        totals.clear();
        totals.resize(width * cut.height as usize, 0);
        for ink in inks {
            let Some(plate) = tile.plate(&ink.name) else {
                continue;
            };
            let mut sum = 0u64;
            for (row, line) in totals.chunks_mut(width).enumerate() {
                let start = ((cut.y - tile.region.y) as usize + row) * stride + left;
                let Some(samples) = plate.samples.get(start..start + width) else {
                    continue;
                };
                sum += samples.iter().map(|v| u64::from(*v)).sum::<u64>();
                if ink.counted {
                    for (total, v) in line.iter_mut().zip(samples) {
                        *total += u32::from(*v);
                    }
                }
            }
            *sums.entry(ink.name.clone()).or_default() += sum;
        }
        pixels += totals.len() as u64;
        total_sum += totals.iter().map(|v| u64::from(*v)).sum::<u64>();
        total_max = totals.iter().copied().fold(total_max, u32::max);
    }
    debug_assert_eq!(
        pixels,
        u64::from(region.width) * u64::from(region.height),
        "the tiles cover the region"
    );
    Ok(Reading {
        page,
        ppi,
        region,
        pixels,
        sums,
        total_sum,
        total_max,
    })
}

/// The total coverage limit in percent: the default, the least, the most.
pub const LIMIT: [u32; 3] = [300, 0, 500];

/// What a marking of the places over the limit is made with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Over {
    /// The counted inks' names, sorted.
    pub counted: Vec<String>,
    /// The limit in percent.
    pub limit: u32,
    /// The page's sums at the measurement resolution, the counted inks'; `None`, the tile's
    /// own samples mark.
    pub sums: Option<PageSums>,
}

/// The pixels of `tile` over the limit, a byte a pixel of its region: 255 where the counted
/// inks' Σ v, T, is over the limit L (100 · T > 255 · L), 0 elsewhere, exactly at the limit too.
/// A counted ink with no plate in the tile adds nothing. With the sums of the tile's page, 255
/// where any place under the pixel is over it at the measurement resolution.
pub fn over(tile: &Tile, what: &Over) -> Vec<u8> {
    // T is an integer: over ⌊255 · L / 100⌋ are the same pixels.
    let most = u16::try_from(255 * u64::from(what.limit) / 100).unwrap_or(u16::MAX);
    if let Some(PageSums(sums)) = &what.sums
        && sums.page == tile.key.page
    {
        return sums.mask(tile.region, tile.key.ppi, most);
    }
    let pixels = tile.region.width as usize * tile.region.height as usize;
    // Saturating: 258 full planes pass `u16`, far above every limit.
    let mut sums = vec![0u16; pixels];
    for plate in what.counted.iter().filter_map(|name| tile.plate(name)) {
        for (sum, v) in sums.iter_mut().zip(&plate.samples) {
            *sum = sum.saturating_add(u16::from(*v));
        }
    }
    sums.iter()
        .map(|sum| if *sum > most { 255 } else { 0 })
        .collect()
}

/// The minimum dot in tenths of a percent: the
/// default, the least but 0, the most. From 4 to 7 no sample lies under it, but the print of the
/// highlights has its gain.
pub const DOT: [u32; 3] = [20, 4, 500];

/// The sample the engine's plate holds for a tint of `tenths` of a percent:
/// ⌊⌊65535 · tenths / 1000⌋ / 256⌋, as the engine
/// takes a tint to 16 bits and cuts it to 8. It never falls as the tint grows.
pub fn dot(tenths: u32) -> u8 {
    u8::try_from(65535 * u64::from(tenths) / 1000 / 256).unwrap_or(u8::MAX)
}

/// What a marking of the places with a weak ink is made with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Weak {
    /// The inks' names, sorted, each with its least sample that is not weak: [`dot`] of its
    /// minimum dot (`Flexo::dot_of`); none, the ink never prints and is weak in any sample.
    pub inks: Vec<(String, Option<u8>)>,
}

/// The pixels of `tile` where an ink is weaker than its minimum dot, a byte a
/// pixel of its region as [`over`]'s mask: 255 where the sample v of at least one of the inks is
/// 0 < v < dot, 0 elsewhere: no ink is not weak, nor is an ink at the dot itself, and weak inks
/// do not add up. An ink with no plate in the tile is nowhere.
pub fn weak(tile: &Tile, what: &Weak) -> Vec<u8> {
    let mut mask = vec![0u8; tile.region.width as usize * tile.region.height as usize];
    for (name, dot) in &what.inks {
        let Some(plate) = tile.plate(name) else {
            continue;
        };
        let weakest = dot.map_or(u8::MAX, |dot| dot.saturating_sub(1));
        for (marked, v) in mask.iter_mut().zip(&plate.samples) {
            *marked |= if *v > 0 && *v <= weakest { 255 } else { 0 };
        }
    }
    mask
}

/// What a marking of the places where inks lie over each other is made with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overlap {
    /// The inks' names, sorted.
    pub inks: Vec<String>,
}

/// How many of the inks lie at each pixel of `tile`, a byte a pixel of its
/// region: the number of them whose sample v is over 0, 255 where there are 255 or more. From
/// sample 1 an ink lies there, however weak: the engine cuts a tint under 0.4 %
/// to 0. An ink with no plate in the tile is nowhere.
pub fn overlap(tile: &Tile, what: &Overlap) -> Vec<u8> {
    let mut counts = vec![0u8; tile.region.width as usize * tile.region.height as usize];
    for plate in what.inks.iter().filter_map(|name| tile.plate(name)) {
        for (count, v) in counts.iter_mut().zip(&plate.samples) {
            *count = count.saturating_add(u8::from(*v > 0));
        }
    }
    counts
}

/// What a marking of the places where two pages differ is made with.
///
#[derive(Clone, Debug)]
pub struct Differ {
    /// What the comparison found of the two pages, by pair of inks.
    pub unlike: Arc<Unlike>,
    /// Which of the two pages is marked.
    pub side: Side,
    /// The pairs of inks shown, in the order of the comparison.
    pub shown: Vec<bool>,
    /// The resolution this page was compared at.
    pub ppi: u32,
    /// The width of the raster this page was compared in, where that was its mirror image: what lay at
    /// the left of the page lay at the right of it.
    pub mirror: Option<u32>,
    /// How many pixels further the marks reach in a picture coarser than the comparison, so that a
    /// small one is seen.
    pub grow: u32,
}

/// Of one comparison, by its address: its pixels are too many to compare.
impl PartialEq for Differ {
    fn eq(&self, other: &Differ) -> bool {
        Arc::ptr_eq(&self.unlike, &other.unlike)
            && (self.side, self.ppi, self.grow) == (other.side, other.ppi, other.grow)
            && self.mirror == other.mirror
            && self.shown == other.shown
    }
}

impl Eq for Differ {}

/// The pixels of `tile` where the two pages differ, a byte a pixel of its region: 1 where the first
/// page alone has an ink, 2 where the second has, 0 elsewhere. Its plates are not read.
pub fn differ(tile: &Tile, what: &Differ) -> Vec<u8> {
    let Region {
        x,
        y,
        width,
        height,
    } = tile.region;
    let grow = match tile.key.ppi < what.ppi {
        true => what.grow,
        false => 0,
    };
    let ppi = tile.key.ppi;
    let marks = |left: u32, right: u32| {
        let region = [left, y, right, y + height];
        (what.unlike).mask(what.side, region, ppi, &what.shown, grow)
    };
    let Some(mirror) = what.mirror else {
        return marks(x, x + width);
    };
    // The raster of the comparison as wide as it is at this resolution: the same place from its right.
    let wide = f64::from(mirror) * f64::from(ppi) / f64::from(what.ppi.max(1));
    let from_right = |x: u32| (wide.round() as u32).saturating_sub(x);
    let (left, right) = (from_right(x + width), from_right(x));
    let found = marks(left, right);
    // Rounded, the page may be a pixel wider than that raster: nothing is marked there.
    let mut mask = vec![0; width as usize * height as usize];
    let rows = found.chunks_exact(((right - left) as usize).max(1));
    for (row, found) in mask.chunks_exact_mut((width as usize).max(1)).zip(rows) {
        for (to, from) in row.iter_mut().zip(found.iter().rev()) {
            *to = *from;
        }
    }
    mask
}

/// What a picture is marked by: the one tool that is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Marks {
    /// The places over the total coverage limit.
    Over(Over),
    /// The places where an ink is weaker than the minimum dot.
    Weak(Weak),
    /// The places where inks lie over each other.
    Overlap(Overlap),
    /// The places where two pages differ.
    Differ(Differ),
}

impl Marks {
    /// The mask of `tile`, a byte a pixel of its region: [`over`]'s or [`weak`]'s, 255 at a
    /// marked pixel and 0 elsewhere, or [`overlap`]'s, the pixel's number of inks, or [`differ`]'s,
    /// the page that has more. Which bytes take a color, the look says (`ifpdf_view_drawing::Look`).
    pub fn mask(&self, tile: &Tile) -> Vec<u8> {
        match self {
            Marks::Over(what) => over(tile, what),
            Marks::Weak(what) => weak(tile, what),
            Marks::Overlap(what) => overlap(tile, what),
            Marks::Differ(what) => differ(tile, what),
        }
    }
}

/// The tenths of a percent of a mean `sum / (255 · pixels)`, rounded half up in integers:
/// ⌊(2000 · Σ + 255 · n) / (510 · n)⌋; 0 over no pixel.
pub fn tenths(sum: u64, pixels: u64) -> u64 {
    if pixels == 0 {
        return 0;
    }
    let (sum, pixels) = (u128::from(sum), u128::from(pixels));
    u64::try_from((2000 * sum + 255 * pixels) / (510 * pixels)).unwrap_or(u64::MAX)
}

/// [`tenths`] as text with one decimal and a point: "36.9".
pub fn percent(sum: u64, pixels: u64) -> String {
    let tenths = tenths(sum, pixels);
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// Whether the cancel flag is set.
pub(crate) fn stopped(cancel: &Cancel) -> bool {
    cancel.is_cancelled()
}

#[cfg(test)]
mod tests;
