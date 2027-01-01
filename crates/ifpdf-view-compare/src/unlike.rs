//! The pixels that differ, for the marks over a page: those that the cells count, and the print that a file has
//! outside the other.

use std::ops::Range;
use std::sync::Arc;

use crate::plan::{CELL, Core, Plan, ZONE, ZoneFound};
use crate::sheet::{Fault, Side};

/// Cells across a zone.
const ACROSS: usize = (ZONE / CELL) as usize;

/// The pixels of a zone that differ, as its job finds them: one pair at a time.
pub(crate) struct Marks {
    corner: [i64; 2],
    /// For each file a word a cell, a bit a pixel, row by row.
    sides: [Box<[u64; ACROSS * ACROSS]>; 2],
    layers: Vec<Layer>,
}

/// The pixels of a zone where one file alone has the ink of a pair, or some of them.
#[derive(Debug)]
struct Layer {
    pair: u16,
    side: Side,
    /// They lie on what both pages have, else on the page of `side` alone.
    common: bool,
    /// By row of cells, a bit a cell: with any pixel in it, and with all.
    some: [u32; ACROSS],
    full: [u32; ACROSS],
    /// Where the words of each row of cells begin.
    starts: [u16; ACROSS],
    /// The words of the cells neither empty nor full, in their order.
    mixed: Box<[u64]>,
}

impl Marks {
    pub fn new([x, y, ..]: [i64; 4]) -> Self {
        Self {
            corner: [x, y],
            sides: [0; 2].map(|_| Box::new([0; ACROSS * ACROSS])),
            layers: Vec::new(),
        }
    }

    /// Adds a pixel of the frame where `side` alone has ink, or more of it.
    pub fn add(&mut self, side: Side, [x, y]: [i64; 2]) {
        let [one, other] = &mut self.sides;
        let cells = match side {
            Side::First => one,
            Side::Second => other,
        };
        let (x, y) = (x - self.corner[0], y - self.corner[1]);
        if let Some(cell) = cells.get_mut((y / CELL) as usize * ACROSS + (x / CELL) as usize) {
            *cell |= 1 << (y % CELL * CELL + x % CELL);
        }
    }

    /// Packs what was added as the pixels of a pair, and begins anew.
    pub fn close(&mut self, pair: u16, common: bool) {
        for (side, cells) in [Side::First, Side::Second].into_iter().zip(&mut self.sides) {
            if cells.iter().all(|&cell| cell == 0) {
                continue;
            }
            self.layers.push(Layer::pack(pair, side, common, cells));
            cells.fill(0);
        }
    }
}

impl Layer {
    fn pack(pair: u16, side: Side, common: bool, cells: &[u64; ACROSS * ACROSS]) -> Self {
        let [mut some, mut full] = [[0; ACROSS]; 2];
        let mut starts = [0; ACROSS];
        let mut mixed = Vec::new();
        let rows = some.iter_mut().zip(&mut full).zip(&mut starts);
        for (((some, full), start), row) in rows.zip(cells.as_chunks::<ACROSS>().0) {
            *start = mixed.len() as u16;
            for (n, &cell) in row.iter().enumerate() {
                *some |= u32::from(cell != 0) << n;
                *full |= u32::from(cell == u64::MAX) << n;
                if cell != 0 && cell != u64::MAX {
                    mixed.push(cell);
                }
            }
        }
        Self {
            pair,
            side,
            common,
            some,
            full,
            starts,
            mixed: mixed.into(),
        }
    }

    /// The cells with a pixel in it, in the columns and rows named: the column, the row, the word.
    fn cells(
        &self,
        columns: Range<usize>,
        rows: Range<usize>,
    ) -> impl Iterator<Item = (usize, usize, u64)> {
        let lines = self.some.iter().zip(&self.full).zip(&self.starts);
        let lines = lines.enumerate().take(rows.end).skip(rows.start);
        lines.flat_map(move |(row, ((&some, &full), &start))| {
            let words = self.mixed.get(usize::from(start)..).unwrap_or_default();
            let there = columns.clone().filter(move |n| some >> n & 1 == 1);
            there.map(move |n| {
                let before = (some & !full & ((1 << n) - 1)).count_ones() as usize;
                let word = match full >> n & 1 {
                    1 => u64::MAX,
                    _ => words.get(before).copied().unwrap_or(0),
                };
                (n, row, word)
            })
        })
    }

    fn shown(&self, shown: &[bool]) -> bool {
        shown.get(usize::from(self.pair)) == Some(&true)
    }

    /// Of several marks in a pixel the greatest one wins: the later pair, and in it the second file.
    fn rank(&self) -> u32 {
        2 * u32::from(self.pair) + 1 + u32::from(self.side == Side::Second)
    }
}

/// The pixels of a zone that differ, by [`ZoneJob::run_unlike`](crate::ZoneJob::run_unlike).
#[derive(Debug)]
pub struct ZoneUnlike {
    core: Arc<Core>,
    zone: usize,
    layers: Box<[Layer]>,
    failed: Option<Fault>,
}

impl ZoneUnlike {
    /// The pixels of what a zone gave.
    pub(crate) fn new(found: &ZoneFound, marks: Option<Marks>) -> Self {
        Self {
            core: Arc::clone(&found.core),
            zone: found.zone,
            layers: marks.map(|marks| marks.layers.into()).unwrap_or_default(),
            failed: found.failed,
        }
    }
}

fn bytes(layers: &[Layer]) -> u64 {
    let words: usize = layers.iter().map(|layer| layer.mixed.len()).sum();
    (size_of_val(layers) + words * size_of::<u64>()) as u64
}

/// Of two pages as placed, by pair of inks: the pixels with ink in the one alone, or with more of it. By color all that
/// differ on both pages count as the second file's.
#[derive(Debug)]
pub struct Unlike {
    core: Arc<Core>,
    zones: Vec<Option<Box<[Layer]>>>,
    missing: usize,
    bound: u64,
    held: u64,
}

impl Unlike {
    /// Nothing put yet, `bytes` at most.
    pub fn new(plan: &Plan, bytes: u64) -> Unlike {
        let count = plan.zones();
        Self {
            core: Arc::clone(&plan.core),
            zones: std::iter::repeat_with(|| None).take(count).collect(),
            missing: count,
            bound: bytes,
            held: (count * size_of::<Option<Box<[Layer]>>>()) as u64,
        }
    }

    /// Adds a zone; over the bound, of another plan or not compared whole it is refused, and then nothing is put.
    pub fn put(&mut self, zone: ZoneUnlike) -> Result<(), Fault> {
        if !Arc::ptr_eq(&self.core, &zone.core) {
            return Err(Fault::Stale);
        }
        if let Some(fault) = zone.failed {
            return Err(fault);
        }
        let place = self.zones.get_mut(zone.zone).ok_or(Fault::Stale)?;
        let before = place.as_deref().map_or(0, bytes);
        let held = self.held - before + bytes(&zone.layers);
        if held > self.bound {
            return Err(Fault::TooLarge);
        }
        self.held = held;
        self.missing -= usize::from(place.is_none());
        *place = Some(zone.layers);
        Ok(())
    }

    /// Whether every zone is put.
    pub fn whole(&self) -> bool {
        self.missing == 0
    }

    /// The bytes it takes.
    pub fn held(&self) -> u64 {
        self.held
    }

    /// Whether a shown pair differs, on the sheet of `on` or anywhere.
    pub fn any(&self, on: Option<Side>, shown: &[bool]) -> bool {
        let mut layers = self.zones.iter().flatten().flatten();
        layers.any(|layer| {
            layer.shown(shown) && (layer.common || on.is_none_or(|side| side == layer.side))
        })
    }

    /// Whether a shown pair differs off the sheet of `side`: where the other page alone lies.
    pub fn beyond(&self, side: Side, shown: &[bool]) -> bool {
        let mut layers = self.zones.iter().flatten().flatten();
        layers.any(|layer| layer.shown(shown) && !layer.common && layer.side != side)
    }

    /// A byte a pixel of `region` (left, top, right, bottom) of that page's raster at `ppi`: 0, 1 only in the first, 2
    /// only in the second. A pixel takes all those of the comparison it touches, and the marks reach `grow` pixels
    /// further.
    pub fn mask(
        &self,
        side: Side,
        region: [u32; 4],
        ppi: u32,
        shown: &[bool],
        grow: u32,
    ) -> Vec<u8> {
        let [left, top, right, bottom] = region.map(i64::from);
        if left >= right || top >= bottom {
            return Vec::new();
        }
        let by = i64::from(grow);
        // What lies beside the region reaches into it.
        let around = [
            (left - by).max(0),
            (top - by).max(0),
            right + by,
            bottom + by,
        ];
        let ranks = self.ranks(side, around, ppi, shown);
        let wide = (around[2] - around[0]) as usize;
        let reach = grow as usize;
        // The greatest rank within `grow` pixels: along the rows, then along the columns.
        let start = (left - around[0]) as usize;
        let columns = start..start + (right - left) as usize;
        let mut rows: Vec<u32> = Vec::with_capacity(ranks.len());
        for row in ranks.chunks_exact(wide) {
            rows.extend(columns.clone().map(|x| {
                let near = row.get(x.saturating_sub(reach)..(x + reach + 1).min(wide));
                near.unwrap_or_default().iter().copied().max().unwrap_or(0)
            }));
        }
        let start = (top - around[1]) as usize;
        let mut mask = Vec::with_capacity(columns.len() * (bottom - top) as usize);
        let mut line = vec![0; columns.len()];
        for y in start..start + (bottom - top) as usize {
            line.fill(0);
            let near = rows.chunks_exact(columns.len()).take(y + reach + 1);
            for row in near.skip(y.saturating_sub(reach)) {
                let both = line.iter_mut().zip(row);
                both.for_each(|(most, &rank): (&mut u32, _)| *most = rank.max(*most));
            }
            mask.extend(line.iter().map(|&rank| match rank {
                0 => 0,
                rank => 2 - (rank % 2) as u8,
            }));
        }
        mask
    }

    /// The greatest rank of the marks in each pixel of a window of a page's raster at `ppi`.
    fn ranks(&self, side: Side, window: [i64; 4], ppi: u32, shown: &[bool]) -> Vec<u32> {
        let core = &*self.core;
        let sheet = core.sheet(side);
        let turned = side == Side::Second && core.placement.turn.quarter();
        let scale = Scale {
            own: i64::from(sheet.ppi),
            asked: i64::from(ppi.max(1)),
        };
        let [left, top, right, bottom] = window;
        let (wide, high) = (sheet.raster.0.into(), sheet.raster.1.into());
        let (x, y) = (
            scale.touched(left..right, wide),
            scale.touched(top..bottom, high),
        );
        // The pixels of the comparison under the window, and for each column and row of them in the frame the pixels
        // of the window it touches along its side.
        let frame = core.in_frame(side, [x.start, y.start, x.end, y.end]);
        let along_x = |x: i64| scale.touching(x, wide, left..right);
        let along_y = |y: i64| scale.touching(y, high, top..bottom);
        let along = |across: bool, x: i64, y: i64| {
            let [x, y, ..] = core.in_own(side, [x, y, x + 1, y + 1]);
            if across != turned {
                along_x(x)
            } else {
                along_y(y)
            }
        };
        let columns: Vec<_> = (frame[0]..frame[2])
            .map(|x| along(true, x, frame[1]))
            .collect();
        let rows: Vec<_> = (frame[1]..frame[3])
            .map(|y| along(false, frame[0], y))
            .collect();

        let width = (right - left) as usize;
        let mut ranks = vec![0; width * (bottom - top) as usize];
        let mut paint = |x: Range<usize>, y: Range<usize>, rank: u32| {
            let (x, y) = if turned { (y, x) } else { (x, y) };
            for row in ranks.chunks_exact_mut(width).take(y.end).skip(y.start) {
                let row = row.get_mut(x.clone()).unwrap_or_default();
                row.iter_mut().for_each(|most| *most = rank.max(*most));
            }
        };
        for zone in core.zones_under(frame) {
            let layers = self.zones.get(zone).and_then(Option::as_deref);
            let [x0, y0, ..] = core.zone(zone);
            // Of the zone the cells in the frame's rectangle.
            let cells = |from: i64, to: i64| {
                let at = |v: i64| v.clamp(0, ZONE) as usize;
                at(from) / CELL as usize..at(to).div_ceil(CELL as usize)
            };
            let (across, down) = (
                cells(frame[0] - x0, frame[2] - x0),
                cells(frame[1] - y0, frame[3] - y0),
            );
            let there = layers.unwrap_or_default().iter();
            for layer in there.filter(|layer| layer.shown(shown)) {
                let rank = layer.rank();
                for (column, row, word) in layer.cells(across.clone(), down.clone()) {
                    let corner = |zone: i64, n: usize, first: i64| zone + n as i64 * CELL - first;
                    let (x, y) = (corner(x0, column, frame[0]), corner(y0, row, frame[1]));
                    let side = |at: i64, lines: &[Range<usize>]| {
                        let from = at.max(0) as usize;
                        joined(lines.get(from..((at + CELL) as usize).min(lines.len())))
                    };
                    let (all_x, all_y) = (side(x, &columns), side(y, &rows));
                    let cut = x < 0
                        || y < 0
                        || x + CELL > columns.len() as i64
                        || y + CELL > rows.len() as i64;
                    // A cell full, or in one pixel of the window as a whole.
                    if word == u64::MAX || !cut && all_x.len() == 1 && all_y.len() == 1 {
                        paint(all_x, all_y, rank);
                        continue;
                    }
                    let mut left = word;
                    while left != 0 {
                        let bit = i64::from(left.trailing_zeros());
                        left &= left - 1;
                        let line = |at: i64, lines: &[Range<usize>]| {
                            usize::try_from(at).ok().and_then(|n| lines.get(n).cloned())
                        };
                        let pixel = (line(x + bit % CELL, &columns), line(y + bit / CELL, &rows));
                        if let (Some(x), Some(y)) = pixel {
                            paint(x, y, rank);
                        }
                    }
                }
            }
        }
        ranks
    }
}

/// What ranges that follow each other, one way or the other, cover together.
fn joined(ranges: Option<&[Range<usize>]>) -> Range<usize> {
    let whole = ranges.unwrap_or_default().iter().cloned();
    whole
        .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
        .unwrap_or(0..0)
}

/// Pixels of the comparison and those of the same page at the ppi asked for, along one side.
struct Scale {
    own: i64,
    asked: i64,
}

impl Scale {
    /// The pixels of the comparison that those `of` touch, clamped to the `length` of the page.
    fn touched(&self, of: Range<i64>, length: i64) -> Range<i64> {
        let last = length - 1;
        let first = (of.start * self.own / self.asked).min(last);
        let end = -(-of.end * self.own).div_euclid(self.asked);
        first..end.clamp(first + 1, length)
    }

    /// The pixels of `window`, from its start, that touch the pixel `at` of the comparison; the page's last one has all
    /// that lie beyond it.
    fn touching(&self, at: i64, length: i64, window: Range<i64>) -> Range<usize> {
        let first = at * self.asked / self.own;
        let end = if at + 1 == length {
            window.end
        } else {
            -(-(at + 1) * self.asked).div_euclid(self.own)
        };
        let from = |v: i64| (v.clamp(window.start, window.end) - window.start) as usize;
        from(first)..from(end)
    }
}
