//! The pixels that differ, for the marks over a page: those that the cells count, and the print that a file has
//! outside the other.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use crate::plan::{CELL, Core, Plan, ZONE, ZoneFound};
use crate::sheet::{Fault, Side};

/// Cells across a zone.
const ACROSS: usize = (ZONE / CELL) as usize;
/// The pixels of a cell, each a bit of its word.
const PIXELS: usize = (CELL * CELL) as usize;
/// The bits of a difference of two samples as it is kept: one of 16 steps.
const STEP: usize = 4;
/// The bits that hold the sum of a difference of every pair, each under 32 and the pairs under 65536.
const SUM: usize = 21;

/// The pixels of a zone that differ, as its job finds them: one pair at a time.
pub(crate) struct Marks {
    corner: [i64; 2],
    /// For each file a word a cell, a bit a pixel, row by row.
    sides: [Box<[u64; ACROSS * ACROSS]>; 2],
    layers: Vec<Layer>,
    /// The differences of the pair being added, in steps, cell by cell; empty before its first one.
    steps: Vec<u8>,
    /// Those of the pairs closed that differ on what both pages have.
    closed: Vec<(u16, Vec<u8>)>,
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
            steps: Vec::new(),
            closed: Vec::new(),
        }
    }

    /// Adds a pixel of the frame where both pages lie and `side` has more ink, by `more`.
    pub fn add_common(&mut self, side: Side, [x, y]: [i64; 2], more: u8) {
        self.add(side, [x, y]);
        if self.steps.is_empty() {
            self.steps.resize(ACROSS * ACROSS * PIXELS, 0);
        }
        let (x, y) = (x - self.corner[0], y - self.corner[1]);
        let cell = (y / CELL) as usize * ACROSS + (x / CELL) as usize;
        let pixel = (y % CELL * CELL + x % CELL) as usize;
        if let Some(step) = self.steps.get_mut(cell * PIXELS + pixel) {
            *step = more >> (8 - STEP);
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
        if !self.steps.is_empty() {
            self.closed.push((pair, std::mem::take(&mut self.steps)));
        }
    }

    /// The pixels where the pairs disagree about the file.
    fn disputes(&self) -> Option<Disputes> {
        let (mut cells, mut steps) = (Vec::new(), Vec::new());
        for at in 0..ACROSS * ACROSS {
            let mut sides = [0; 2];
            for layer in self.layers.iter().filter(|layer| layer.common) {
                sides[layer.side as usize] |= layer.word(at);
            }
            let pixels = sides[0] & sides[1];
            if pixels == 0 {
                continue;
            }
            cells.push(Dispute {
                at: at as u16,
                start: steps.len() as u32,
                pixels,
            });
            let mut packed = Packer::new(&mut steps);
            for layer in Disputes::there(&self.layers, at) {
                let of = self.closed.iter().find(|(pair, _)| *pair == layer.pair);
                let of = of.and_then(|(_, steps)| steps.get(at * PIXELS..(at + 1) * PIXELS));
                let rows = of.unwrap_or_default().as_chunks().0;
                for bit in 0..STEP {
                    let plane = rows.iter().rev();
                    let plane = plane.fold(0, |plane, row| plane << CELL | gathered(row, bit));
                    // Where the other file has more of the pair, the step is not this layer's.
                    let plane = squeezed(plane & layer.word(at), pixels);
                    packed.push(plane, pixels.count_ones());
                }
            }
        }
        (!cells.is_empty()).then(|| Disputes {
            cells: cells.into(),
            steps: steps.into(),
        })
    }
}

/// The places of the bits of a word that are set.
fn bits(mut word: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        let at = (word != 0).then(|| word.trailing_zeros() as usize)?;
        word &= word - 1;
        Some(at)
    })
}

/// The bit `bit` of each of eight bytes, side by side.
fn gathered(row: &[u8; 8], bit: usize) -> u64 {
    let ones = u64::from_le_bytes(*row) >> bit & 0x0101_0101_0101_0101;
    // The product has the one of the byte n in its bit 56 + n.
    ones.wrapping_mul(0x0102_0408_1020_4080) >> 56
}

/// Numbers of up to 64 bits, one behind the other.
struct Packer<'a> {
    words: &'a mut Vec<u64>,
    /// The bits free in the last word.
    free: u32,
}

impl<'a> Packer<'a> {
    /// Behind the words there are.
    fn new(words: &'a mut Vec<u64>) -> Self {
        Self { words, free: 0 }
    }

    /// Adds the lowest `count` bits of `number`, 1 to 64; those above them are 0.
    fn push(&mut self, number: u64, count: u32) {
        if let Some(last) = self.words.last_mut().filter(|_| self.free > 0) {
            *last |= number << (u64::BITS - self.free);
        }
        if count > self.free {
            self.words.push(number.checked_shr(self.free).unwrap_or(0));
            self.free += u64::BITS;
        }
        self.free -= count;
    }
}

/// The differences of the pixels of a zone where the pairs disagree about the file, in 16 steps.
#[derive(Debug)]
struct Disputes {
    cells: Box<[Dispute]>,
    /// Each cell from a word of its own; in it the layers of [`there`](Self::there) one after the other; of a layer
    /// the lowest bit of the step of every pixel in dispute, then the next bit of each.
    steps: Box<[u64]>,
}

/// A cell with pixels where the pairs disagree.
#[derive(Debug)]
struct Dispute {
    at: u16,
    /// Where its words begin.
    start: u32,
    pixels: u64,
}

impl Disputes {
    /// The layers with pixels in a cell that both pages have: those with steps in it.
    fn there(layers: &[Layer], at: usize) -> impl Iterator<Item = &Layer> {
        let layers = layers.iter().filter(|layer| layer.common);
        layers.filter(move |layer| layer.word(at) != 0)
    }

    fn bytes(&self) -> u64 {
        // With its place in the map of `Unlike`.
        let own = size_of::<(usize, Self)>();
        (own + size_of_val(&*self.cells) + size_of_val(&*self.steps)) as u64
    }

    /// The pixels in dispute of a cell that are the first file's: it has more of the shown ink with the greatest
    /// difference, or of the inks together where the greatest ones are equal. It is told for all of them at once, the
    /// numbers lying across the words, a bit of each in a word. Of a pixel without both files in a shown pair the
    /// answer says nothing.
    fn of_first(&self, cell: &Dispute, layers: &[Layer], shown: &[bool]) -> u64 {
        let count = cell.pixels.count_ones();
        let words = self.steps.get(cell.start as usize..).unwrap_or_default();
        // The shown layers of the cell, each with its steps.
        let steps = || {
            let there = Self::there(layers, usize::from(cell.at)).enumerate();
            there
                .filter(|(_, layer)| layer.shown(shown))
                .map(|(n, layer)| {
                    let mut at = n * STEP * count as usize;
                    let step = [0; STEP].map(|_| {
                        let plane = unpacked(words, at, count);
                        at += count as usize;
                        plane
                    });
                    (layer, step)
                })
        };
        let mut most = [[0; STEP]; 2];
        for (layer, step) in steps() {
            let most = &mut most[layer.side as usize];
            let (over, _) = compared(&step, most);
            for (most, step) in most.iter_mut().zip(step) {
                *most = *most & !over | step & over;
            }
        }
        let (mut first, equal) = compared(&most[0], &most[1]);
        if equal << (u64::BITS - count) != 0 {
            let mut sums = [[0; SUM]; 2];
            for (layer, step) in steps() {
                // The middle of a step, in halves of one: twice the step and one.
                let mut carry = 0;
                let one = squeezed(layer.word(usize::from(cell.at)), cell.pixels);
                let number = std::iter::once(one).chain(step);
                let number = number.chain(std::iter::repeat(0));
                for (sum, bit) in sums[layer.side as usize].iter_mut().zip(number) {
                    let both = *sum ^ bit;
                    (*sum, carry) = (both ^ carry, *sum & bit | both & carry);
                }
            }
            first |= equal & compared(&sums[0], &sums[1]).0;
        }
        spread(first, cell.pixels)
    }
}

/// `count` bits, 1 to 64, from the bit `at` of the words on.
fn unpacked(words: &[u64], at: usize, count: u32) -> u64 {
    let word = |n: usize| words.get(n).copied().unwrap_or(0);
    let (n, from) = (at / PIXELS, (at % PIXELS) as u32);
    let low = word(n) >> from;
    let all = if from + count > u64::BITS {
        low | word(n + 1) << (u64::BITS - from)
    } else {
        low
    };
    all & u64::MAX >> (u64::BITS - count)
}

/// Where a number is greater than the other, and where the two are equal; of a number each word has one bit, the lowest
/// first.
fn compared<const N: usize>(a: &[u64; N], b: &[u64; N]) -> (u64, u64) {
    let both = a.iter().zip(b).rev();
    both.fold((0, u64::MAX), |(over, equal), (a, b)| {
        (over | equal & a & !b, equal & !(a ^ b))
    })
}

/// The bits of a word at the places set in `at`, side by side.
fn squeezed(word: u64, at: u64) -> u64 {
    if at == u64::MAX {
        return word;
    }
    let placed = bits(at).enumerate();
    placed.fold(0, |all, (n, place)| all | (word >> place & 1) << n)
}

/// The reverse of [`squeezed`].
fn spread(word: u64, at: u64) -> u64 {
    if at == u64::MAX {
        return word;
    }
    let placed = bits(at).enumerate();
    placed.fold(0, |all, (n, place)| all | (word >> n & 1) << place)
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

    /// The cells with a pixel in them, of these columns and rows of cells, each with its word.
    fn cells(&self, [columns, rows]: [Range<usize>; 2]) -> impl Iterator<Item = (usize, u64)> {
        let rows = self.some.iter().enumerate().take(rows.end).skip(rows.start);
        let cells = rows.flat_map(move |(row, &some)| {
            let there = bits(some.into()).filter({
                let columns = columns.clone();
                move |n| columns.contains(n)
            });
            there.map(move |n| row * ACROSS + n)
        });
        cells.map(|at| (at, self.word(at)))
    }

    /// The word of a cell of the zone.
    fn word(&self, at: usize) -> u64 {
        let (row, n) = (at / ACROSS, at % ACROSS);
        let line = |lines: &[u32; ACROSS]| lines.get(row).copied().unwrap_or(0);
        let (some, full) = (line(&self.some), line(&self.full));
        if some >> n & 1 == 0 {
            return 0;
        }
        if full >> n & 1 == 1 {
            return u64::MAX;
        }
        let before = (some & !full & ((1 << n) - 1)).count_ones() as usize;
        let start = self.starts.get(row).copied().map_or(0, usize::from);
        self.mixed.get(start + before).copied().unwrap_or(0)
    }

    fn shown(&self, shown: &[bool]) -> bool {
        shown.get(usize::from(self.pair)) == Some(&true)
    }
}

/// The pixels of a zone that differ, by [`ZoneJob::run_unlike`](crate::ZoneJob::run_unlike).
#[derive(Debug)]
pub struct ZoneUnlike {
    core: Arc<Core>,
    zone: usize,
    layers: Box<[Layer]>,
    disputes: Option<Disputes>,
    failed: Option<Fault>,
}

impl ZoneUnlike {
    /// The pixels of what a zone gave.
    pub(crate) fn new(found: &ZoneFound, marks: Option<Marks>) -> Self {
        Self {
            core: Arc::clone(&found.core),
            zone: found.zone,
            disputes: marks.as_ref().and_then(Marks::disputes),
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
/// differ on both pages count as the second file's. Where the pairs disagree about the file of a pixel, their
/// differences are kept too, as far as the bound lets them.
#[derive(Debug)]
pub struct Unlike {
    core: Arc<Core>,
    zones: Vec<Option<Box<[Layer]>>>,
    /// By zone; a zone without an entry has no such pixel, or its differences did not fit.
    disputes: BTreeMap<usize, Disputes>,
    missing: usize,
    bound: u64,
    /// The bytes of the zones, and of the disputes.
    held: [u64; 2],
}

impl Unlike {
    /// Nothing put yet, `bytes` at most.
    pub fn new(plan: &Plan, bytes: u64) -> Unlike {
        let count = plan.zones();
        Self {
            core: Arc::clone(&plan.core),
            zones: std::iter::repeat_with(|| None).take(count).collect(),
            disputes: BTreeMap::new(),
            missing: count,
            bound: bytes,
            held: [(count * size_of::<Option<Box<[Layer]>>>()) as u64, 0],
        }
    }

    /// Adds a zone; over the bound, of another plan or not compared whole it is refused, and then nothing is put. The
    /// differences where pairs disagree refuse no zone: they are left out, those of zones put before too.
    pub fn put(&mut self, zone: ZoneUnlike) -> Result<(), Fault> {
        if !Arc::ptr_eq(&self.core, &zone.core) {
            return Err(Fault::Stale);
        }
        if let Some(fault) = zone.failed {
            return Err(fault);
        }
        let place = self.zones.get_mut(zone.zone).ok_or(Fault::Stale)?;
        let before = place.as_deref().map_or(0, bytes);
        let held = self.held[0] - before + bytes(&zone.layers);
        if held > self.bound {
            return Err(Fault::TooLarge);
        }
        self.held[0] = held;
        self.missing -= usize::from(place.is_none());
        *place = Some(zone.layers);
        let former = self.disputes.remove(&zone.zone);
        self.held[1] -= former.map_or(0, |former| former.bytes());
        if let Some(disputes) = zone.disputes
            && self.held() + disputes.bytes() <= self.bound
        {
            self.held[1] += disputes.bytes();
            self.disputes.insert(zone.zone, disputes);
        }
        while self.held() > self.bound
            && let Some((_, last)) = self.disputes.pop_last()
        {
            self.held[1] -= last.bytes();
        }
        Ok(())
    }

    /// Whether every zone is put.
    pub fn whole(&self) -> bool {
        self.missing == 0
    }

    /// The bytes it takes.
    pub fn held(&self) -> u64 {
        self.held.iter().sum()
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
    /// only in the second. Where shown pairs disagree about a pixel of the comparison, it belongs to the file that has
    /// more of the ink with the greatest difference there; of equal ones, to the file with the greater sum of what it
    /// has more; then to the second. Differences in one of 16 steps are equal; where they did not fit the bound, the
    /// later pair decides. A pixel of the mask takes all those of the comparison it touches, and the marks reach `grow`
    /// pixels further; where marks of both files meet, the second wins.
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
        let marks = self.marks(side, around, ppi, shown);
        let wide = (around[2] - around[0]) as usize;
        let reach = grow as usize;
        // The greatest mark within `grow` pixels: along the rows, then along the columns.
        let start = (left - around[0]) as usize;
        let columns = start..start + (right - left) as usize;
        let mut rows: Vec<u8> = Vec::with_capacity(marks.len());
        for row in marks.chunks_exact(wide) {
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
                both.for_each(|(most, &mark): (&mut u8, _)| *most = mark.max(*most));
            }
            mask.extend_from_slice(&line);
        }
        mask
    }

    /// For each file the pixels of a zone that are its own, a word a cell, in these columns and rows of cells; none where
    /// no shown pair differs.
    fn settled(
        &self,
        zone: usize,
        under: [Range<usize>; 2],
        shown: &[bool],
    ) -> Option<[[u64; ACROSS * ACROSS]; 2]> {
        let layers = self.zones.get(zone)?.as_deref()?;
        if !layers.iter().any(|layer| layer.shown(shown)) {
            return None;
        }
        let disputes = self.disputes.get(&zone);
        let [mut first, mut second] = [[0; ACROSS * ACROSS]; 2];
        for layer in layers.iter().filter(|layer| layer.shown(shown)) {
            let (own, other) = match layer.side {
                Side::First => (&mut first, &mut second),
                Side::Second => (&mut second, &mut first),
            };
            for (at, word) in layer.cells(under.clone()) {
                let (Some(own), Some(other)) = (own.get_mut(at), other.get_mut(at)) else {
                    continue;
                };
                *own |= word;
                // With nothing to settle it by, the later pair has the pixel.
                if disputes.is_none() {
                    *other &= !word;
                }
            }
        }
        let [columns, rows] = under;
        for cell in disputes.iter().flat_map(|disputes| &disputes.cells) {
            let at = usize::from(cell.at);
            if !columns.contains(&(at % ACROSS)) || !rows.contains(&(at / ACROSS)) {
                continue;
            }
            let (Some(one), Some(other)) = (first.get_mut(at), second.get_mut(at)) else {
                continue;
            };
            let both = *one & *other;
            if let Some(disputes) = disputes.filter(|_| both != 0) {
                let of_first = disputes.of_first(cell, layers, shown);
                *one &= !both | of_first;
                *other &= !(both & of_first);
            }
        }
        Some([first, second])
    }

    /// The greatest of the marks in each pixel of a window of a page's raster at `ppi`.
    fn marks(&self, side: Side, window: [i64; 4], ppi: u32, shown: &[bool]) -> Vec<u8> {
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

        // Along the window's own sides.
        let (columns, rows) = if turned {
            (rows, columns)
        } else {
            (columns, rows)
        };

        let width = (right - left) as usize;
        let mut marks = vec![0; width * (bottom - top) as usize];
        for zone in core.zones_under(frame) {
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
            let Some(settled) = self.settled(zone, [across.clone(), down.clone()], shown) else {
                continue;
            };
            let there = down.flat_map(|row| across.clone().map(move |column| (column, row)));
            for (column, row) in there {
                let word = |words: &[u64; ACROSS * ACROSS]| {
                    let word = words.get(row * ACROSS + column).copied().unwrap_or(0);
                    if turned { turned_over(word) } else { word }
                };
                let words = settled.each_ref().map(word);
                if words == [0; 2] {
                    continue;
                }
                let corner = |zone: i64, n: usize, first: i64| zone + n as i64 * CELL - first;
                let (x, y) = (corner(x0, column, frame[0]), corner(y0, row, frame[1]));
                let (x, y) = if turned { (y, x) } else { (x, y) };
                paint(&mut marks, width, words, [(x, &columns), (y, &rows)]);
            }
        }
        marks
    }
}

/// Lays the two words of a cell on a window so many pixels wide, the greater mark over the less. Along each side the
/// place of the cell's corner among the lines under the window, and the pixels of the window that each line touches.
fn paint(
    window: &mut [u8],
    width: usize,
    words: [u64; 2],
    [(x, columns), (y, rows)]: [(i64, &[Range<usize>]); 2],
) {
    let side = |at: i64, lines: &[Range<usize>]| {
        let from = at.max(0) as usize;
        joined(lines.get(from..((at + CELL) as usize).min(lines.len())))
    };
    let (all_x, all_y) = (side(x, columns), side(y, rows));
    let cut = x < 0 || y < 0 || x + CELL > columns.len() as i64 || y + CELL > rows.len() as i64;
    let one = !cut && all_x.len() == 1 && all_y.len() == 1;
    // A cell full, or in one pixel of the window as a whole.
    let whole = match words {
        [_, second] if second == u64::MAX || one && second != 0 => 2,
        [first, _] if first == u64::MAX || one => 1,
        _ => 0,
    };
    if whole > 0 {
        for row in window
            .chunks_exact_mut(width)
            .take(all_y.end)
            .skip(all_y.start)
        {
            let row = row.get_mut(all_x.clone()).unwrap_or_default();
            row.iter_mut().for_each(|most| *most = whole.max(*most));
        }
        return;
    }
    let line = |at: i64, lines: &[Range<usize>]| {
        let line = usize::try_from(at).ok().and_then(|at| lines.get(at));
        line.cloned().unwrap_or(0..0)
    };
    let across: [_; CELL as usize] = std::array::from_fn(|n| line(x + n as i64, columns));
    let [first, second] = words.map(u64::to_le_bytes);
    for (n, (first, second)) in (0..).zip(first.into_iter().zip(second)) {
        if first | second == 0 {
            continue;
        }
        let down = line(y + n, rows);
        for row in window
            .chunks_exact_mut(width)
            .take(down.end)
            .skip(down.start)
        {
            for (n, across) in across.iter().enumerate() {
                let mark = (first >> n & 1).max((second >> n & 1) * 2);
                let pixels = row.get_mut(across.clone()).unwrap_or_default();
                pixels.iter_mut().for_each(|most| *most = mark.max(*most));
            }
        }
    }
}

/// The word of a cell with its columns as rows.
fn turned_over(word: u64) -> u64 {
    let side = CELL as usize;
    bits(word).fold(0, |all, at| all | 1 << (at % side * side + at / side))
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
