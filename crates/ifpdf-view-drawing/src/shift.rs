//! The plates as they stand on the print when the inks do not meet:
//! each ink moved whole by its own number of pixels, cut out of the tiles a window holds,
//! before the print and the covering, so that an opaque ink covers where it now stands and what
//! it left comes out. How far an ink goes is its maker's rule (`ifpdf-view-qc`), not this file's.
//!
//! A cell shifted reads its neighbors. One that is not there yet costs the cell the pixels that
//! read it, never the whole cell ([`part`]).

use crate::compose::ShownInks;
use crate::cut::{CUT_NEAR, Cut, CutPlace, Mask};
use crate::field::Field;
use crate::lines::Lines;
use crate::tiles::{Plate, Samples, Tile, TileKey};
use crate::{Region, TILE_SIDE};

/// How far each ink stands from its place at one ppi, whole pixels right and down; an ink not
/// named stands in its place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offsets(pub Vec<(String, [i32; 2])>);

impl Offsets {
    /// How far the ink `name` stands from its place.
    fn of(&self, name: &str) -> [i32; 2] {
        let found = self.0.iter().find(|(ink, _)| ink == name);
        found.map_or([0, 0], |(_, offset)| *offset)
    }
}

/// The rectangle of a cell that can be shown, and the least k of the tiles it is read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub region: Region,
    pub k: u8,
}

/// The pixels two regions share, if any.
fn meet(a: Region, b: Region) -> Option<Region> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let right = a.x.saturating_add(a.width).min(b.x.saturating_add(b.width));
    let bottom = (a.y.saturating_add(a.height)).min(b.y.saturating_add(b.height));
    (x < right && y < bottom).then(|| Region {
        x,
        y,
        width: right - x,
        height: bottom - y,
    })
}

/// What of a rectangle of the picture an ink reads from one tile of the sheet.
struct Piece {
    cell: (u32, u32),
    /// The pixels of the picture.
    rect: Region,
    /// The pixel of the sheet the first of them shows.
    from: (u32, u32),
}

/// Where the pixels of `rect` of an ink standing `offset` from its place come from: the rectangle
/// less the offset, read through the field, cut at the tiles' borders; nothing off the sheet where
/// the field does not repeat. The one place that says where a pixel of the print comes from:
/// [`part`] and [`moved`] both walk it.
fn readings(rect: Region, offset: [i32; 2], field: &Field) -> Vec<Piece> {
    pieces(rect, offset, field, OWN)
}

/// Which copy a place reads on each axis: its own (`None`), or the one before (`Some(0)`: left,
/// above) or after (`Some(1)`) that lends it.
type Sides = [Option<usize>; 2];

/// The place's own copy.
const OWN: Sides = [None, None];



const LENDERS: [Sides; 8] = [
    [Some(0), None],
    [Some(1), None],
    [None, Some(0)],
    [None, Some(1)],
    [Some(0), Some(0)],
    [Some(1), Some(0)],
    [Some(0), Some(1)],
    [Some(1), Some(1)],
];

/// How near an empty place a place of the copy takes its lender's inks too:
/// within two pixels, the 5 × 5 around it.
const NEAR: u32 = 2;

/// The readings of [`readings`] from the copies `sides` names on each axis.
fn pieces(rect: Region, offset: [i32; 2], field: &Field, sides: Sides) -> Vec<Piece> {
    // (cell, the first pixel of the picture, of the sheet, how many).
    let side = |axis: usize, by: i32, start: u32, length: u32| {
        let by = i64::from(by);
        let first = i64::from(start) - by;
        let mut strips: Vec<(u32, u32, u32, u32)> = Vec::new();
        let runs = match sides.get(axis).copied().flatten() {
            None => field.runs(axis, first, first + i64::from(length)),
            Some(side) => field.lent(axis, side, first, first + i64::from(length)),
        };
        for run in runs {
            let mut done = 0;
            while done < run.len {
                let from = run.from + done;
                let most = TILE_SIDE - from % TILE_SIDE;
                let len = most.min(run.len - done);
                let at = run.at + i64::from(done) + by;
                strips.push((from / TILE_SIDE, at as u32, from, len));
                done += len;
            }
        }
        strips
    };
    let columns = side(0, offset[0], rect.x, rect.width);
    let rows = side(1, offset[1], rect.y, rect.height);
    let piece = |&(row, y, top, height): &(u32, u32, u32, u32)| {
        columns.iter().map(move |&(column, x, left, width)| Piece {
            cell: (column, row),
            rect: Region {
                x,
                y,
                width,
                height,
            },
            from: (left, top),
        })
    };
    rows.iter().flat_map(piece).collect()
}

fn area(region: Option<Region>) -> u64 {
    region.map_or(0, |r| u64::from(r.width) * u64::from(r.height))
}

/// Of the rectangles of `part` that share no pixel with any of `holes`, the one that keeps the
/// most pixels of `image`, then the largest; `None` where there is none.
fn clear(part: Region, image: Region, holes: &[Region]) -> Option<Region> {
    // Such a rectangle, as large as it can be, ends at the part's sides or at a hole's.
    let sides = |own: u32, of: &dyn Fn(&Region) -> u32| {
        let mut sides: Vec<u32> = holes.iter().map(of).chain([own]).collect();
        sides.sort_unstable();
        sides.dedup();
        sides
    };
    let lefts = sides(part.x, &|hole| hole.x + hole.width);
    let rights = sides(part.x + part.width, &|hole| hole.x);
    let mut best: Option<((u64, u64), Region)> = None;
    let mut taken: Vec<(u32, u32)> = Vec::with_capacity(holes.len() + 1);
    for left in &lefts {
        for right in rights.iter().filter(|right| *right > left) {
            taken.clear();
            taken.extend(
                holes
                    .iter()
                    .filter(|hole| hole.x < *right && hole.x + hole.width > *left)
                    .map(|hole| (hole.y, hole.y + hole.height)),
            );
            taken.sort_unstable();
            let bottom = part.y + part.height;
            taken.push((bottom, bottom));
            // The rows between the holes over these columns.
            let mut top = part.y;
            for (from, to) in &taken {
                if top < *from {
                    let region = Region {
                        x: *left,
                        y: top,
                        width: right - left,
                        height: from - top,
                    };
                    let keeps = (area(meet(region, image)), area(Some(region)));
                    if best.is_none_or(|(most, _)| keeps > most) {
                        best = Some((keeps, region));
                    }
                }
                top = top.max(*to);
            }
        }
    }
    best.map(|(_, region)| region)
}

/// What of a cell can be shown: none of its pixels read by any ink from a tile not there.
/// `within`: where pictures are made; `image`: the region the window's image will cover; `held`:
/// the k of the tile held for a cell, the cell's own one among them. `None`: nothing yet.
///
/// The pixels that read a missing tile are a rectangle for each ink and tile. Of the rectangles of
/// the cell clear of them the part is the one that keeps the most of `image`, then the largest: so
/// a cell shows all of the image in it once that region's readings are held, whatever lies beyond.
pub fn part(
    cell: Region,
    within: Region,
    image: Region,
    offsets: &Offsets,
    field: &Field,
    held: &dyn Fn((u32, u32)) -> Option<u8>,
) -> Option<Part> {
    // An ink not named stands in its place, so the cell's own tile is always read.
    let mut ways = vec![[0, 0]];
    for (_, offset) in &offsets.0 {
        if !ways.contains(offset) {
            ways.push(*offset);
        }
    }
    let mut part = meet(cell, within)?;
    // With Overhang a place reads its lenders, and the faults each copy's places within two of it
    // ([`faults`]); with a cut each copy's within two: a missing one holds back the places that
    // read it.
    let lends = field.lends();
    let sides: &[Sides] = if lends { &ALL_SIDES } else { &[OWN] };
    let near = if lends { NEAR } else { 0 };
    let mut holes: Vec<Region> = Vec::new();
    for way in &ways {
        for &by in sides {
            let rect = grown(part, near);
            let missing = pieces(rect, *way, field, by).into_iter();
            let missing = missing.filter(|piece| held(piece.cell).is_none());
            holes.extend(missing.filter_map(|piece| meet(grown(piece.rect, near), part)));
        }
    }
    if !holes.is_empty() {
        part = clear(part, image, &holes)?;
    }
    let read = ways.iter().flat_map(|way| {
        let pieces = sides.iter().flat_map(|&by| pieces(part, *way, field, by));
        pieces.collect::<Vec<_>>()
    });
    let k = read.filter_map(|piece| held(piece.cell)).min()?;
    Some(Part { region: part, k })
}

/// The own copy, then the lenders.
const ALL_SIDES: [Sides; 9] = [
    OWN, LENDERS[0], LENDERS[1], LENDERS[2], LENDERS[3], LENDERS[4], LENDERS[5], LENDERS[6],
    LENDERS[7],
];

/// `region` grown by `by` on each side, cut at the raster's top left.
fn grown(region: Region, by: u32) -> Region {
    let (x, y) = (region.x.saturating_sub(by), region.y.saturating_sub(by));
    Region {
        x,
        y,
        width: region.x + region.width + by - x,
        height: region.y + region.height + by - y,
    }
}

/// The sheet's pixel of each place of `from..from + length` on `axis`, read in the copy itself and
/// in the copies before and after that lend it ([`Field::lent`]).
fn homes(field: &Field, axis: usize, from: i64, length: u32) -> [Vec<Option<u32>>; 3] {
    let to = from + i64::from(length);
    let fill = |runs: Vec<crate::field::Run>| {
        let mut out: Vec<Option<u32>> = vec![None; length as usize];
        for run in runs {
            for step in 0..run.len {
                let place = usize::try_from(run.at + i64::from(step) - from).ok();
                if let Some(slot) = place.and_then(|place| out.get_mut(place)) {
                    *slot = Some(run.from + step);
                }
            }
        }
        out
    };
    [
        fill(field.runs(axis, from, to)),
        fill(field.lent(axis, 0, from, to)),
        fill(field.lent(axis, 1, from, to)),
    ]
}

/// The plates `names` over the rectangle of the unshifted field at `at` of `size` as the print has
/// them: every copy whose frame holds a place, its own and the
/// lenders, added ink by ink, at most 255, every ink alike. 0 where nothing is read. The composite
/// and the Inkspector both read Overhang through it, and the staggered cut: with `cut` and a field
/// it stands on, the die decides ([`by_cut`]).
pub fn printed<'a>(
    at: [i64; 2],
    (width, height): (u32, u32),
    names: &[String],
    field: (&Field, Option<&Cut>),
    tiles: &dyn Fn((u32, u32)) -> Option<&'a Tile>,
) -> Vec<Vec<u8>> {
    let planes: Vec<Plane<'_>> = names.iter().map(|name| Plane::Ink(name)).collect();
    read_planes(at, (width, height), &planes, field, tiles)
}

/// A plane of a tile, as the field is read by.
#[derive(Clone, Copy)]
enum Plane<'n> {
    Ink(&'n str),
    /// The share of the lines ([`Lines::share`]).
    Share,
}

impl Plane<'_> {
    fn of(self, tile: &Tile) -> Option<&[u8]> {
        match self {
            Plane::Ink(name) => tile.plate(name).map(|plate| &plate.samples[..]),
            Plane::Share => tile.lines.as_ref().map(|lines| lines.share.as_slice()),
        }
    }
}

/// [`printed`] of any planes of the tiles.
fn read_planes<'a>(
    at: [i64; 2],
    (width, height): (u32, u32),
    planes: &[Plane<'_>],
    (field, cut): (&Field, Option<&Cut>),
    tiles: &dyn Fn((u32, u32)) -> Option<&'a Tile>,
) -> Vec<Vec<u8>> {
    if let (Some(cut), Some((_, place))) = (cut, field.cut()) {
        return by_cut(at, (width, height), planes, (field, cut, place), tiles);
    }
    // Each copy's reading as strips of the sheet on each axis, cut at the tiles' borders: the own
    // copy's over the rectangle, the lenders' only where they reach, so a place out of the overlaps
    // costs what it costs without them.
    let strips = |axis: usize, side: Option<usize>, from: i64, length: u32| {
        let to = from + i64::from(length);
        let runs = match side {
            None => field.runs(axis, from, to),
            Some(side) => field.lent(axis, side, from, to),
        };
        // (the first place from `from`, the cell, the first pixel of the sheet, how many).
        let mut out: Vec<(usize, u32, u32, u32)> = Vec::new();
        for run in runs {
            let mut done = 0;
            while done < run.len {
                let first = run.from + done;
                let len = (TILE_SIDE - first % TILE_SIDE).min(run.len - done);
                if let Ok(place) = usize::try_from(run.at + i64::from(done) - from) {
                    out.push((place, first / TILE_SIDE, first, len));
                }
                done += len;
            }
        }
        out
    };
    let sides = [None, Some(0), Some(1)];
    let columns = sides.map(|side| strips(0, side, at[0], width));
    let rows = sides.map(|side| strips(1, side, at[1], height));
    let of = |maps: &'_ [Vec<(usize, u32, u32, u32)>; 3], side: Option<usize>| {
        maps.get(side.map_or(0, |side| side + 1))
            .cloned()
            .unwrap_or_default()
    };
    let mut out = vec![vec![0u8; width as usize * height as usize]; planes.len()];
    for by in ALL_SIDES {
        for (y, row, top, high) in of(&rows, by[1]) {
            for (x, column, left, wide) in of(&columns, by[0]) {
                let Some(tile) = tiles((column, row)) else {
                    continue;
                };
                let (Some(left), Some(top)) = (
                    left.checked_sub(tile.region.x),
                    top.checked_sub(tile.region.y),
                ) else {
                    continue;
                };
                let wide = wide as usize;
                for (plane, plate) in planes.iter().zip(&mut out) {
                    let Some(from) = plane.of(tile) else {
                        continue;
                    };
                    for line in 0..high {
                        let at = (top + line) as usize * tile.region.width as usize + left as usize;
                        let to = (y + line as usize) * width as usize + x;
                        if let (Some(samples), Some(slots)) =
                            (from.get(at..at + wide), plate.get_mut(to..to + wide))
                        {
                            for (slot, sample) in slots.iter_mut().zip(samples) {
                                *slot = slot.saturating_add(*sample);
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// A place both copies draw.
pub const OVERLAP: u8 = 1;
/// A place no copy's cut holds.
pub const GAP: u8 = 2;

/// The layout's faults over the unshifted field at `at` of `size`, a byte a place: 0, [`OVERLAP`]
/// or [`GAP`]. Without a cut a place is an overlap where two
/// copies, told apart by their index, each draw (by `printing`, the page's inks but the technical
/// ones) at every place of the 5 × 5 around it: each copy's drawn mask over the region and two
/// pixels round it, eroded by a 5-wide minimum along the rows, then the columns, then met across
/// the copies. With a cut, by the cut's outlines, holes filled: a place no copy's outline holds at
/// the middle of its home pixel is a gap (but past the cut's box across an axis that does not
/// repeat), one two or more hold an overlap.
pub fn faults<'a>(
    at: [i64; 2],
    (width, height): (u32, u32),
    printing: &[String],
    (field, cut): (&Field, Option<&Cut>),
    tiles: &dyn Fn((u32, u32)) -> Option<&'a Tile>,
) -> Vec<u8> {
    let mut out = vec![0u8; width as usize * height as usize];
    if let (Some(cut), Some((_, place))) = (cut, field.cut()) {
        cut_faults(at, (width, height), (field, cut, place), &mut out);
        return out;
    }
    if !field.lends() {
        return out;
    }
    // Two copies hold a place only where the copy before lends on an axis: the places of those
    // columns and of those rows are judged, each copy's 5 × 5 read round them, and none other.
    let band = |axis: usize, from: i64, length: u32| {
        let runs = field.lent(axis, 0, from, from + i64::from(length));
        let first = runs.iter().map(|run| run.at).min()?;
        let last = runs.iter().map(|run| run.at + i64::from(run.len)).max()?;
        Some(((first - from) as u32, (last - first) as u32))
    };
    let mut bands = Vec::new();
    if let Some(columns) = band(0, at[0], width) {
        bands.push((columns, (0, height)));
    }
    if let Some(rows) = band(1, at[1], height) {
        bands.push(((0, width), rows));
    }
    for ((x, wide), (y, high)) in bands {
        let from = [at[0] + i64::from(x), at[1] + i64::from(y)];
        let deep = overlaps(from, (wide, high), printing, field, tiles);
        for (line, marks) in deep.chunks(wide as usize).enumerate() {
            let start = (y as usize + line) * width as usize + x as usize;
            if let Some(slots) = out.get_mut(start..start + wide as usize) {
                for (slot, mark) in slots.iter_mut().zip(marks) {
                    *slot |= *mark;
                }
            }
        }
    }
    out
}

/// A copy's places on an axis read from one tile: the first of them, the tile's column or row, the
/// first pixel of the sheet and how many.
struct Strip {
    place: usize,
    cell: u32,
    from: u32,
    len: u32,
}

/// The strips of each copy, by its index, over the places `from..from + length` on `axis`: read as
/// the place's own copy, or as the one before that lends it ([`Field::lent`]).
fn strips_by_copy(field: &Field, axis: usize, from: i64, length: u32) -> Vec<(i64, Vec<Strip>)> {
    let to = from + i64::from(length);
    let mut out: Vec<(i64, Vec<Strip>)> = Vec::new();
    for (before, runs) in [
        (0, field.runs(axis, from, to)),
        (1, field.lent(axis, 0, from, to)),
    ] {
        for run in runs {
            let copy = |done: u32| field.copy_index(axis, run.at + i64::from(done)) - before;
            let mut done = 0;
            while done < run.len {
                let (index, first) = (copy(done), run.from + done);
                let most = (TILE_SIDE - first % TILE_SIDE).min(run.len - done);
                let len = (1..most)
                    .find(|len| copy(done + len) != index)
                    .unwrap_or(most);
                if let Ok(place) = usize::try_from(run.at + i64::from(done) - from) {
                    let strip = Strip {
                        place,
                        cell: first / TILE_SIDE,
                        from: first,
                        len,
                    };
                    match out.iter_mut().find(|(known, _)| *known == index) {
                        Some((_, strips)) => strips.push(strip),
                        None => out.push((index, vec![strip])),
                    }
                }
                done += len;
            }
        }
    }
    out
}

/// [`faults`] without a cut over a rectangle: [`OVERLAP`] where two copies each draw at every
/// place of the 5 × 5 around a place.
fn overlaps<'a>(
    at: [i64; 2],
    (width, height): (u32, u32),
    printing: &[String],
    field: &Field,
    tiles: &dyn Fn((u32, u32)) -> Option<&'a Tile>,
) -> Vec<u8> {
    let near = i64::from(NEAR);
    let across = 2 * NEAR as usize;
    let (wide, high) = (width as usize + across, height as usize + across);
    // Each axis over the region and two round it.
    let columns = strips_by_copy(field, 0, at[0] - near, width + 2 * NEAR);
    let rows = strips_by_copy(field, 1, at[1] - near, height + 2 * NEAR);
    let mut deep = vec![0u8; width as usize * height as usize];
    let mut drawn = vec![false; wide * high];
    for (_, columns) in &columns {
        for (_, rows) in &rows {
            drawn.fill(false);
            for row in rows {
                for column in columns {
                    if let Some(tile) = tiles((column.cell, row.cell)) {
                        draw(tile, (column, row), printing, (&mut drawn, wide));
                    }
                }
            }
            // How many places in a row are drawn up to this one along the row; then, down each
            // column, how many rows in a row have five such.
            let mut down = vec![0usize; width as usize];
            for (j, line) in drawn.chunks(wide).enumerate() {
                let marks = (j.checked_sub(across))
                    .and_then(|row| deep.get_mut(row * width as usize..))
                    .unwrap_or_default();
                let mut marks = marks.iter_mut();
                let mut along = 0;
                let (before, line) = line.split_at(across.min(line.len()));
                for drawn in before {
                    along = if *drawn { along + 1 } else { 0 };
                }
                for (drawn, down) in line.iter().zip(&mut down) {
                    along = if *drawn { along + 1 } else { 0 };
                    *down = if along > across { *down + 1 } else { 0 };
                    if let Some(count) = marks.next()
                        && *down > across
                    {
                        *count = count.saturating_add(1);
                    }
                }
            }
        }
    }
    let mark = |count: u8| if count >= 2 { OVERLAP } else { 0 };
    deep.into_iter().map(mark).collect()
}

/// Marks the places of a copy's strips where any of `printing` draws in their tile, on a mask of
/// rows of `wide`.
fn draw(
    tile: &Tile,
    (column, row): (&Strip, &Strip),
    printing: &[String],
    (drawn, wide): (&mut [bool], usize),
) {
    let region = tile.region;
    let (Some(left), Some(top)) = (
        column.from.checked_sub(region.x),
        row.from.checked_sub(region.y),
    ) else {
        return;
    };
    let len = column.len.min(region.width.saturating_sub(left)) as usize;
    let lines = row.len.min(region.height.saturating_sub(top)) as usize;
    for plate in printing.iter().filter_map(|name| tile.plate(name)) {
        for line in 0..lines {
            let from = (top as usize + line) * region.width as usize + left as usize;
            let to = (row.place + line) * wide + column.place;
            if let (Some(samples), Some(slots)) = (
                plate.samples.get(from..from + len),
                drawn.get_mut(to..to + len),
            ) {
                for (slot, sample) in slots.iter_mut().zip(samples) {
                    *slot |= *sample > 0;
                }
            }
        }
    }
}

/// [`faults`] with a cut: each place's copies, its own and the lenders, by the middles of their
/// home pixels on the cut's outlines, holes filled.
fn cut_faults(
    at: [i64; 2],
    (width, height): (u32, u32),
    (field, cut, place): (&Field, &Cut, CutPlace),
    out: &mut [u8],
) {
    let (columns, rows) = (
        homes(field, 0, at[0], width),
        homes(field, 1, at[1], height),
    );
    // One mask over the homes' stretches on each axis, made when first read.
    let stretches = |maps: &[Vec<Option<u32>>; 3]| {
        let mut all: Vec<u32> = maps.iter().flatten().flatten().copied().collect();
        all.sort_unstable();
        all.dedup();
        let mut out: Vec<(u32, u32)> = Vec::new();
        for home in all {
            match out.last_mut() {
                Some(last) if home <= last.1 => last.1 = home + 1,
                _ => out.push((home, home + 1)),
            }
        }
        out
    };
    let (across, down) = (stretches(&columns), stretches(&rows));
    let mut masks: Vec<Option<Mask>> = std::iter::repeat_with(|| None)
        .take(across.len() * down.len())
        .collect();
    let find = |all: &[(u32, u32)], home: u32| {
        let index = all.partition_point(|s| s.1 <= home);
        all.get(index).filter(|s| s.0 <= home).map(|s| (index, *s))
    };
    // On an axis that does not repeat, a place past the cut's box there is no gap.
    let [l, t, r, b] = cut.bounds();
    let (x0, x1) = (l * place.per, r * place.per);
    let (y0, y1) = (t * place.per + place.down, b * place.per + place.down);
    let repeats = field.axes();
    for j in 0..height as usize {
        for i in 0..width as usize {
            let mut held = 0;
            for by in ALL_SIDES {
                let pick = |maps: &[Vec<Option<u32>>; 3], side: Option<usize>, at: usize| {
                    maps.get(side.map_or(0, |side| side + 1))?
                        .get(at)
                        .copied()
                        .flatten()
                };
                let (Some(x), Some(y)) = (pick(&columns, by[0], i), pick(&rows, by[1], j)) else {
                    continue;
                };
                let (Some((c, (left, right))), Some((r, (top, bottom)))) =
                    (find(&across, x), find(&down, y))
                else {
                    continue;
                };
                let Some(slot) = masks.get_mut(r * across.len() + c) else {
                    continue;
                };
                let mask = slot.get_or_insert_with(|| {
                    let region = Region {
                        x: left,
                        y: top,
                        width: right - left,
                        height: bottom - top,
                    };
                    cut.outlines(region, place)
                });
                let inside = mask.class(i64::from(x), i64::from(y));
                if inside.is_some_and(|class| class != crate::cut::Class::Outside) {
                    held += 1;
                }
            }
            let fault = match held {
                0 => {
                    // The own home past the cut's box across an axis that does not repeat.
                    let own = |maps: &[Vec<Option<u32>>; 3], at: usize| {
                        maps.first()?.get(at).copied().flatten()
                    };
                    let past = |home: Option<u32>, (low, high): (f64, f64), repeats: bool| {
                        let middle = home.map(|home| f64::from(home) + 0.5);
                        !repeats && middle.is_some_and(|m| m < low || m >= high)
                    };
                    let beyond = past(own(&columns, i), (x0, x1), repeats[0])
                        || past(own(&rows, j), (y0, y1), repeats[1]);
                    if beyond { 0 } else { GAP }
                }
                1 => 0,
                _ => OVERLAP,
            };
            if let Some(slot) = out.get_mut(j * width as usize + i) {
                *slot = fault;
            }
        }
    }
}

/// The places of the unshifted field at `at` of `size` with a staggered cut: each its own
/// copy, then the lenders in [`LENDERS`]' order, the first whose cut holds the middle of its home
/// pixel; where an edge of the cut meets that pixel, the nearest wholly inside within two. Every
/// ink alike from that pixel; none, 0.
fn by_cut<'a>(
    at: [i64; 2],
    (width, height): (u32, u32),
    planes: &[Plane<'_>],
    (field, cut, place): (&Field, &Cut, CutPlace),
    tiles: &dyn Fn((u32, u32)) -> Option<&'a Tile>,
) -> Vec<Vec<u8>> {
    let near = i64::from(CUT_NEAR);
    // Each axis: the sheet's pixel of each place in the copy itself and in the two lenders, and
    // the stretches of the sheet those within two of them make.
    let map = |axis: usize, from: i64, length: u32| {
        let count = length as usize;
        let fill = |runs: Vec<crate::field::Run>| {
            let mut out: Vec<Option<u32>> = vec![None; count];
            for run in runs {
                for step in 0..run.len {
                    let place = usize::try_from(run.at + i64::from(step) - from).ok();
                    if let Some(slot) = place.and_then(|place| out.get_mut(place)) {
                        *slot = Some(run.from + step);
                    }
                }
            }
            out
        };
        let to = from + i64::from(length);
        let maps = [
            fill(field.runs(axis, from, to)),
            fill(field.lent(axis, 0, from, to)),
            fill(field.lent(axis, 1, from, to)),
        ];
        let mut homes: Vec<i64> = maps
            .iter()
            .flatten()
            .flatten()
            .map(|&v| i64::from(v))
            .collect();
        homes.sort_unstable();
        homes.dedup();
        let mut stretches: Vec<(i64, i64)> = Vec::new();
        for home in homes {
            match stretches.last_mut() {
                Some(last) if home - near <= last.1 => last.1 = home + near + 1,
                _ => stretches.push((home - near, home + near + 1)),
            }
        }
        // Each place's home with the index of its stretch.
        let indexed = maps.map(|map| {
            let index = |home: Option<u32>| {
                let home = i64::from(home?);
                let index = stretches.partition_point(|s| s.1 <= home);
                stretches.get(index).filter(|s| s.0 <= home)?;
                Some((home, index))
            };
            map.into_iter().map(index).collect::<Vec<_>>()
        });
        (indexed, stretches)
    };
    let (columns, rows) = (map(0, at[0], width), map(1, at[1], height));
    // The mask of each pair of stretches, made when first read, by rows of stretches.
    let mut masks: Vec<Option<Mask>> = std::iter::repeat_with(|| None)
        .take(columns.1.len() * rows.1.len())
        .collect();
    let mut out = vec![vec![0u8; width as usize * height as usize]; planes.len()];
    for j in 0..height as usize {
        for i in 0..width as usize {
            let mut read = None;
            for by in ALL_SIDES {
                let pick = |maps: &[Vec<Option<(i64, usize)>>; 3], side: Option<usize>, place| {
                    let map = maps.get(side.map_or(0, |side| side + 1))?;
                    map.get(place).copied().flatten()
                };
                let (Some((x, c)), Some((y, r))) =
                    (pick(&columns.0, by[0], i), pick(&rows.0, by[1], j))
                else {
                    continue;
                };
                let (Some(&(left, right)), Some(&(top, bottom))) =
                    (columns.1.get(c), rows.1.get(r))
                else {
                    continue;
                };
                let Some(slot) = masks.get_mut(r * columns.1.len() + c) else {
                    continue;
                };
                let mask = slot.get_or_insert_with(|| {
                    let region = Region {
                        x: left.max(0) as u32,
                        y: top.max(0) as u32,
                        width: (right - left.max(0)).max(0) as u32,
                        height: (bottom - top.max(0)).max(0) as u32,
                    };
                    cut.mask(region, place)
                });
                if let Some(pixel) = mask.reads(x, y) {
                    read = Some(pixel);
                    break;
                }
            }
            let Some((x, y)) = read else {
                continue;
            };
            let (x, y) = (x as u32, y as u32);
            let Some(tile) = tiles((x / TILE_SIDE, y / TILE_SIDE)) else {
                continue;
            };
            let (Some(left), Some(top)) =
                (x.checked_sub(tile.region.x), y.checked_sub(tile.region.y))
            else {
                continue;
            };
            if left >= tile.region.width || top >= tile.region.height {
                continue;
            }
            let from = (top * tile.region.width + left) as usize;
            for (plane, plate) in planes.iter().zip(&mut out) {
                let value = plane.of(tile).and_then(|p| p.get(from)).copied();
                if let Some(slot) = plate.get_mut(j * width as usize + i) {
                    *slot = value.unwrap_or(0);
                }
            }
        }
    }
    out
}

/// The cells of the sheet [`printed`] reads for the rectangle of the unshifted field at `at` of
/// `size`: its own copy's within two pixels of it, and its lenders' under it; with a cut, its
/// lenders' within two too.
pub fn printed_cells(at: [i64; 2], (width, height): (u32, u32), field: &Field) -> Vec<(u32, u32)> {
    let near = i64::from(NEAR);
    // The faults read each copy's 5 × 5 ([`faults`]).
    let lent = near;
    let cells = |runs: Vec<crate::field::Run>| {
        let mut out: Vec<u32> = Vec::new();
        for run in runs.into_iter().filter(|run| run.len > 0) {
            for cell in run.from / TILE_SIDE..=(run.from + run.len - 1) / TILE_SIDE {
                if !out.contains(&cell) {
                    out.push(cell);
                }
            }
        }
        out
    };
    let axis = |axis: usize, from: i64, length: u32| {
        let to = from + i64::from(length);
        [
            cells(field.runs(axis, from - near, to + near)),
            cells(field.lent(axis, 0, from - lent, to + lent)),
            cells(field.lent(axis, 1, from - lent, to + lent)),
        ]
    };
    let (columns, rows) = (axis(0, at[0], width), axis(1, at[1], height));
    let of = |maps: &[Vec<u32>; 3], side: Option<usize>| {
        let map = maps.get(side.map_or(0, |side| side + 1));
        map.cloned().unwrap_or_default()
    };
    let mut out: Vec<(u32, u32)> = Vec::new();
    for by in ALL_SIDES {
        for row in of(&rows, by[1]) {
            for column in of(&columns, by[0]) {
                if !out.contains(&(column, row)) {
                    out.push((column, row));
                }
            }
        }
    }
    out
}

/// The shown inks' plates over `part` as they stand on the print, under the cell's own key: pixel
/// (x, y) of an ink is what the field shows at (x − dx, y − dy), 0 off the sheet. An ordinary tile, smaller
/// where a neighbor is missing: what follows works on it by its region.
/// The lines' share is read as a plane is, the greatest over the places of the shown inks, and the
/// ground's values go with the plates.
pub fn moved<'a>(
    key: TileKey,
    part: Region,
    shown: &ShownInks,
    offsets: &Offsets,
    (field, cut): (&Field, Option<&Cut>),
    tiles: &dyn Fn((u32, u32)) -> Option<&'a Tile>,
) -> Tile {
    let width = part.width as usize;
    let pixels = width * part.height as usize;
    // The plates in the order of the cell's own tile, then those its neighbors alone have.
    let mut plates: Vec<Plate> = Vec::new();
    let mut sources: Vec<(u32, u32)> = Vec::new();
    let sides: &[Sides] = if field.lends() { &ALL_SIDES } else { &[OWN] };
    for offset in [[0, 0]].iter().chain(offsets.0.iter().map(|(_, by)| by)) {
        for piece in sides
            .iter()
            .flat_map(|&by| pieces(part, *offset, field, by))
        {
            if !sources.contains(&piece.cell) {
                sources.push(piece.cell);
            }
        }
    }
    for plate in sources
        .iter()
        .filter_map(|cell| tiles(*cell))
        .flat_map(|t| &t.plates)
    {
        let is_shown = shown.inks.iter().any(|ink| ink.name == plate.name);
        if is_shown && !plates.iter().any(|known| known.name == plate.name) {
            plates.push(plate.like(Samples::empty(pixels)));
        }
    }
    let mut ways: Vec<[i32; 2]> = Vec::new();
    for plate in &plates {
        let way = offsets.of(&plate.name);
        if !ways.contains(&way) {
            ways.push(way);
        }
    }
    let lined = || {
        let held = sources.iter().filter_map(|cell| tiles(*cell));
        held.filter(|tile| tile.lines.is_some())
    };
    let mut lines = lined().next().is_some().then(|| Lines {
        share: vec![0; pixels],
        ground: (plates.iter())
            .map(|plate| {
                let of = lined().find(|tile| tile.plate(&plate.name).is_some());
                of.map_or(0, |tile| tile.ground(&plate.name))
            })
            .collect(),
    });
    let most = |share: &mut [u8], read: &[u8]| {
        for (share, read) in share.iter_mut().zip(read) {
            *share = (*share).max(*read);
        }
    };
    if field.lends() {
        // The copies are summed on the field before any shift: each ink reads the print at its
        // offset.
        for way in ways {
            let names: Vec<String> = (plates.iter())
                .filter(|plate| offsets.of(&plate.name) == way)
                .map(|plate| plate.name.clone())
                .collect();
            let at = [
                i64::from(part.x) - i64::from(way[0]),
                i64::from(part.y) - i64::from(way[1]),
            ];
            let size = (part.width, part.height);
            let read = printed(at, size, &names, (field, cut), tiles);
            for (name, samples) in names.iter().zip(read) {
                if let Some(plate) = plates.iter_mut().find(|plate| plate.name == *name) {
                    plate.samples = samples.into();
                }
            }
            if let Some(lines) = &mut lines {
                for share in read_planes(at, size, &[Plane::Share], (field, cut), tiles) {
                    most(&mut lines.share, &share);
                }
            }
        }
        return Tile {
            key,
            region: part,
            plates,
            lines,
            ring: None,
            free: false,
        };
    }
    let lay = |plane: Plane<'_>, way: [i32; 2], to: &mut [u8]| {
        for piece in readings(part, way, field) {
            let Some(tile) = tiles(piece.cell) else {
                continue;
            };
            let Some(from) = plane.of(tile) else {
                continue;
            };
            let (left, top) = (piece.from.0 - tile.region.x, piece.from.1 - tile.region.y);
            let length = piece.rect.width as usize;
            for row in 0..piece.rect.height {
                let at = (top + row) as usize * tile.region.width as usize + left as usize;
                let out = (piece.rect.y + row - part.y) as usize * width
                    + (piece.rect.x - part.x) as usize;
                if let (Some(samples), Some(line)) =
                    (from.get(at..at + length), to.get_mut(out..out + length))
                {
                    line.copy_from_slice(samples);
                }
            }
        }
    };
    for plate in &mut plates {
        let way = offsets.of(&plate.name);
        let mut samples = vec![0; pixels];
        lay(Plane::Ink(&plate.name), way, &mut samples);
        plate.samples = samples.into();
    }
    if let Some(lines) = &mut lines {
        for way in ways {
            let mut share = vec![0; pixels];
            lay(Plane::Share, way, &mut share);
            most(&mut lines.share, &share);
        }
    }
    Tile {
        key,
        region: part,
        plates,
        lines,
        ring: None,
        free: false,
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_host::Cancel;

    use super::*;
    use crate::compose::ShownInk;
    use crate::cover::InkKind;
    use crate::cut::{Class, CutFace};
    use crate::tiles::{tile_cells, tile_region};

    /// The last cells are cut.
    const RASTER: (u32, u32) = (600, 520);
    const INKS: [&str; 3] = ["Cyan", "Black", "Die cut"];

    /// Random samples of the whole raster, an ink each, from a fixed seed (xorshift).
    fn plates() -> Vec<Vec<u8>> {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        };
        let pixels = (RASTER.0 * RASTER.1) as usize;
        INKS.map(|_| (0..pixels).map(|_| next()).collect()).to_vec()
    }

    fn key(column: u32, row: u32) -> TileKey {
        TileKey {
            hash: [0; 32],
            options: 0,
            page: 1,
            ppi: 576,
            k: if (column, row) == (1, 1) { 1 } else { 4 },
            column,
            row,
        }
    }

    fn tiles(plates: &[Vec<u8>]) -> Vec<Tile> {
        let whole = Region {
            x: 0,
            y: 0,
            width: RASTER.0,
            height: RASTER.1,
        };
        let cut = |region: Region, samples: &[u8]| -> Vec<u8> {
            (region.y..region.y + region.height)
                .flat_map(|y| {
                    let at = (y * RASTER.0 + region.x) as usize;
                    samples[at..at + region.width as usize].to_vec()
                })
                .collect()
        };
        tile_cells(whole, RASTER)
            .unwrap()
            .into_iter()
            .map(|(column, row)| {
                let region = tile_region(column, row, RASTER);
                let plate = |(name, samples): (&str, &Vec<u8>)| {
                    Plate::new(name, None, cut(region, samples))
                };
                Tile {
                    key: key(column, row),
                    region,
                    plates: INKS.into_iter().zip(plates).map(plate).collect(),
                    lines: None,
                    ring: None,
                    free: false,
                }
            })
            .collect()
    }

    fn shown() -> ShownInks {
        ShownInks {
            inks: INKS
                .map(|name| ShownInk {
                    name: name.to_string(),
                    color: None,
                    kind: InkKind::Normal,
                    opacity: 0,
                })
                .to_vec(),
            ..ShownInks::default()
        }
    }

    fn region([left, top, right, bottom]: [u32; 4]) -> Region {
        Region {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }

    /// every pixel of a part by the rule itself, the sample at (x − dx, y − dy) of
    /// the whole raster; no pixel of a part reads a tile not held; with all held, the part is the
    /// cell within the region pictures are made in.
    #[test]
    fn a_part_is_the_raster_moved() {
        let plates = plates();
        let all = tiles(&plates);
        let within = region([10, 12, 590, 520]);
        let ways = [
            [[5, -3], [-4, 2]],
            // Past a cell: a tile not adjacent is read.
            [[-300, 270], [260, -1]],
        ];
        let (mut narrow, mut none) = (0, 0);
        for [one, two] in ways {
            let offsets = Offsets(vec![("Cyan".into(), one), ("Black".into(), two)]);
            for missing in [vec![], vec![(1, 0)], vec![(0, 1), (2, 2)], vec![(1, 1)]] {
                let find = |cell: (u32, u32)| {
                    let held = !missing.contains(&cell);
                    let mut tiles = all.iter();
                    tiles.find(|tile| held && (tile.key.column, tile.key.row) == cell)
                };
                let k = |cell| find(cell).map(|tile| tile.key.k);
                for tile in &all {
                    let cell = (tile.key.column, tile.key.row);
                    if missing.contains(&cell) {
                        continue;
                    }
                    let whole = meet(tile.region, within).unwrap();
                    let found = part(
                        tile.region,
                        within,
                        within,
                        &offsets,
                        &Field::page(RASTER),
                        &k,
                    );
                    let Some(part) = found else {
                        assert!(!missing.is_empty(), "{cell:?}: nothing missing, no part");
                        none += 1;
                        continue;
                    };
                    if missing.is_empty() {
                        assert_eq!(part.region, whole, "{cell:?}: all held");
                    }
                    narrow += usize::from(part.region != whole);
                    let moved = moved(
                        tile.key,
                        part.region,
                        &shown(),
                        &offsets,
                        (&Field::page(RASTER), None),
                        &find,
                    );
                    assert_eq!((moved.key, moved.region), (tile.key, part.region));
                    let mut least = u8::MAX;
                    let shifts = [one, two, [0, 0]];
                    for ((name, [dx, dy]), samples) in INKS.into_iter().zip(shifts).zip(&plates) {
                        let plate = moved.plate(name).expect("every shown ink");
                        let mut at = plate.samples.iter();
                        for y in part.region.y..part.region.y + part.region.height {
                            for x in part.region.x..part.region.x + part.region.width {
                                let from = (x as i32 - dx, y as i32 - dy);
                                let inside = (0..RASTER.0 as i32).contains(&from.0)
                                    && (0..RASTER.1 as i32).contains(&from.1);
                                let rule = if inside {
                                    let source =
                                        (from.0 as u32 / TILE_SIDE, from.1 as u32 / TILE_SIDE);
                                    let k = k(source);
                                    assert!(k.is_some(), "{cell:?} reads {source:?}, not held");
                                    least = least.min(k.unwrap_or(0));
                                    samples[(from.1 as u32 * RASTER.0 + from.0 as u32) as usize]
                                } else {
                                    0
                                };
                                assert_eq!(*at.next().unwrap(), rule, "{name} at ({x}, {y})");
                            }
                        }
                        assert_eq!(at.next(), None, "{name}: no sample past the part");
                    }
                    assert_eq!(part.k, least, "{cell:?}: the least k of what it reads");
                }
            }
        }
        assert!(
            narrow > 0 && none < 40,
            "{narrow} narrow, {none} without a part"
        );
    }


    #[test]
    fn a_part_keeps_the_image() {
        let held = |cell: (u32, u32)| {
            let here = matches!(cell, (1..=2, 2..=3) | (0, 3));
            here.then_some(1)
        };
        let offsets = Offsets(vec![("Cyan".into(), [6, 4])]);
        let within = region([0, 0, 1024, 1024]);
        let cell = tile_region(1, 3, (1024, 1024));
        let image = region([265, 521, 759, 1024]);
        let part = part(
            cell,
            within,
            image,
            &offsets,
            &Field::page((1024, 1024)),
            &held,
        )
        .unwrap();
        assert_eq!(part.region, region([262, 768, 512, 1024]));
    }

    /// A field of 1526 × 256 at 72 ppi repeating the frame x 256 to 768 left and right only, with
    /// an Overhang of 5 px: the copies stand 507 px apart, their step cells begin on the field at
    /// x 507 and 1014.
    fn lending() -> Field {
        let repeat = crate::field::Repeat {
            cut: None,
            frame: [256.0, 0.0, 768.0, 256.0],
            step: [507.0, 256.0],
            repeats: [true, false],
            faults: None,
            bottom: true,
        };
        Field::repeat((1024, 256), [1024.0, 256.0], &repeat, 72).unwrap()
    }



    #[test]
    fn a_part_waits_for_the_lenders() {
        let field = lending();
        assert_eq!((field.corner, field.raster), ([-251, 0], (1526, 256)));
        let within = field.whole();
        let of = |cell: (u32, u32), held: &dyn Fn((u32, u32)) -> Option<u8>| {
            let cell = tile_region(cell.0, cell.1, field.raster);
            part(cell, within, within, &Offsets::default(), &field, held)
                .unwrap()
                .region
        };
        // The own copy is the sheet's cells 1 and 2. The places 1014 to 1018 of the field lie in
        // the overlap at the step cell's start and read the left lender, the sheet's 763 to 767,
        // cell 2, as the own copy's 768 to 1013 do. They wait, and so may
        // the places within two pixels of them.
        let not_two = |cell: (u32, u32)| (cell != (2, 0)).then_some(1);
        let lent = of((3, 0), &not_two);
        let (left, right) = (lent.x, lent.x + lent.width);
        assert!(
            (1019..=1021).contains(&left) && right == 1024,
            "a lender: {lent:?}"
        );
        // The places 1014 on read the sheet's 256 on: cell 1. Within two pixels of them, 1012 and
        // 1013 wait.
        let not_one = |cell: (u32, u32)| (cell != (1, 0)).then_some(1);
        assert_eq!(of((3, 0), &not_one), region([768, 0, 1012, 256]), "near");
        let all = |_| Some(1);
        for cell in tile_cells(within, field.raster).unwrap() {
            let whole = tile_region(cell.0, cell.1, field.raster);
            assert_eq!(of(cell, &all), whole, "{cell:?}: all held");
        }
    }




    #[test]
    fn a_flat_tint_along_one_axis() {
        let tile = Tile {
            key: TileKey { k: 2, ..key(0, 0) },
            region: region([0, 0, 200, 200]),
            plates: vec![Plate::new("Cyan", None, vec![102; 200 * 200])],
            lines: None,
            ring: None,
            free: false,
        };
        let tiles = |cell: (u32, u32)| (cell == (0, 0)).then_some(&tile);
        let cyan = ["Cyan".to_string()];
        for (repeats, step) in [
            ([true, false], [95.0, 100.0]),
            ([false, true], [100.0, 95.0]),
        ] {
            let repeat = crate::field::Repeat {
                cut: None,
                frame: [50.0, 50.0, 150.0, 150.0],
                step,
                repeats,
                faults: None,
                bottom: true,
            };
            let field = Field::repeat((200, 200), [200.0, 200.0], &repeat, 72).unwrap();
            let read = printed([0, 0], field.raster, &cyan, (&field, None), &tiles);
            let width = field.raster.0 as usize;
            // the 5 px where two copies overlap read the sum.
            let axis = usize::from(repeats[1]);
            let field_at = |at: usize| [at % width, at / width][axis] as i64 + field.corner[axis];
            let overlap = |at: usize| {
                let u = field_at(at) as f64 + 0.5;
                (u - 50.0).rem_euclid(95.0) < 5.0
            };
            let wrong = read[0]
                .iter()
                .enumerate()
                .position(|(at, value)| *value != if overlap(at) { 204 } else { 102 });
            let wrong = wrong.map(|at| (at % width, at / width, read[0][at]));
            assert_eq!(wrong, None, "{repeats:?}: the first place not as summed");
        }
    }



    fn sheet_tiles(a: &dyn Fn(u32, u32) -> u8, t: &dyn Fn(u32, u32) -> u8) -> Vec<Tile> {
        let mut out = Vec::new();
        for (column, row) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let region = tile_region(column, row, (400, 300));
            let plate = |name: &str, of: &dyn Fn(u32, u32) -> u8| {
                let mut samples = Vec::new();
                for j in 0..region.height {
                    for i in 0..region.width {
                        samples.push(of(region.x + i, region.y + j));
                    }
                }
                Plate::new(name, None, samples)
            };
            out.push(Tile {
                key: TileKey {
                    k: 2,
                    ..key(column, row)
                },
                region,
                plates: vec![plate("A", a), plate("T", t)],
                lines: None,
                ring: None,
                free: false,
            });
        }
        out
    }


    fn summed(step: [f64; 2]) -> Field {
        let repeat = crate::field::Repeat {
            cut: None,
            frame: [50.0, 50.0, 250.0, 200.0],
            step,
            repeats: [true; 2],
            faults: None,
            bottom: true,
        };
        Field::repeat((400, 300), [400.0, 300.0], &repeat, 72).unwrap()
    }

    /// Where a field place's middle stands in its step cell of a frame from 50 by `step`.
    fn in_cell(field: &Field, axis: usize, at: u32, step: f64) -> f64 {
        let u = (i64::from(at) + field.corner[axis]) as f64 + 0.5;
        (u - 50.0).rem_euclid(step)
    }




    #[test]
    fn the_copies_add() {
        use std::cmp::Ordering;
        let names = ["A".to_string(), "T".to_string()];
        let printing = ["A".to_string()];
        let inside = |x: u32, y: u32| (50..250).contains(&x) && (50..200).contains(&y);
        let tiles = sheet_tiles(&|x, y| if inside(x, y) { 100 } else { 0 }, &|x, y| {
            if inside(x, y) { 60 } else { 0 }
        });
        let get = |cell: (u32, u32)| tiles.iter().find(|t| (t.key.column, t.key.row) == cell);
        let field = summed([180.0, 140.0]);
        let (width, height) = field.raster;
        let read = printed([0, 0], field.raster, &names, (&field, None), &get);
        for j in 0..height {
            for i in 0..width {
                let across = u32::from(in_cell(&field, 0, i, 180.0) < 20.0);
                let down = u32::from(in_cell(&field, 1, j, 140.0) < 10.0);
                let copies = (1 + across) * (1 + down);
                let at = (j * width + i) as usize;
                let expected = [100, 60].map(|one: u32| (one * copies).min(255) as u8);
                assert_eq!([read[0][at], read[1][at]], expected, "{i}, {j}");
            }
        }
        // The fit: the right 20 columns solid below row 120, the left ones above, row 120 split.
        let a = |x: u32, y: u32| {
            let (right, left) = ((230..250).contains(&x), (50..70).contains(&x));
            match (y.cmp(&120), right, left) {
                _ if !(50..200).contains(&y) => 0,
                (Ordering::Greater, true, _) | (Ordering::Less, _, true) => 255,
                (Ordering::Equal, true, _) => 100,
                (Ordering::Equal, _, true) => 155,
                _ => 0,
            }
        };
        let tiles = sheet_tiles(&a, &|_, _| 0);
        let get = |cell: (u32, u32)| tiles.iter().find(|t| (t.key.column, t.key.row) == cell);
        let field = summed([180.0, 150.0]);
        let (width, height) = field.raster;
        let read = printed([0, 0], field.raster, &names, (&field, None), &get);
        let marks = faults([0, 0], field.raster, &printing, (&field, None), &get);
        for j in 0..height {
            for i in (0..width).filter(|i| in_cell(&field, 0, *i, 180.0) < 20.0) {
                assert_eq!(
                    read[0][(j * width + i) as usize],
                    255,
                    "the fit at {i}, {j}"
                );
            }
        }
        assert!(marks.iter().all(|mark| *mark == 0), "the fit is no fault");
    }





    #[test]
    fn two_copies_drawing_deep_are_a_fault() {
        let strips = |x: u32| (50..70).contains(&x) || (230..250).contains(&x);
        let a = |x: u32, y: u32| {
            if strips(x) && (60..90).contains(&y) {
                255
            } else {
                0
            }
        };
        let t = |x: u32, y: u32| {
            if strips(x) && (50..200).contains(&y) {
                255
            } else {
                0
            }
        };
        let tiles = sheet_tiles(&a, &t);
        let get = |cell: (u32, u32)| tiles.iter().find(|t| (t.key.column, t.key.row) == cell);
        let field = summed([180.0, 140.0]);
        let (width, height) = field.raster;
        let printing = ["A".to_string()];
        let marks = faults([0, 0], field.raster, &printing, (&field, None), &get);
        let (even, odd) = (
            |x: u32, y: u32| if x.is_multiple_of(2) { a(x, y) } else { 0 },
            |x: u32, y: u32| if x % 2 == 1 { a(x, y) } else { 0 },
        );
        let split = sheet_tiles(&even, &odd);
        let get = |cell: (u32, u32)| split.iter().find(|t| (t.key.column, t.key.row) == cell);
        let both = ["A".to_string(), "T".to_string()];
        let by_both = faults([0, 0], field.raster, &both, (&field, None), &get);
        assert!(by_both == marks, "two inks draw what one does");
        let by_one = faults([0, 0], field.raster, &printing, (&field, None), &get);
        assert!(by_one.iter().all(|mark| *mark == 0), "every other column");
        let mut count = 0;
        for j in 0..height {
            for i in 0..width {
                let across = (2.5..=17.5).contains(&in_cell(&field, 0, i, 180.0));
                let down = (12.5..=37.5).contains(&in_cell(&field, 1, j, 140.0));
                let expected = if across && down { OVERLAP } else { 0 };
                assert_eq!(marks[(j * width + i) as usize], expected, "{i}, {j}");
                count += usize::from(expected != 0);
            }
        }
        assert!(count > 0, "some overlap");
    }

    /// The tiles of a sheet whose one ink "Cyan" is `inside(x)` where the pixel lies wholly inside
    /// `cut`, half that where the die line cuts it (its 4 × 4 subpixels' middles on both sides),
    /// 0 past it; k 2.
    fn die_tiles(
        cut: &Cut,
        place: CutPlace,
        sheet: (u32, u32),
        inside: &dyn Fn(u32) -> u8,
        fine: bool,
    ) -> Vec<Tile> {
        let whole = region([0, 0, sheet.0, sheet.1]);
        // The pixels the cut's box reaches and one more round them: past them every pixel is
        // outside, so the masks are made of them alone.
        let [l, t, r, b] = cut.bounds();
        let at = |v: f64, max: u32| (v.max(0.0) as u32).min(max);
        let near = region([
            at((l * place.per).floor() - 1.0, sheet.0),
            at((t * place.per + place.down).floor() - 1.0, sheet.1),
            at((r * place.per).ceil() + 1.0, sheet.0),
            at((b * place.per + place.down).ceil() + 1.0, sheet.1),
        ]);
        let fine_place = CutPlace {
            per: place.per * 4.0,
            down: place.down * 4.0,
        };
        let coarse = cut.mask(near, place);
        let scale = if fine { 4 } else { 0 };
        let mask = cut.mask(
            region([
                near.x * scale,
                near.y * scale,
                (near.x + near.width) * scale,
                (near.y + near.height) * scale,
            ]),
            fine_place,
        );
        let class = |x: u32, y: u32| {
            let Some(coarse) = coarse.class(i64::from(x), i64::from(y)) else {
                return Class::Outside;
            };
            // A pixel wholly inside has every subpixel inside.
            if !fine || coarse == Class::Inside {
                return coarse;
            }
            let sub = |dx: u32, dy: u32| mask.class(i64::from(4 * x + dx), i64::from(4 * y + dy));
            let inside = (0..16)
                .filter(|k| sub(k % 4, k / 4) != Some(Class::Outside))
                .count();
            match inside {
                0 => Class::Outside,
                16 => Class::Inside,
                _ => Class::Met,
            }
        };
        let cells = tile_cells(whole, sheet).unwrap();
        (cells.into_iter())
            .map(|(column, row)| {
                let at = tile_region(column, row, sheet);
                let mut samples = Vec::with_capacity((at.width * at.height) as usize);
                for y in at.y..at.y + at.height {
                    for x in at.x..at.x + at.width {
                        samples.push(match class(x, y) {
                            Class::Outside => 0,
                            Class::Inside => inside(x),
                            Class::Met => inside(x) / 2,
                        });
                    }
                }
                Tile {
                    key: TileKey {
                        k: 2,
                        ..key(column, row)
                    },
                    region: at,
                    plates: vec![Plate::new("Cyan", None, samples)],
                    lines: None,
                    ring: None,
                    free: false,
                }
            })
            .collect()
    }

    /// Page 1's die outline of `staggered_pdf()` in mm from the page's top left, and its window.
    const DIE: [[f64; 2]; 12] = [
        [12.0, 12.0],
        [31.9, 12.0],
        [31.9, 16.3],
        [52.1, 16.3],
        [52.1, 20.65],
        [72.0, 20.65],
        [72.0, 60.65],
        [52.1, 60.65],
        [52.1, 56.3],
        [31.9, 56.3],
        [31.9, 52.0],
        [12.0, 52.0],
    ];
    const WINDOW: [[f64; 2]; 4] = [[40.0, 26.0], [44.0, 26.0], [44.0, 30.0], [40.0, 30.0]];

    /// A ring in mm of page 1 in pixels at 72 ppi, its trim box mapped onto `frame` and scaled by
    /// `scale` about the frame's middle.
    fn scaled(ring: &[[f64; 2]], frame: [f64; 4], scale: f64) -> Vec<[f64; 2]> {
        let [l, t, r, b] = frame;
        let (mx, my) = ((l + r) / 2.0, (t + b) / 2.0);
        ring.iter()
            .map(|&[x, y]| {
                let (x, y) = (
                    l + (x - 12.0) / 60.0 * (r - l),
                    t + (y - 12.0) / 40.0 * (b - t),
                );
                [mx + (x - mx) * scale, my + (y - my) * scale]
            })
            .collect()
    }

    /// Page 1's die, without its window, as [`scaled`] places it.
    fn scaled_die(frame: [f64; 4], scale: f64) -> Cut {
        Cut::new(
            &[CutFace {
                outline: scaled(&DIE, frame, scale),
                holes: Vec::new(),
            }],
            &Cancel::new(),
        )
        .unwrap()
        .unwrap()
    }

    fn cut_repeat(frame: [f64; 4], cut: &Cut) -> crate::field::Repeat {
        crate::field::Repeat {
            frame,
            step: [frame[2] - frame[0], frame[3] - frame[1]],
            repeats: [true; 2],
            cut: Some(std::sync::Arc::new(cut.clone())),
            faults: None,
            bottom: true,
        }
    }




    #[test]
    fn the_die_decides_each_place() {
        let (sheet, page) = ((400, 300), [400.0, 300.0]);
        let place = CutPlace {
            per: 1.0,
            down: 0.0,
        };
        let inside = |x: u32| (x % 200 + 20) as u8;
        let cyan = ["Cyan".to_string()];
        let mut state: u64 = 0x42_0001;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        for index in 0..10 {
            let whole = index % 2 == 0;
            let (mut width, mut height) = (60.0 + next() * 60.0, 50.0 + next() * 40.0);
            if whole {
                (width, height) = (width.round(), height.round());
            }
            let left = 0.3 * width + 2.0 + next() * (400.0 - 1.6 * width - 4.0);
            let top = 0.3 * height + 2.0 + next() * (300.0 - 1.6 * height - 4.0);
            let frame = [left, top, left + width, top + height];
            for scale in [1.0, 0.9] {
                let cut = scaled_die(frame, scale);
                let held = tiles_by_cell(die_tiles(&cut, place, sheet, &inside, true));
                let tiles = |cell: (u32, u32)| held.get(&cell);
                let field = Field::repeat(sheet, page, &cut_repeat(frame, &cut), 72).unwrap();
                let read = printed([0, 0], field.raster, &cyan, (&field, Some(&cut)), &tiles);
                let mask = cut.mask(region([0, 0, sheet.0, sheet.1]), place);
                let (w, h) = (field.raster.0 as i64, field.raster.1 as i64);
                // Each place's home on an axis in the copy before, its own and the one after.
                let homes = |count: i64, corner: i64, low: f64, length: f64| {
                    let home = |at: i64, d: f64| {
                        let u = (at + corner) as f64 + 0.5;
                        let m = ((u - low) / length).floor();
                        (u - (m + d) * length).floor() as i64
                    };
                    (0..count)
                        .map(|at| [home(at, -1.0), home(at, 0.0), home(at, 1.0)])
                        .collect::<Vec<_>>()
                };
                let columns = homes(w, field.corner[0], left, width);
                let rows = homes(h, field.corner[1], top, height);
                let d = |side: Option<usize>| side.map_or(1, |s| if s == 0 { 0 } else { 2 });
                for j in 0..h {
                    for i in 0..w {
                        let v = read[0][(j * w + i) as usize];
                        let holder = ALL_SIDES.iter().find_map(|by| {
                            let x = columns[i as usize][d(by[0])];
                            let y = rows[j as usize][d(by[1])];
                            let held = mask.class(x, y).is_some_and(|c| c != Class::Outside);
                            held.then_some((x, y))
                        });
                        // Made only for a message: formatting it at every place is most of the
                        // test's time in a debug build.
                        let at =
                            || format!("frame {index} {frame:?} scale {scale}: place ({i}, {j})");
                        let Some((x, y)) = holder else {
                            assert_eq!(v, 0, "{}: held by no copy", at());
                            continue;
                        };
                        let own = mask.class(x, y) == Some(Class::Inside) && inside(x as u32) == v;
                        let near = own
                            || (x - 2..=x + 2).any(|x2| {
                                (y - 2..=y + 2).any(|y2| mask.class(x2, y2) == Some(Class::Inside))
                                    && inside(x2 as u32) == v
                            });
                        assert!(
                            near,
                            "{}: {v} is no value within two of its home ({x}, {y})",
                            at()
                        );
                    }
                }
                if whole && scale == 1.0 {
                    assert!(
                        read[0].iter().all(|v| *v >= 20),
                        "frame {index}: the copies tile"
                    );
                }
            }
        }
    }

    /// Whether a ring holds a point, by the crossings right of it: an edge counts where the point's
    /// y lies in its half-open span, so a point on a left or top edge is inside.
    fn holds(ring: &[[f64; 2]], [x, y]: [f64; 2]) -> bool {
        let mut inside = false;
        for (k, a) in ring.iter().enumerate() {
            let b = ring[(k + 1) % ring.len()];
            if (a[1] > y) != (b[1] > y) && a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) > x {
                inside = !inside;
            }
        }
        inside
    }





    #[test]
    fn the_outlines_decide_the_faults() {
        let (sheet, page) = ((400, 300), [400.0, 300.0]);
        let frame = [100.0, 80.0, 220.0, 160.0];
        let cases = [
            // (scale, step, repeats, what it shows)
            (1.0, [120.0, 80.0], [true; 2], "the step tiles"),
            (0.9, [120.0, 80.0], [true; 2], "a gap"),
            (1.0, [120.0, 75.0], [true; 2], "an overlap"),
            (0.9, [120.0, 80.0], [false, true], "one column"),
        ];
        let window = |frame, scale| scaled(&WINDOW, frame, scale);
        for (scale, step, repeats, case) in cases {
            let outline = scaled(&DIE, frame, scale);
            let cut = Cut::new(
                &[CutFace {
                    outline: outline.clone(),
                    holes: vec![window(frame, scale)],
                }],
                &Cancel::new(),
            )
            .unwrap()
            .unwrap();
            let repeat = crate::field::Repeat {
                step,
                repeats,
                ..cut_repeat(frame, &cut)
            };
            let field = Field::repeat(sheet, page, &repeat, 72).unwrap();
            let (w, h) = field.raster;
            let marks = faults([0, 0], field.raster, &[], (&field, Some(&cut)), &|_| None);
            let [left, _, right, _] = cut.bounds();
            // A place's home on an axis in the copy before, its own and the one after.
            let homes = |at: u32, axis: usize| {
                let u = (i64::from(at) + field.corner[axis]) as f64 + 0.5;
                if !repeats[axis] {
                    return vec![u];
                }
                let m = ((u - frame[axis]) / step[axis]).floor();
                let home = |d: f64| (u - (m + d) * step[axis]).floor() + 0.5;
                vec![home(-1.0), home(0.0), home(1.0)]
            };
            let (mut gaps, mut overlaps, mut past) = (0, 0, 0);
            for j in 0..h {
                let rows = homes(j, 1);
                for i in 0..w {
                    let columns = homes(i, 0);
                    let held = (columns.iter())
                        .flat_map(|x| rows.iter().map(move |y| [*x, *y]))
                        .filter(|at| holds(&outline, *at))
                        .count();
                    let x = (i64::from(i) + field.corner[0]) as f64 + 0.5;
                    let beyond = !repeats[0] && (x < left || x >= right);
                    let expected = match held {
                        0 if beyond => 0,
                        0 => GAP,
                        1 => 0,
                        _ => OVERLAP,
                    };
                    let byte = marks[(j * w + i) as usize];
                    assert_eq!(byte, expected, "{case}: place ({i}, {j}), {held} holders");
                    gaps += usize::from(byte == GAP);
                    overlaps += usize::from(byte == OVERLAP);
                    past += usize::from(beyond && held == 0);
                }
            }
            match case {
                "the step tiles" => assert_eq!((gaps, overlaps), (0, 0), "{case}"),
                "a gap" => assert!(gaps > 0 && overlaps == 0, "{case}: {gaps}, {overlaps}"),
                "an overlap" => assert!(overlaps > 0 && gaps == 0, "{case}: {gaps}, {overlaps}"),
                _ => assert!(
                    gaps > 0 && past > 0,
                    "{case}: {gaps} gaps, {past} past the box"
                ),
            }
            // The window's middle, in the own copy, is held by its outline alone.
            let [wx0, wy0, wx1, wy1] = {
                let ring = window(frame, scale);
                [ring[0][0], ring[0][1], ring[2][0], ring[2][1]]
            };
            let middle = [(wx0 + wx1) / 2.0, (wy0 + wy1) / 2.0];
            let at = middle.map(|v| v.floor() as i64);
            let (i, j) = (at[0] - field.corner[0], at[1] - field.corner[1]);
            assert_ne!(
                marks[(j * i64::from(w) + i) as usize],
                GAP,
                "{case}: the window"
            );
        }
    }

    /// Tiles by their cell, a row of cells after another.
    struct Cells {
        columns: u32,
        tiles: Vec<Option<Tile>>,
    }

    impl Cells {
        fn get(&self, &(column, row): &(u32, u32)) -> Option<&Tile> {
            let at = (row * self.columns + column) as usize;
            let tile = (column < self.columns).then(|| self.tiles.get(at));
            tile.flatten().and_then(Option::as_ref)
        }
    }

    fn tiles_by_cell(tiles: Vec<Tile>) -> Cells {
        let columns = tiles.iter().map(|t| t.key.column + 1).max().unwrap_or(0);
        let rows = tiles.iter().map(|t| t.key.row + 1).max().unwrap_or(0);
        let mut cells = Cells {
            columns,
            tiles: std::iter::repeat_with(|| None)
                .take((columns * rows) as usize)
                .collect(),
        };
        for tile in tiles {
            let at = (tile.key.row * columns + tile.key.column) as usize;
            cells.tiles[at] = Some(tile);
        }
        cells
    }




    #[test]
    fn a_step_on_a_middle_leaves_no_row_unheld() {
        let (sheet, page) = ((400, 600), [400.0, 600.0]);
        let place = CutPlace {
            per: 1.0,
            down: 0.0,
        };
        let frame = [100.0, 50.0, 300.0, 250.0];
        let (top, bottom) = (60.5 + 1e-9, 260.5 - 1e-9);
        let cut = Cut::new(
            &[CutFace {
                outline: vec![[100.0, top], [300.0, top], [300.0, bottom], [100.0, bottom]],
                holes: Vec::new(),
            }],
            &Cancel::new(),
        )
        .unwrap()
        .unwrap();
        let held = tiles_by_cell(die_tiles(&cut, place, sheet, &|_| 200, false));
        let tiles = |cell: (u32, u32)| held.get(&cell);
        let field = Field::repeat(sheet, page, &cut_repeat(frame, &cut), 72).unwrap();
        let row = 60 - field.corner[1];
        let width = field.raster.0;
        let cyan = ["Cyan".to_string()];
        let read = printed([0, row], (width, 1), &cyan, (&field, Some(&cut)), &tiles);
        let unheld = read[0].iter().position(|v| *v == 0);
        assert_eq!(unheld, None, "the first place of row {row} held by no copy");
    }





    #[test]
    fn the_cut_reaches_a_whole_side() {
        let (sheet, page) = ((1024, 1024), [1024.0, 1024.0]);
        let place = CutPlace {
            per: 1.0,
            down: 0.0,
        };
        let frame = [256.0, 384.0, 512.0, 640.0];
        let cyan = ["Cyan".to_string()];
        for step in [0.3, 0.7, 1.0, 1.2] {
            let down = step * 256.0;
            let cut = Cut::new(
                &[CutFace {
                    outline: vec![
                        [256.0, 384.0],
                        [384.0, 384.0],
                        [384.0, 384.0 + down],
                        [512.0, 384.0 + down],
                        [512.0, 640.0 + down],
                        [384.0, 640.0 + down],
                        [384.0, 640.0],
                        [256.0, 640.0],
                    ],
                    holes: Vec::new(),
                }],
                &Cancel::new(),
            )
            .unwrap()
            .unwrap();
            let all = tiles_by_cell(die_tiles(&cut, place, sheet, &|_| 200, false));
            let field = Field::repeat(sheet, page, &cut_repeat(frame, &cut), 72).unwrap();
            // The own copy in the middle of the field, in blocks of 128.
            let own = [256 - field.corner[0], 384 - field.corner[1]];
            for (bx, by) in [(0, 0), (128, 0), (0, 128), (128, 128)] {
                let rect = region([
                    (own[0] + bx) as u32,
                    (own[1] + by) as u32,
                    (own[0] + bx + 128) as u32,
                    (own[1] + by + 128) as u32,
                ]);
                let at = [i64::from(rect.x), i64::from(rect.y)];
                let cells = printed_cells(at, (128, 128), &field);
                for gone in std::iter::once(None).chain(cells.iter().copied().map(Some)) {
                    let kept = |cell: &(u32, u32)| cells.contains(cell) && Some(*cell) != gone;
                    let held = |cell: (u32, u32)| kept(&cell).then_some(2u8);
                    let Some(part) = part(
                        rect,
                        field.whole(),
                        rect,
                        &Offsets::default(),
                        &field,
                        &held,
                    ) else {
                        continue;
                    };
                    if gone.is_none() {
                        assert_eq!(part.region, rect, "step {step}: all is held");
                    }
                    let missed = std::cell::RefCell::new(Vec::new());
                    let tiles = |cell: (u32, u32)| {
                        if !kept(&cell) {
                            missed.borrow_mut().push(cell);
                        }
                        all.get(&cell).filter(|_| kept(&cell))
                    };
                    let p = part.region;
                    let at = [i64::from(p.x), i64::from(p.y)];
                    printed(at, (p.width, p.height), &cyan, (&field, Some(&cut)), &tiles);
                    assert_eq!(
                        missed.take(),
                        Vec::new(),
                        "step {step}, block {bx} {by}, {gone:?} gone"
                    );
                }
            }
            // The right half of the own copy, by its rows from the frame's top.
            let at = [own[0] + 128, own[1]];
            let read = printed(at, (128, 256), &cyan, (&field, Some(&cut)), &|cell| {
                all.get(&cell)
            });
            for row in 0..256usize {
                let v = read[0][row * 128 + 64];
                let cut_off = step > 1.0 && (row as f64) < (step - 1.0) * 256.0 - 1.0;
                let held = step <= 1.0 || (row as f64) > (step - 1.0) * 256.0 + 1.0;
                if cut_off {
                    assert_eq!(v, 0, "step {step}: row {row} lies past a whole side");
                } else if held {
                    assert_eq!(v, 200, "step {step}: row {row} reads its value");
                }
            }
        }
    }
}
