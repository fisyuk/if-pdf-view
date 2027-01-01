//! The overviews of two pages, and the shifts at which they agree best: the overviews halved are laid on each other in
//! every turn and at every shift. Which of these is right the full resolution tells, see [`by_picture`].
//!
//! [`by_picture`]: crate::by_picture

use std::cmp::Ordering;

use crate::place::{MM, Placement, Turn};
use crate::sheet::{Fault, Sheet, TILE, Tile, tile_size, tiles_of};

/// The resolution of an overview, in ppi.
const COARSE: f64 = 25.0;
/// The products of pixels of one search over all shifts. A guess.
const PRODUCTS: f64 = 250e6;
/// The peaks that go on to the finer levels. A guess.
const PEAKS: usize = 16;
/// How far a finer level looks round a peak, in its pixels.
const ROUND: i64 = 2;
/// Peaks of a turn as near as this are one place, in mm. As far as the places of a candidate look round it.
const ONE_PLACE: f64 = 3.0;
/// The variance under which a page has one value, in steps of a sample squared.
const FLAT: f64 = 1e-4;
/// The sum of some plates of a page, averaged over squares of about 1/25 inch. The parts of the tiles are kept as they
/// came, a later one in the place of the first, so a tile drawn half before a stop does not stay. An overview that
/// lacks a tile gives a placement, but never a sure one.
#[derive(Debug, Clone)]
pub struct Overview {
    pub(crate) raster: (u32, u32),
    pub(crate) ppi: u32,
    /// The resolution of the first file, by which the squares of both are cut.
    pub(crate) first_ppi: u32,
    /// The side of a square, in pixels.
    pub(crate) square: u32,
    pub(crate) plates: Vec<usize>,
    /// By the index of the tile.
    parts: Vec<Option<OverviewPart>>,
}

/// What a tile adds to an [`Overview`]: made in a job, put on the joining thread, in any order.
#[derive(Debug, Clone)]
pub struct OverviewPart {
    raster: (u32, u32),
    square: u32,
    tile: usize,
    /// The first square's column and row, and the columns.
    at: (usize, usize),
    columns: usize,
    sums: Vec<u64>,
}

impl Overview {
    /// An empty overview of the plates named: the paired inks, or all three planes by color. The n-th named here
    /// answers to the n-th named in the other file's overview.
    pub fn new(sheet: &Sheet, first_ppi: u32, plates: &[usize]) -> Result<Self, Fault> {
        sheet.check()?;
        if first_ppi == 0 {
            return Err(Fault::Value);
        }
        let square = (f64::from(first_ppi) / COARSE).round().max(1.0) as u32;
        let squares =
            sheet.raster.0.div_ceil(square) as usize * sheet.raster.1.div_ceil(square) as usize;
        let (columns, rows) = tiles_of(sheet.raster);
        // Squares of about 1 mm: a page of 4 x 4 m. A longer one is a page with a `/UserUnit`
        // (ISO 32000-2, 7.7.3.3): at 72 ppi one 1.6 m wide stops at 11.7 m.
        if squares > 1 << 24 {
            return Err(Fault::TooLarge);
        }
        Ok(Self {
            raster: sheet.raster,
            ppi: sheet.ppi,
            first_ppi,
            square,
            plates: plates.to_vec(),
            parts: vec![None; columns * rows],
        })
    }

    /// Adds up the squares of a tile, for the job that draws it.
    pub fn part(&self, tile: &Tile) -> Result<OverviewPart, Fault> {
        let (w, h) = tile_size(self.raster, tile.at).ok_or(Fault::Tile)?;
        let (left, top) = (tile.at.0 * TILE, tile.at.1 * TILE);
        let at = (left / self.square, top / self.square);
        let columns = ((left + w).div_ceil(self.square) - at.0) as usize;
        let rows = ((top + h).div_ceil(self.square) - at.1) as usize;
        let mut sums = vec![0; columns * rows];
        for &plate in &self.plates {
            let samples = tile.plates.get(plate).ok_or(Fault::Count)?;
            if samples.len() != (w * h) as usize {
                return Err(Fault::Tile);
            }
            for (y, row) in (top..).zip(samples.chunks_exact(w as usize)) {
                let line = sums
                    .chunks_exact_mut(columns)
                    .nth((y / self.square - at.1) as usize);
                // The first square of the tile may have begun in the one before it.
                let begun = (self.square - left % self.square) as usize;
                let (head, tail) = row.split_at(begun.min(row.len()));
                let pieces = std::iter::once(head).chain(tail.chunks(self.square as usize));
                for (sum, piece) in line.into_iter().flatten().zip(pieces) {
                    *sum += piece.iter().map(|&v| u64::from(v)).sum::<u64>();
                }
            }
        }
        Ok(OverviewPart {
            raster: self.raster,
            square: self.square,
            tile: tile.at.1 as usize * tiles_of(self.raster).0 + tile.at.0 as usize,
            at: (at.0 as usize, at.1 as usize),
            columns,
            sums,
        })
    }

    /// Takes a part; one of a tile that is already in replaces it, as [`Kept::put`](crate::Kept::put) does.
    pub fn put(&mut self, part: OverviewPart) -> Result<(), Fault> {
        if part.raster != self.raster || part.square != self.square {
            return Err(Fault::Stale);
        }
        if let Some(place) = self.parts.get_mut(part.tile) {
            *place = Some(part);
        }
        Ok(())
    }

    /// The bytes held now.
    pub fn held(&self) -> u64 {
        let of = |part: &OverviewPart| part.sums.capacity() * size_of::<u64>();
        let sums: usize = self.parts.iter().flatten().map(of).sum();
        let frame = self.parts.capacity() * size_of::<Option<OverviewPart>>();
        let plates = self.plates.capacity() * size_of::<usize>();
        (sums + frame + plates) as u64
    }

    pub(crate) fn whole(&self) -> bool {
        self.parts.iter().all(Option::is_some)
    }

    /// The columns and rows of squares.
    fn squares(&self) -> [usize; 2] {
        [self.raster.0, self.raster.1].map(|side| side.div_ceil(self.square) as usize)
    }

    /// The sums of the squares, made of the parts.
    fn sums(&self) -> Vec<u64> {
        let [width, height] = self.squares();
        let mut sums = vec![0; width * height];
        for part in self.parts.iter().flatten() {
            let rows = sums.chunks_exact_mut(width).skip(part.at.1);
            for (row, from) in rows.zip(part.sums.chunks_exact(part.columns)) {
                for (sum, v) in row.iter_mut().skip(part.at.0).zip(from) {
                    *sum += v;
                }
            }
        }
        sums
    }

    /// Points of the first page a pixel.
    pub(crate) fn step(&self) -> f64 {
        72.0 / f64::from(self.first_ppi)
    }

    /// The averages of the squares.
    pub(crate) fn averages(&self) -> Averages {
        let [w, h] = [self.raster.0, self.raster.1];
        let [width, _] = self.squares();
        let side = |n: usize, whole: u32| self.square.min(whole - n as u32 * self.square);
        let mean = |(n, &sum): (usize, &u64)| {
            let pixels = f64::from(side(n % width, w)) * f64::from(side(n / width, h));
            (sum as f64 / pixels) as f32
        };
        Averages {
            width,
            values: self.sums().iter().enumerate().map(mean).collect(),
        }
    }

    /// Where the first square of the turned page begins, by its corner, in pixels: the short squares of the last column
    /// and row come first in some turns.
    pub(crate) fn begin(&self, turn: Turn) -> [i64; 2] {
        let size = [i64::from(self.raster.0), i64::from(self.raster.1)];
        let whole = size.map(|v| v.unsigned_abs().next_multiple_of(u64::from(self.square)) as i64);
        let [x, y, _, _] = turn.rect([0, 0, whole[0], whole[1]], size);
        [x, y]
    }
}

/// The averages of an overview's squares, the page as it stands in its file.
pub(crate) struct Averages {
    width: usize,
    values: Vec<f32>,
}

impl Averages {
    /// The page turned: its columns and its values.
    pub(crate) fn turned(&self, turn: Turn) -> (usize, Vec<f32>) {
        let mut turned = Vec::with_capacity(self.values.len());
        let width = turn.samples(&self.values, self.width, &mut turned);
        (width, turned)
    }

    fn picture(&self, turn: Turn) -> Picture {
        let (width, values) = self.turned(turn);
        Picture::new(width, values)
    }
}

/// Why a search ends without an answer.
#[derive(Debug)]
pub(crate) enum Halt {
    Stopped,
    Fault(Fault),
}

impl From<Fault> for Halt {
    fn from(fault: Fault) -> Self {
        Self::Fault(fault)
    }
}

/// Asked again and again whether to stop.
pub(crate) type Stop<'a> = &'a dyn Fn() -> bool;

pub(crate) fn look(stopped: Stop) -> Result<(), Halt> {
    if stopped() {
        Err(Halt::Stopped)
    } else {
        Ok(())
    }
}

/// Values in rows, with the sums over the rectangles from their corner.
struct Picture {
    w: usize,
    h: usize,
    values: Vec<f32>,
    sums: Table,
    squares: Table,
}

/// The sums of values over each rectangle from the corner; a row and a column more than the values.
pub(crate) struct Table {
    width: usize,
    sums: Vec<f64>,
}

impl Table {
    pub(crate) fn new(w: usize, values: impl Iterator<Item = f64>) -> Self {
        let width = w + 1;
        let mut sums = vec![0.0; width];
        let mut row = 0.0;
        for (n, v) in values.enumerate() {
            if n % w == 0 {
                row = 0.0;
                sums.push(0.0);
            }
            row += v;
            let above = sums.get(sums.len() - width).copied().unwrap_or(0.0);
            sums.push(above + row);
        }
        Self { width, sums }
    }

    /// The sum over columns `x0..x1` and rows `y0..y1`.
    pub(crate) fn over(&self, [x0, y0, x1, y1]: [usize; 4]) -> f64 {
        let at = |x: usize, y: usize| self.sums.get(y * self.width + x).copied().unwrap_or(0.0);
        at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0)
    }
}

/// A place of the search: a turn, a shift in squares of its level.
#[derive(Clone, Copy)]
struct Peak {
    turn: usize,
    shift: [i64; 2],
    /// The coefficient times the share of the smaller page that overlaps.
    score: f64,
}

impl Picture {
    fn new(w: usize, values: Vec<f32>) -> Self {
        let w = w.max(1);
        let value = |v: &f32| f64::from(*v);
        Self {
            w,
            h: values.len() / w,
            sums: Table::new(w, values.iter().map(value)),
            squares: Table::new(w, values.iter().map(|v| value(v) * value(v))),
            values,
        }
    }

    fn row(&self, y: usize, x0: usize, x1: usize) -> &[f32] {
        self.values
            .get(y * self.w + x0..y * self.w + x1)
            .unwrap_or(&[])
    }

    /// Averaged over 2 x 2, the last ones over fewer.
    fn halved(&self) -> Self {
        let mut values = Vec::with_capacity(self.w.div_ceil(2) * self.h.div_ceil(2));
        for rows in self.values.chunks(2 * self.w) {
            let (upper, lower) = rows.split_at(self.w);
            let mut lower = lower.chunks(2);
            for pair in upper.chunks(2) {
                let below = lower.next().unwrap_or(&[]);
                let sum: f32 = pair.iter().chain(below).sum();
                values.push(sum / (pair.len() + below.len()) as f32);
            }
        }
        Self::new(self.w.div_ceil(2), values)
    }

    /// The score of `other` shifted; none with less than half of the smaller page in common, or a part of one value.
    fn score(&self, other: &Self, [dx, dy]: [i64; 2]) -> Option<f64> {
        let common = |a: usize, b: usize, d: i64| {
            let (from, till) = (d.max(0), (b as i64 + d).min(a as i64));
            (from < till).then_some((from as usize, till as usize))
        };
        let (x0, x1) = common(self.w, other.w, dx)?;
        let (y0, y1) = common(self.h, other.h, dy)?;
        let pixels = ((x1 - x0) * (y1 - y0)) as f64;
        let smaller = (self.w * self.h).min(other.w * other.h) as f64;
        if pixels * 2.0 < smaller {
            return None;
        }
        let there = |v: usize, d: i64| (v as i64 - d) as usize;
        let mine = [x0, y0, x1, y1];
        let theirs = [there(x0, dx), there(y0, dy), there(x1, dx), there(y1, dy)];
        let (a, b) = (self.sums.over(mine), other.sums.over(theirs));
        let of_a = self.squares.over(mine) - a * a / pixels;
        let of_b = other.squares.over(theirs) - b * b / pixels;
        if of_a <= FLAT * pixels || of_b <= FLAT * pixels {
            return None;
        }
        let products: f64 = (y0..y1)
            .map(|y| {
                f64::from(product(
                    self.row(y, x0, x1),
                    other.row(there(y, dy), theirs[0], theirs[2]),
                ))
            })
            .sum();
        let coefficient = (products - a * b / pixels) / (of_a * of_b).sqrt();
        Some(coefficient * pixels / smaller)
    }
}

/// The sum of products, in lanes that the compiler can put side by side.
fn product(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0; 16];
    let (heads_a, tail_a) = a.as_chunks::<16>();
    let (heads_b, tail_b) = b.as_chunks::<16>();
    for (a, b) in heads_a.iter().zip(heads_b) {
        for (lane, (a, b)) in lanes.iter_mut().zip(a.iter().zip(b)) {
            *lane += a * b;
        }
    }
    let tail: f32 = tail_a.iter().zip(tail_b).map(|(a, b)| a * b).sum();
    lanes.iter().sum::<f32>() + tail
}

fn less(a: [i64; 2], b: [i64; 2]) -> [i64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn by_score(a: &Peak, b: &Peak) -> Ordering {
    b.score.total_cmp(&a.score)
}

/// The best shifts of one turn at the coarsest level, no neighbor better.
fn peaks(first: &Picture, second: &Picture, turn: usize, stopped: Stop) -> Result<Vec<Peak>, Halt> {
    let left = 1 - second.w as i64;
    let across = (first.w + second.w - 1).max(1);
    let down = first.h + second.h - 1;
    let shift = |n: usize| {
        [
            left + (n % across) as i64,
            1 - second.h as i64 + (n / across) as i64,
        ]
    };
    let mut scores: Vec<Option<f64>> = Vec::with_capacity(across * down);
    for row in 0..down {
        look(stopped)?;
        scores.extend((0..across).map(|n| first.score(second, shift(row * across + n))));
    }
    let score = |x: Option<usize>, y: Option<usize>| {
        let at = x
            .filter(|&x| x < across)
            .zip(y)
            .and_then(|(x, y)| scores.get(y * across + x).copied().flatten());
        at.unwrap_or(f64::NEG_INFINITY)
    };
    let mut found = Vec::new();
    for (n, own) in scores.iter().enumerate() {
        let Some(own) = own.filter(|&own| own > 0.0) else {
            continue;
        };
        let near = |v: usize| [v.checked_sub(1), Some(v), Some(v + 1)];
        if near(n / across)
            .iter()
            .all(|&y| near(n % across).iter().all(|&x| score(x, y) <= own))
        {
            found.push(Peak {
                turn,
                shift: shift(n),
                score: own,
            });
        }
    }
    found.sort_by(by_score);
    Ok(found)
}

/// The placements at which the overviews agree best, the best first: the best shift of each turn, and the best one of
/// the first's turn that is another place. At most 5, none where nothing on the pages answers to each other. The score
/// only orders them: a page that is nearly the same in two turns, or repeats, scores as well in the wrong place.
pub(crate) fn best_shifts(
    [first, second]: [&Overview; 2],
    [mine, theirs]: [&Averages; 2],
    ratio: f64,
    stopped: Stop,
) -> Result<Vec<Placement>, Halt> {
    let mut mine = vec![mine.picture(Turn::None)];
    let mut turned = Vec::with_capacity(Turn::ALL.len());
    for turn in Turn::ALL {
        look(stopped)?;
        turned.push(vec![theirs.picture(turn)]);
    }
    let mut theirs = turned;
    let squares = |of: &Overview| of.squares().iter().product::<usize>() as f64;
    let mut products = squares(first) * squares(second);
    while products > PRODUCTS {
        for levels in std::iter::once(&mut mine).chain(&mut theirs) {
            look(stopped)?;
            levels.extend(levels.last().map(Picture::halved));
        }
        products /= 16.0;
    }
    let mut best = Vec::new();
    let mut others = Vec::new();
    for (turn, levels) in theirs.iter().enumerate() {
        if let Some((a, b)) = mine.last().zip(levels.last()) {
            let mut found = peaks(a, b, turn, stopped)?.into_iter();
            best.extend(found.next());
            others.extend(found.take(PEAKS));
        }
    }
    others.sort_by(by_score);
    best.extend(others.into_iter().take(PEAKS.saturating_sub(best.len())));
    for (level, a) in mine.iter().enumerate().rev().skip(1) {
        let finer = |peak: Peak| {
            let b = theirs.get(peak.turn)?.get(level)?;
            let round = -ROUND..=ROUND;
            let tries = round
                .clone()
                .flat_map(|dy| round.clone().map(move |dx| [dx, dy]));
            let shifts = tries.map(|[dx, dy]| [2 * peak.shift[0] + dx, 2 * peak.shift[1] + dy]);
            shifts
                .filter_map(|shift| {
                    Some(Peak {
                        shift,
                        score: a.score(b, shift)?,
                        ..peak
                    })
                })
                .min_by(by_score)
        };
        let mut found = Vec::with_capacity(best.len());
        for peak in best {
            look(stopped)?;
            found.extend(finer(peak));
        }
        best = found;
    }
    best.sort_by(by_score);
    let Some(&won) = best.first() else {
        return Ok(Vec::new());
    };
    let square = f64::from(first.square);
    let another = |peak: &&Peak| {
        let [dx, dy] = less(peak.shift, won.shift).map(|v| v as f64 * square);
        peak.turn == won.turn && dx.hypot(dy) * first.step() > ONE_PLACE * MM
    };
    let of_turn = |turn: usize| best.iter().find(move |peak| peak.turn == turn);
    let turns = (0..Turn::ALL.len()).filter(|&turn| turn != won.turn);
    let mut asked = vec![won];
    asked.extend(best.iter().find(another));
    asked.extend(turns.filter_map(of_turn));
    Ok(asked
        .iter()
        .map(|peak| {
            let turn = Turn::ALL.get(peak.turn).copied().unwrap_or(Turn::None);
            let [x, y] = second.begin(turn);
            let shift = [
                (peak.shift[0] as f64 * square - x as f64) * first.step(),
                (peak.shift[1] as f64 * square - y as f64) * first.step(),
            ];
            Placement { turn, shift, ratio }
        })
        .collect())
}

/// The shift of a placement in whole pixels; a fault where it is not finite or beyond all pages.
pub(crate) fn whole_shift(at: &Placement, step: f64) -> Result<[i64; 2], Fault> {
    let pixels = at.shift.map(|v| (v / step).round());
    if pixels.iter().all(|v| v.abs() < 1e12) {
        Ok(pixels.map(|v| v as i64))
    } else {
        Err(Fault::Value)
    }
}
