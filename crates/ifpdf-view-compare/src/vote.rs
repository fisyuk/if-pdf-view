//! The placement of the second page: which of a few candidates is right, by the vote of places of much detail on the
//! shifts round each, and whether that is sure. A wrong placement must not be sure; doubt told honestly is right.
//!
//! The numbers here were measured on made pages only, with one another: 2,968 cases of artwork, text, blanks, nests and
//! patterns, mostly at 300 ppi.

use std::cmp::Ordering;

use crate::align::{Averages, Halt, Overview, Stop, Table, best_shifts, look, whole_shift};
use crate::kept::Kept;
use crate::place::{ByTrim, Placed, Placement, Trimmed, Trust, Turn, check_grid, moved};
use crate::sheet::Fault;

/// How far round a candidate the places look, in mm. Measured on made pages only.
const REACH: f64 = 3.0;
/// Pixels more, for a placement is known to an overview's square and not to the pixel. Measured on made pages only.
const MORE: u64 = 2;
/// The most squares of a halved window the reach may take. Measured on made pages only.
const MOST_REACH: u64 = 19;
/// The cut of the common part, each way: a place a cell. Of 9, 16 and 25 places 16 were the best on large sheets.
/// Measured on made pages only.
const CUT: i64 = 4;
/// The side of a place, in pixels. Measured on made pages only.
const SIDE: i64 = 256;
/// The least side of one on a small common part, in pixels. Measured on made pages only.
const LEAST_SIDE: i64 = 64;
/// The same in squares of its halved window. Measured on made pages only.
const LEAST_SQUARES: i64 = 32;
/// The least detail of a place, as a sum of steps in its overview. Measured on made pages only.
const LEAST_DETAIL: f64 = 1.0;
/// A place whose map rises by no more than this from its least to its median tells nothing, in steps of a sample
/// squared. Measured on made pages only.
const LEVEL: f64 = 0.5;
/// The greatest value of a shift that a place backs. From 0.1 to 0.4 no wrong placement was sure, but the more was
/// asked the less artwork was sure. Measured on made pages only.
const BACKED: f64 = 0.2;
/// The least places that are enough, for the answer and for a rival. Measured on made pages only.
const LEAST_PLACES: usize = 3;
/// The least share of all places that is enough, as a fraction. With a rival heard at one half artwork is lost: 84 of 96
/// small pages were sure, not 96. Measured on made pages only.
const LEAST_SHARE: (usize, usize) = (2, 3);
/// How much less a sum must be to win against the candidate that stands first. Measured on made pages only.
const LEAD: f64 = 0.02;
/// Places refined within this of the shift taken are near it, in pixels. Measured on made pages only.
const NEAR: f64 = 1.0;

/// A page to be placed: its overview and its plates, filled from the same tiles.
#[derive(Debug, Clone, Copy)]
pub struct Page<'a> {
    pub overview: &'a Overview,
    /// Of the plates that the overview names, in the raster it has. A tile let go from it brings doubt, not a fault.
    pub kept: &'a Kept,
}

/// Places the second page on the first by the picture: chooses among the turns of the trim boxes, or, where they tell
/// nothing, among all turns and shifts. The n-th plate that the one overview names is compared with the n-th that the
/// other names.
///
/// There is always an answer; where nothing answers to each other, as on paper, it is no turn with the corners
/// together, in doubt. None where `stopped` said so; it is asked often enough to be heard within 0.1 s.
pub fn by_picture(
    by_trim: &ByTrim,
    ratio: f64,
    first: Page,
    second: Page,
    stopped: &dyn Fn() -> bool,
) -> Result<Option<Placed>, Fault> {
    match placed(by_trim, ratio, first, second, stopped) {
        Ok(placed) => Ok(Some(placed)),
        Err(Halt::Stopped) => Ok(None),
        Err(Halt::Fault(fault)) => Err(fault),
    }
}

fn placed(
    by_trim: &ByTrim,
    ratio: f64,
    first: Page,
    second: Page,
    stopped: Stop,
) -> Result<Placed, Halt> {
    check(ratio, first, second)?;
    let mine = first.overview.averages();
    look(stopped)?;
    let theirs = second.overview.averages();
    look(stopped)?;
    let pages = Pages {
        first,
        second,
        averages: [mine, theirs],
        grid: Grid::new(first.overview.ppi),
        stopped,
    };
    let (asked, first_one) = match by_trim {
        ByTrim::Turns(turns) => {
            if turns.iter().any(|t| t.placement.ratio != ratio) {
                return Err(Fault::Value.into());
            }
            let as_it_is = |t: &Trimmed| t.exact && t.placement.turn == Turn::None;
            (turns.clone(), turns.iter().position(as_it_is))
        }
        ByTrim::No => {
            let [mine, theirs] = &pages.averages;
            let found = best_shifts(
                [first.overview, second.overview],
                [mine, theirs],
                ratio,
                stopped,
            )?;
            let loose = |placement| Trimmed {
                placement,
                exact: false,
            };
            (found.into_iter().map(loose).collect(), Some(0))
        }
    };
    let mut candidates: Vec<Candidate> = Vec::with_capacity(asked.len());
    for (n, at) in asked.into_iter().enumerate() {
        let is_first = Some(n) == first_one;
        // Another has enough already, so one that cannot have enough any more changes nothing.
        let may_go = !is_first && candidates.iter().any(|c| c.vote.enough());
        candidates.push(Candidate {
            vote: pages.vote(&at.placement, may_go)?,
            at,
            is_first,
        });
    }
    let whole = first.overview.whole()
        && second.overview.whole()
        && !candidates.iter().any(|c| c.vote.missing);
    let Some(won) = winner(&candidates) else {
        return Ok(Placed {
            placement: Placement {
                turn: Turn::None,
                shift: [0.0; 2],
                ratio,
            },
            trust: Trust::Doubtful {
                turn: None,
                repeat: false,
            },
        });
    };
    let (placement, near) = pages.settled(won)?;
    let turned = |c: &&Candidate| c.at.placement.turn != won.at.placement.turn;
    let is_won = |c: &&Candidate| std::ptr::eq(*c, won);
    let rivals = || {
        candidates
            .iter()
            .filter(move |c| !is_won(c) && (c.is_first || c.vote.enough()))
    };
    // The one that stands first, had it not won, before one that only has enough.
    let turn = rivals().filter(turned).min_by(|a, b| {
        let last = |c: &Candidate| !c.is_first;
        last(a).cmp(&last(b)).then(by_sum(a, b))
    });
    let same_turn = rivals().any(|c| !turned(&c));
    // By exact trims the shift is not the picture's, so that it repeats does not matter.
    let loose = won.vote.enough()
        && !won.at.exact
        && !(enough(near, won.vote.places()) && won.vote.one_piece());
    let as_it_is = won.is_first && won.at.exact;
    let alone = won.vote.enough() && !loose && turn.is_none() && !same_turn;
    let trust = if whole && (as_it_is || alone) {
        Trust::Sure
    } else {
        let turn = match turn {
            Some(rival) => Some(pages.settled(rival)?.0),
            None => None,
        };
        Trust::Doubtful {
            turn,
            repeat: loose || same_turn,
        }
    };
    Ok(Placed { placement, trust })
}

/// The overviews must be of one search: cut by one resolution, drawn on grids that answer to the ratio, of as many
/// plates; and the plates kept must be theirs.
fn check(ratio: f64, first: Page, second: Page) -> Result<(), Fault> {
    let (a, b) = (first.overview, second.overview);
    if a.ppi != a.first_ppi || b.first_ppi != a.ppi {
        return Err(Fault::Grid);
    }
    check_grid(a.ppi, b.ppi, ratio, b.raster.0.max(b.raster.1))?;
    if a.plates.len() != b.plates.len() {
        return Err(Fault::Count);
    }
    let its_own = |page: Page| {
        let there = |&plate: &usize| plate < page.kept.plates();
        page.kept.raster() == page.overview.raster && page.overview.plates.iter().all(there)
    };
    if its_own(first) && its_own(second) {
        Ok(())
    } else {
        Err(Fault::Stale)
    }
}

/// Whether so many places are enough of all.
fn enough(places: usize, all: usize) -> bool {
    let (part, whole) = LEAST_SHARE;
    places >= LEAST_PLACES && places * whole >= all * part
}

/// A placement asked about, with what the places said.
struct Candidate {
    at: Trimmed,
    vote: Vote,
    /// Whether it stands unless another is better: no turn by exact trims, or the best of the coarse search.
    is_first: bool,
}

fn by_sum(a: &Candidate, b: &Candidate) -> Ordering {
    a.vote.sum().total_cmp(&b.vote.sum())
}

/// The answer, sure or not; none only where nobody was asked.
fn winner(candidates: &[Candidate]) -> Option<&Candidate> {
    let first = candidates.iter().find(|c| c.is_first);
    let best = (candidates.iter())
        .filter(|c| c.vote.enough())
        .min_by(|a, b| by_sum(a, b));
    match (best, first) {
        (Some(best), Some(first))
            if first.vote.enough() && first.vote.sum() - best.vote.sum() <= LEAD =>
        {
            Some(first)
        }
        (Some(best), _) => Some(best),
        (None, Some(first)) => Some(first),
        (None, None) => candidates.iter().min_by(|a, b| by_sum(a, b)),
    }
}

/// How the windows of a place are averaged, and how far they are moved.
#[derive(Clone, Copy)]
struct Grid {
    /// The side of a square, in pixels: a power of two.
    square: i64,
    /// In squares.
    reach: i64,
}

impl Grid {
    fn new(ppi: u32) -> Self {
        let pixels = (REACH / 25.4 * f64::from(ppi)).ceil() as u64 + MORE;
        let mut square = 2;
        while pixels.div_ceil(square) > MOST_REACH {
            square *= 2;
        }
        Self {
            square: square as i64,
            reach: pixels.div_ceil(square) as i64,
        }
    }

    /// The shifts each way.
    fn width(self) -> usize {
        (2 * self.reach + 1) as usize
    }

    /// The shift at an index of a map, in squares.
    fn shift(self, n: usize) -> [i64; 2] {
        [n % self.width(), n / self.width()].map(|v| v as i64 - self.reach)
    }

    fn center(self) -> usize {
        self.width() * self.width() / 2
    }
}

/// A place of a candidate.
struct Spot {
    /// In the first file's raster, a whole count of squares each way.
    first: [u32; 4],
    /// In the second's, wider by the reach as far as the page goes.
    second: [u32; 4],
    /// The second's corner as turned, by the first's, in pixels: a whole count of squares.
    corner: [i64; 2],
    /// Whether it gave a map.
    mapped: bool,
}

/// The samples of a place in both files, the second's turned; those plates alone that can tell anything.
struct Windows {
    first: [i64; 2],
    second: [i64; 2],
    corner: [i64; 2],
    plates: Vec<[Vec<u8>; 2]>,
}

/// The value of each shift at a place, from 0 at the least to 1 at the median and over.
struct Map {
    /// The least by the median: what is left where the place agrees best.
    rest: f64,
    values: Vec<f64>,
}

/// What the places of a candidate said.
struct Vote {
    grid: Grid,
    spots: Vec<Spot>,
    /// How many places back each shift.
    backed: Vec<usize>,
    /// What is left at each shift, added up over the places.
    sums: Vec<f64>,
    /// Whether a tile was not there.
    missing: bool,
}

struct Pages<'a> {
    first: Page<'a>,
    second: Page<'a>,
    averages: [Averages; 2],
    grid: Grid,
    stopped: Stop<'a>,
}

impl Pages<'_> {
    fn look(&self) -> Result<(), Halt> {
        look(self.stopped)
    }

    /// The whole pixels of a placement.
    fn base(&self, at: &Placement) -> Result<[i64; 2], Fault> {
        whole_shift(at, self.first.overview.step())
    }

    /// The places with most detail in both files, one of each cell of the common part that has any.
    fn spots(&self, at: &Placement) -> Result<Vec<Spot>, Halt> {
        let (first, second) = (self.first.overview, self.second.overview);
        let base = self.base(at)?;
        let whole = [second.raster.0, second.raster.1].map(i64::from);
        let size = at.turn.size(whole);
        let common = [
            base[0].max(0),
            base[1].max(0),
            (base[0] + size[0]).min(i64::from(first.raster.0)),
            (base[1] + size[1]).min(i64::from(first.raster.1)),
        ];
        let Grid { square, reach } = self.grid;
        let cell = [(common[2] - common[0]) / CUT, (common[3] - common[1]) / CUT];
        let side = SIDE.min(cell[0]).min(cell[1]).div_euclid(square) * square;
        if side < LEAST_SIDE.max(LEAST_SQUARES * square) {
            return Ok(Vec::new());
        }
        let [x, y] = second.begin(at.turn);
        let [mine, theirs] = &self.averages;
        let mine = Detail::new(mine, Turn::None, [0, 0], first.square);
        self.look()?;
        let theirs = Detail::new(theirs, at.turn, [base[0] + x, base[1] + y], first.square);
        let details = [mine, theirs];
        let coarse = first.square as usize;
        let mut spots = Vec::new();
        for n in 0..CUT * CUT {
            self.look()?;
            let corner = [common[0] + n % CUT * cell[0], common[1] + n / CUT * cell[1]];
            let mut best = (LEAST_DETAIL, None);
            for y in (0..=cell[1] - side).step_by(coarse) {
                for x in (0..=cell[0] - side).step_by(coarse) {
                    let (x, y) = (corner[0] + x, corner[1] + y);
                    let rect = [x, y, x + side, y + side];
                    // The poorer of the two files tells.
                    let much = details.iter().map(|d| d.of(rect)).fold(f64::MAX, f64::min);
                    if much > best.0 {
                        best = (much, Some(rect));
                    }
                }
            }
            let Some(rect) = best.1 else {
                continue;
            };
            // The second's page and window by the corner of the first's; whole squares, so that a shift moves squares.
            let by = [base[0] - rect[0], base[1] - rect[1]];
            let low = |page: i64| {
                let page = -(-page).div_euclid(square) * square;
                page.max(-reach * square)
            };
            let high = |page: i64| (page.div_euclid(square) * square).min(side + reach * square);
            let lies = [
                low(by[0]),
                low(by[1]),
                high(by[0] + size[0]),
                high(by[1] + size[1]),
            ];
            let turned = moved(lies, by.map(|v| -v));
            spots.push(Spot {
                first: rect.map(|v| v as u32),
                second: at.turn.back().rect(turned, size).map(|v| v as u32),
                corner: [lies[0], lies[1]],
                mapped: false,
            });
        }
        Ok(spots)
    }

    /// The samples of a place, the n-th plate that the one overview names with the n-th of the other; none where a
    /// tile is missing.
    fn read(&self, spot: &Spot, turn: Turn) -> Option<Windows> {
        let size = |[x0, y0, x1, y1]: [u32; 4]| [i64::from(x1 - x0), i64::from(y1 - y0)];
        let across = size(spot.second)[0] as usize;
        let mut plates = Vec::new();
        let pairs = (self.first.overview.plates.iter()).zip(&self.second.overview.plates);
        for (&mine, &theirs) in pairs {
            let a = self.first.kept.read(mine, spot.first)?;
            let b = self.second.kept.read(theirs, spot.second)?;
            let value = a.first().copied();
            if a.iter().chain(&b).all(|&v| Some(v) == value) {
                continue;
            }
            let mut turned = Vec::with_capacity(b.len());
            turn.samples(&b, across, &mut turned);
            plates.push([a, turned]);
        }
        Some(Windows {
            first: size(spot.first),
            second: turn.size(size(spot.second)),
            corner: spot.corner,
            plates,
        })
    }

    /// Asks the places of a candidate, one after the other. One that `may_go` is let go where it cannot have enough.
    fn vote(&self, at: &Placement, may_go: bool) -> Result<Vote, Halt> {
        let mut spots = self.spots(at)?;
        let all = spots.len();
        let shifts = self.grid.width() * self.grid.width();
        let mut backed = vec![0; shifts];
        let mut sums = vec![0.0; shifts];
        let mut missing = false;
        for (n, spot) in spots.iter_mut().enumerate() {
            self.look()?;
            let windows = self.read(spot, at.turn);
            self.look()?;
            missing |= windows.is_none();
            let map = match windows {
                Some(windows) => windows
                    .averaged(self.grid.square)
                    .map(self.grid, self.stopped)?,
                None => None,
            };
            spot.mapped = map.is_some();
            if let Some(Map { rest, values }) = map {
                for ((backed, sum), value) in backed.iter_mut().zip(&mut sums).zip(values) {
                    *backed += usize::from(value <= BACKED);
                    *sum += rest + value * (1.0 - rest);
                }
            } else {
                sums.iter_mut().for_each(|sum| *sum += 1.0);
            }
            let most = backed.iter().copied().max().unwrap_or(0);
            if may_go && !enough(most + all - n - 1, all) {
                break;
            }
        }
        Ok(Vote {
            grid: self.grid,
            spots,
            backed,
            sums,
            missing,
        })
    }

    /// The placement to compare under: that of the trims where they are exact, else refined at the full resolution.
    /// With it how many places lie near the refined shift.
    fn settled(&self, of: &Candidate) -> Result<(Placement, usize), Halt> {
        let at = of.at.placement;
        let mapped = || of.vote.spots.iter().filter(|spot| spot.mapped);
        if of.at.exact || mapped().next().is_none() {
            return Ok((at, 0));
        }
        let by = self.grid.shift(of.vote.best());
        let by = by.map(|v| v * self.grid.square);
        let mut shifts = Vec::new();
        for spot in mapped() {
            self.look()?;
            if let Some(windows) = self.read(spot, at.turn) {
                shifts.extend(windows.least(by, self.grid.square, self.stopped)?);
            }
        }
        let [x, y] = [0, 1].map(|n| {
            let one = |s: &[f64; 2]| if n == 0 { s[0] } else { s[1] };
            // Where no place stands, the shift the vote gave.
            median(shifts.iter().map(one).collect())
                .unwrap_or(if n == 0 { by[0] } else { by[1] } as f64)
        });
        let near = (shifts.iter())
            .filter(|s| (s[0] - x).hypot(s[1] - y) <= NEAR)
            .count();
        let base = self.base(&at)?;
        let step = self.first.overview.step();
        let shift = [(base[0] as f64 + x) * step, (base[1] as f64 + y) * step];
        Ok((Placement { shift, ..at }, near))
    }
}

/// The mean of the two in the middle.
fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let low = values.get((values.len().max(1) - 1) / 2)?;
    let high = values.get(values.len() / 2)?;
    Some((low + high) / 2.0)
}

/// Where a page as placed has detail, by the squares of its overview.
struct Detail {
    /// The steps from square to square, across and down.
    steps: [Table; 2],
    size: [i64; 2],
    /// Where its first square lies, in the first file's pixels.
    corner: [i64; 2],
    square: i64,
}

impl Detail {
    fn new(averages: &Averages, turn: Turn, corner: [i64; 2], square: u32) -> Self {
        let (w, values) = averages.turned(turn);
        let step = |a: &f32, b: &f32| f64::from((a - b).abs());
        // Each value with the one before it in its row, the first with itself; and with the one above it.
        let across = (values.chunks(w))
            .flat_map(|row| row.iter().zip(row.iter().take(1).chain(row)))
            .map(|(a, b)| step(a, b));
        let down =
            (values.iter().zip(values.iter().take(w).chain(&values))).map(|(a, b)| step(a, b));
        Self {
            steps: [Table::new(w, across), Table::new(w, down)],
            size: [w as i64, (values.len() / w) as i64],
            corner,
            square: i64::from(square),
        }
    }

    /// The lesser of the sums of steps across and down in a rectangle of the first file's pixels.
    fn of(&self, rect: [i64; 4]) -> f64 {
        let square = |v: i64, most: i64| v.div_euclid(self.square).clamp(0, most) as usize;
        let [x0, y0, x1, y1] = moved(rect, self.corner.map(|v| -v));
        let [x0, x1] = [x0, x1].map(|v| square(v, self.size[0]));
        let [y0, y1] = [y0, y1].map(|v| square(v, self.size[1]));
        let over = |table: &Table, x0: usize, y0: usize| {
            if x0 < x1 && y0 < y1 {
                table.over([x0, y0, x1, y1])
            } else {
                0.0
            }
        };
        let [across, down] = &self.steps;
        over(across, x0 + 1, y0).min(over(down, x0, y0 + 1))
    }
}

/// A plate averaged over whole squares, rows of `w` samples.
fn average(plate: &[u8], w: usize, square: usize) -> Vec<u8> {
    let pixels = (square * square) as u32;
    let mut out = Vec::with_capacity(plate.len() / (square * square));
    for rows in plate.chunks_exact(w * square) {
        let mut sums = vec![0; w / square];
        for row in rows.chunks_exact(w) {
            for (sum, piece) in sums.iter_mut().zip(row.chunks_exact(square)) {
                *sum += piece.iter().map(|&v| u32::from(v)).sum::<u32>();
            }
        }
        out.extend(sums.iter().map(|sum| ((sum + pixels / 2) / pixels) as u8));
    }
    out
}

impl Windows {
    fn averaged(&self, square: i64) -> Self {
        let side = |v: [i64; 2]| v.map(|v| v / square);
        let of = |plate: &[u8], w: i64| average(plate, w as usize, square as usize);
        Self {
            first: side(self.first),
            second: side(self.second),
            corner: side(self.corner),
            plates: (self.plates.iter())
                .map(|[a, b]| [of(a, self.first[0]), of(b, self.second[0])])
                .collect(),
        }
    }

    /// The mean of the squared differences with the second window moved, the plates added up; none where under half of
    /// the place is left.
    fn unlike(&self, [dx, dy]: [i64; 2]) -> Option<f64> {
        let common = |n: fn([i64; 2]) -> i64, d: i64| {
            let from = n(self.corner) + d;
            (from.max(0), (from + n(self.second)).min(n(self.first)))
        };
        let (x0, x1) = common(|[x, _]| x, dx);
        let (y0, y1) = common(|[_, y]| y, dy);
        let (across, down) = ((x1 - x0).max(0), (y1 - y0).max(0));
        let pixels = across * down;
        if pixels == 0 || pixels * 2 < self.first[0] * self.first[1] {
            return None;
        }
        let across = across as usize;
        let row = |plate: &'_ [u8], y: i64, w: i64, x: i64| -> std::ops::Range<usize> {
            let from = (y * w + x) as usize;
            from..(from + across).min(plate.len())
        };
        let [left, top] = [self.corner[0] + dx, self.corner[1] + dy];
        let mut sum = 0;
        for [a, b] in &self.plates {
            for y in y0..y1 {
                let mine = a.get(row(a, y, self.first[0], x0)).unwrap_or(&[]);
                let theirs = b
                    .get(row(b, y - top, self.second[0], x0 - left))
                    .unwrap_or(&[]);
                let squares = mine
                    .iter()
                    .zip(theirs)
                    .map(|(a, b)| u32::from(a.abs_diff(*b)).pow(2));
                sum += u64::from(squares.sum::<u32>());
            }
        }
        Some(sum as f64 / pixels as f64)
    }

    /// The map over all shifts in reach; none where it does not rise.
    fn map(&self, grid: Grid, stopped: Stop) -> Result<Option<Map>, Halt> {
        if self.plates.is_empty() {
            return Ok(None);
        }
        let mut unlike = Vec::with_capacity(grid.width() * grid.width());
        for dy in -grid.reach..=grid.reach {
            look(stopped)?;
            unlike.extend((-grid.reach..=grid.reach).map(|dx| self.unlike([dx, dy])));
        }
        let mut known: Vec<f64> = unlike.iter().copied().flatten().collect();
        known.sort_by(f64::total_cmp);
        let Some((&least, &middle)) = known.first().zip(known.get(known.len() / 2)) else {
            return Ok(None);
        };
        let rise = middle - least;
        Ok((rise > LEVEL).then(|| Map {
            rest: least / middle,
            values: (unlike.iter())
                .map(|v| v.map_or(1.0, |v| ((v - least) / rise).min(1.0)))
                .collect(),
        }))
    }

    /// The shift of the least round `by`, to a part of a pixel; none where it lies at the edge of the look.
    fn least(&self, by: [i64; 2], round: i64, stopped: Stop) -> Result<Option<[f64; 2]>, Halt> {
        let mut best: Option<([i64; 2], f64)> = None;
        for dy in -round - 1..=round + 1 {
            look(stopped)?;
            for dx in -round - 1..=round + 1 {
                let unlike = self.unlike([by[0] + dx, by[1] + dy]);
                if let Some(much) = unlike.filter(|much| best.is_none_or(|b| *much < b.1)) {
                    best = Some(([dx, dy], much));
                }
            }
        }
        let Some(([dx, dy], least)) = best.filter(|b| b.0.iter().all(|d| d.abs() <= round)) else {
            return Ok(None);
        };
        let [x, y] = [by[0] + dx, by[1] + dy];
        // A parabola through the least and its neighbors.
        let part = |before: Option<f64>, after: Option<f64>| {
            let (before, after) = before.zip(after)?;
            let bend = before - 2.0 * least + after;
            (bend > 0.0).then(|| (before - after) / (2.0 * bend))
        };
        let across = part(self.unlike([x - 1, y]), self.unlike([x + 1, y]));
        let down = part(self.unlike([x, y - 1]), self.unlike([x, y + 1]));
        Ok(across
            .zip(down)
            .map(|(across, down)| [x as f64 + across, y as f64 + down]))
    }
}

impl Vote {
    fn places(&self) -> usize {
        self.spots.len()
    }

    /// Whether some shift has enough.
    fn enough(&self) -> bool {
        let most = self.backed.iter().copied().max().unwrap_or(0);
        enough(most, self.places())
    }

    /// The index of the best shift: of those backed the most the one with the least sum. Where no place told
    /// anything, the shift asked about.
    fn best(&self) -> usize {
        if !self.spots.iter().any(|spot| spot.mapped) {
            return self.grid.center();
        }
        let order = |a: &(usize, (&usize, &f64)), b: &(usize, (&usize, &f64))| {
            b.1.0.cmp(a.1.0).then(a.1.1.total_cmp(b.1.1))
        };
        let shifts = self.backed.iter().zip(&self.sums).enumerate();
        shifts
            .min_by(order)
            .map_or(self.grid.center(), |best| best.0)
    }

    /// What is left at the best shift, as a mean of the places: from 0, all agree, to 1.
    fn sum(&self) -> f64 {
        match self.places() {
            0 => 1.0,
            all => self.sums.get(self.best()).copied().unwrap_or(1.0) / all as f64,
        }
    }

    /// Whether the shifts that have enough lie together and off the rim of the reach.
    fn one_piece(&self) -> bool {
        let shifts = (0..).zip(&self.backed);
        let mut left: Vec<[i64; 2]> = shifts
            .filter(|(_, backed)| enough(**backed, self.places()))
            .map(|(n, _)| self.grid.shift(n))
            .collect();
        let rim = |shift: &[i64; 2]| shift.iter().any(|v| v.abs() == self.grid.reach);
        if left.iter().any(rim) {
            return false;
        }
        let mut reached: Vec<[i64; 2]> = left.pop().into_iter().collect();
        while let Some([x, y]) = reached.pop() {
            let beside = |s: &mut [i64; 2]| (s[0] - x).abs() <= 1 && (s[1] - y).abs() <= 1;
            reached.extend(left.extract_if(.., beside));
        }
        left.is_empty()
    }
}
