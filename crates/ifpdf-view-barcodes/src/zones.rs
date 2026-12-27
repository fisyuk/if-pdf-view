//! Where a linear code may stand that no line sees whole at the first look: a code of 0.13 mm,
//! whose narrow spaces close at 300 ppi. Squares of
//! about 2 mm whose gradients agree on one direction and are dense are joined into zones, and a
//! zone that may hold a code becomes a place for the second look.
//!
//! The direction and the agreement of a square come from the structure tensor of its gradients
//! (Bigün and Granlund, 1987); a cheap bound throws out most squares before it is summed, as in a
//! cascade of tests (Viola and Jones, 2001). A square that fails the coherence of its windows of
//! 2 × 2 pixels is asked again with the gradient of Scharr's kernel (Scharr, "Optimale Operatoren
//! in der digitalen Bildverarbeitung", 2000), for a zone at an angle alone: a turned edge's windows
//! give gradients at 0° and 45° only.

use std::collections::HashMap;

use crate::bits::{Bits, Stretch};
use crate::find::{Field, TOLD, add_on_corners};
use crate::{Answer, Place, Turned, look, slant, within};

/// The side of a cell, in pixels, and of a square, in millimeters: the number of cells nearest it,
/// at least two.
const CELL: u32 = 8;
const SQUARE: f64 = 2.0;
/// How much the gradients of a square agree, at least: the part of their sum along its direction.
/// At 0.9 grounds of strokes on a production page made zones long enough to be told.
///
const COHERENT: f64 = 0.95;



const TURNED: f64 = 0.85;
/// The side of the sums of pixels on which a square that fails by Scharr's kernel on its pixels is
/// asked again: at two pixels a module the steps of the pixels themselves, some two pixels long,
/// spoil the agreement (0.5 to 0.8 in a code of 0.13 mm); on the sums it keeps 0.9 and more. Sums of
/// 3 × 3 leave 0.68, of 7 × 7 they eat the bars.
const SMOOTH: usize = 5;
/// The part of a turned zone's squares at the full density from which it is a candidate at once:
/// one of `1 / FULL`. A table's rules are thin everywhere, a thin code has dense squares among its
/// closed ones; a coarse code has none, so a zone under it is asked upright (`find::read`).
const FULL: usize = 4;
/// Scharr's kernel sums 16 across and down; its square, twice at an edge, over the 4 of a window
/// of 2 × 2: the tensor at the scale of the windows'.
const SCHARR: f64 = 128.0;
/// The least edges a millimeter across a square.
const DENSE: f64 = 1.4;
/// The least part of that density a square at a code's end keeps to count beside a zone: one the
/// code covers by half. A single edge across a square, as of a box around a code, keeps 0.37 and
/// is no end of it; counted, it took the box's ground into the place
/// (`a_code_too_thin_for_300_ppi_is_a_place`).
const FLOOR: f64 = 0.5;
/// The least edges across a zone: fewer than the 26 of a line, for at 300 ppi a thin code keeps
/// fewer (UPC-E of 0.13 mm, 12 at some offsets).
const EDGES: f64 = 12.0;
/// Degrees within which two directions are one.
const ALIKE: f64 = 20.0;


pub(crate) const STRAIGHT: f64 = 2.0;
/// The largest zone, grown by a square, in square millimeters: twice the largest code it serves.
const LARGEST: f64 = 6000.0;
/// The least module of a code the zones serve, in millimeters.
/// A module gives an edge at most, so a line across a code has at most its length
/// over it.
const MODULE: f64 = 0.13;

/// The sums of a square: the neighboring pixels that differ across (`h`) and down (`v`), and its
/// structure tensor, the sums of `gx²`, `gy²` and `gx·gy`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sums {
    pub h: u32,
    pub v: u32,
    pub xx: u32,
    pub yy: u32,
    pub xy: i32,
}

/// A structure tensor, summed over squares.
#[derive(Clone, Copy, Default)]
struct Tensor {
    xx: f64,
    yy: f64,
    xy: f64,
}

impl Tensor {
    fn of(sums: &Sums) -> Tensor {
        Tensor {
            xx: f64::from(sums.xx),
            yy: f64::from(sums.yy),
            xy: f64::from(sums.xy),
        }
    }

    fn add(&mut self, other: &Tensor) {
        self.xx += other.xx;
        self.yy += other.yy;
        self.xy += other.xy;
    }

    fn scaled(&self, by: f64) -> Tensor {
        Tensor {
            xx: self.xx * by,
            yy: self.yy * by,
            xy: self.xy * by,
        }
    }

    /// The larger eigenvalue and the coherence, `r / (Jxx + Jyy)`.
    fn eigen(&self) -> (f64, f64) {
        let trace = self.xx + self.yy;
        let r = (self.xx - self.yy).hypot(2.0 * self.xy);
        let coherence = if trace > 0.0 { r / trace } else { 0.0 };
        ((trace + r) / 2.0, coherence)
    }

    /// The direction of the gradient, across the bars, in degrees from -90 to 90.
    fn direction(&self) -> f64 {
        (0.5 * (2.0 * self.xy).atan2(self.xx - self.yy)).to_degrees()
    }
}

/// How far apart two directions are, in degrees: a direction is the same turned by a half.
fn apart(one: f64, other: f64) -> f64 {
    let off = (one - other).abs() % 180.0;
    off.min(180.0 - off)
}

/// A square that may be a part of a code: its column and row on the grid of squares.
#[derive(Clone, Copy)]
struct Square {
    at: [u32; 2],
    tensor: Tensor,
    /// The edges across it.
    edges: f64,
    /// Coherent but under the density: a square at a code's end that the code covers in part.
    /// It counts only beside a square of a zone, across its bars.
    weak: bool,
    /// Whether it has the full density.
    full: bool,
    /// Whether it counts for a turned zone alone, by its looser bounds: half the density, or the
    /// agreement of sums of pixels.
    loose: bool,
}

/// What the zones of an area give.
#[derive(Default)]
pub(crate) struct Zones {
    /// The places of those that may hold a code read straight.
    pub places: Vec<Place>,
    /// Those at an angle.
    pub turned: Vec<Turned>,
    /// Those at an angle that are candidates only where their upright bits show a code.
    pub asked: Vec<Asked>,
}

/// A zone at an angle with few squares at the full density: a coarse code, or a table's rules.
pub(crate) struct Asked {
    pub zone: Turned,
    /// Whether its squares without the loose ones make a zone alone.
    pub firm: bool,
}

/// Squares of one direction, joined.
struct Zone {
    squares: Vec<usize>,
    tensor: Tensor,
    /// `[x0, y0, x1, y1]` in squares, the last ones in.
    rect: [u32; 4],
}

/// The side of a square at `mm` pixels a millimeter, in pixels.
pub(crate) fn side(mm: f64) -> u32 {
    let cells = ((SQUARE * mm / f64::from(CELL)).round() as u32).max(2);
    cells * CELL
}

/// The zones of the area, `found` its codes and matrix codes so far. `None`: stopped.
pub(crate) fn zones(field: &Field<'_>, found: &Answer, stop: &dyn Fn() -> bool) -> Option<Zones> {
    let side = side(field.mm);
    let (squares, aslant) = squares(field, found, side, stop)?;
    let mut zones = join(&squares);
    ends(&squares, &mut zones);
    let mut out = Zones::default();
    // The squares of the zones at an angle, joined again with those by Scharr's kernel: a code at
    // an angle near 45° has squares of both. With them the weak ones at an angle that no zone took.
    let mut aslant = aslant;
    let mut free = vec![true; squares.len()];
    for zone in &zones {
        for index in &zone.squares {
            if let Some(free) = free.get_mut(*index) {
                *free = false;
            }
        }
        if near_quarter(zone.tensor.direction()) {
            out.places.extend(place(field, &squares, zone, side));
            continue;
        }
        let taken = zone.squares.iter().filter_map(|index| squares.get(*index));
        aslant.extend(taken.map(|square| Square {
            weak: false,
            ..*square
        }));
    }
    let weak = (squares.iter().zip(&free))
        .filter(|(square, free)| **free && square.weak && !near_quarter(square.tensor.direction()));
    aslant.extend(weak.map(|(square, _)| Square {
        weak: false,
        loose: true,
        ..*square
    }));
    for zone in &join(&aslant) {
        if near_quarter(zone.tensor.direction()) {
            continue;
        }
        let Some(whole) = turned(field, &aslant, zone, side) else {
            continue;
        };
        let of = |index: &usize| aslant.get(*index);
        let full = zone.squares.iter().filter_map(of).filter(|one| one.full);
        if full.count() * FULL >= zone.squares.len() {
            out.turned.push(whole);
            continue;
        }
        let mut firm: Option<Zone> = None;
        for index in &zone.squares {
            let Some(square) = of(index).filter(|square| !square.loose) else {
                continue;
            };
            firm.get_or_insert_with(|| Zone::at(square.at))
                .add(*index, square);
        }
        let firm = firm.is_some_and(|zone| {
            !near_quarter(zone.tensor.direction()) && turned(field, &aslant, &zone, side).is_some()
        });
        out.asked.push(Asked { zone: whole, firm });
    }
    Some(out)
}

/// Whether a direction lies within `STRAIGHT` of upright or of a quarter turn.
fn near_quarter(direction: f64) -> bool {
    let direction = direction.abs();
    direction <= STRAIGHT || direction >= 90.0 - STRAIGHT
}

/// The squares of the area that pass the cascade, on the page's grid of squares of `side` pixels;
/// and those that fail the coherence of the windows of 2 × 2 and pass by Scharr's kernel, on the
/// pixels or on their sums, beyond `STRAIGHT` from a quarter turn.
fn squares(
    field: &Field<'_>,
    found: &Answer,
    side: u32,
    stop: &dyn Fn() -> bool,
) -> Option<(Vec<Square>, Vec<Square>)> {
    let [x0, y0, x1, y1] = field.area;
    let (columns, rows) = (x0.div_ceil(side)..x1 / side, y0.div_ceil(side)..y1 / side);
    // A square wholly within the frame of a code, or of a reading in doubt, widened by one square
    // has its answer: so has every square that meets the frame.
    // By its corners: a straight reading at a slant holds no square, for its zone is read turned.
    let by = f64::from(side);
    let frames: Vec<[[f64; 2]; 4]> = found
        .codes
        .iter()
        .chain(found.places.iter().filter_map(|place| place.read.as_ref()))
        .filter(|code| slant(&code.corners) <= STRAIGHT)
        .map(add_on_corners)
        .collect();
    let windows = f64::from(side - 1);
    // λ1 is at most 4 (H + V), so a square under `floor` has too few edges whatever its tensor:
    // for the two rows' differences p and q of a window, (p + q)² ≤ 2p² + 2q² gives Jxx ≤ 4H, so
    // too Jyy ≤ 4V, and λ1 ≤ Jxx + Jyy. Between `floor` and `least` a square is weak.
    let least = 4.0 * windows * windows * DENSE / field.mm;
    let floor = least * FLOOR;
    let (mut out, mut aslant) = (Vec::new(), Vec::new());
    if columns.is_empty() {
        return Some((out, aslant));
    }
    let first = columns.start * side / 64;
    let words = (columns.end * side + 1) / 64 + 1 - first;
    let mut band = Band {
        words: vec![0; words as usize * (side as usize + 1)],
        stride: words as usize,
    };
    let from = columns.start * side;
    let mut smooth = Smooth::new((columns.end * side - from) as usize, side as usize);
    for row in rows {
        // A band at a time: the stop flag is asked at each.
        if stop() {
            return None;
        }
        let top = row * side;
        let (mut filled, mut smoothed) = (false, false);
        for column in columns.clone() {
            let left = column * side;
            let rect = [left, top, left + side, top + side];
            let pixels = rect.map(f64::from);
            // Stage 0: on even tiles of one color nothing changes.
            if !field.bits.drawn(pixels) || field.bits.even(rect) {
                continue;
            }
            let [u0, v0, u1, v1] = pixels;
            let held = |frame: &[[f64; 2]; 4]| {
                [[u0, v0], [u1, v0], [u0, v1], [u1, v1]]
                    .into_iter()
                    .all(|corner| within(frame, by, corner))
            };
            if frames.iter().any(held) {
                continue;
            }
            if !filled {
                band.fill(field.bits, top, first, side);
                filled = true;
            }
            let x = left - first * 64;
            // Stage 1: the neighbors that differ bound the tensor from above.
            let (h, v) = band.differ(x, side);
            if 4.0 * f64::from(h + v) < floor {
                continue;
            }
            // Stage 2: the tensor itself.
            let tensor = Tensor::of(&band.tensor(x, side));
            let (lambda, coherence) = tensor.eigen();
            if coherence < COHERENT {
                // Stage 3, for a turned zone alone: the tensor by Scharr's kernel.
                let tensor = scharr(field.bits, [left, top], side);
                let (lambda, coherence) = tensor.eigen();
                let at_angle = |coherence: f64, tensor: &Tensor| {
                    coherence >= TURNED && !near_quarter(tensor.direction())
                };
                let square = Square {
                    at: [column, row],
                    tensor,
                    edges: lambda / (4.0 * windows),
                    weak: false,
                    full: lambda >= least,
                    loose: false,
                };
                if lambda >= least && at_angle(coherence, &tensor) {
                    aslant.push(square);
                    continue;
                }
                // Stage 4: the direction and its agreement on the sums of pixels, the density on
                // the pixels still.
                if lambda < floor {
                    continue;
                }
                if !smoothed {
                    smooth.fill(field.bits, [from, top]);
                    smoothed = true;
                }
                let tensor = smooth.tensor((left - from) as usize);
                let (over, coherence) = tensor.eigen();
                if at_angle(coherence, &tensor) {
                    aslant.push(Square {
                        // In the measure of the pixels, for the sum over a zone.
                        tensor: tensor.scaled(lambda / over),
                        loose: true,
                        ..square
                    });
                }
                continue;
            }
            if lambda < floor {
                continue;
            }
            out.push(Square {
                at: [column, row],
                tensor,
                edges: lambda / (4.0 * windows),
                weak: lambda < least,
                full: lambda >= least,
                loose: false,
            });
        }
    }
    Some((out, aslant))
}

/// The pixels `x..x + count` of a row, `count` at most 63, the first the lowest bit; beyond the
/// page light.
fn pixels(bits: &Bits, row: i64, x: i64, count: u32) -> u64 {
    let Ok(row) = u32::try_from(row) else {
        return 0;
    };
    let start = x.max(0) as u32;
    let lead = (i64::from(start) - x) as u32;
    let mut words = [0u64; 2];
    bits.words(row, start / 64, &mut words);
    let shift = start % 64;
    let [one, next] = words;
    let value = if shift == 0 {
        one
    } else {
        (one >> shift) | (next << (64 - shift))
    };
    (value << lead) & low(count)
}

/// The gradient of Scharr's kernel at the middle of a neighborhood of 3 × 3 pixels given by its
/// rows' bits from the left, the top row lowest: `gx` the right column less the left one, `gy` the
/// bottom row less the top one, weighed 3, 10, 3.
fn gradient(index: u64) -> (i64, i64) {
    let bit = |at: u64| ((index >> at) & 1) as i64;
    let gx = 3 * (bit(2) - bit(0)) + 10 * (bit(5) - bit(3)) + 3 * (bit(8) - bit(6));
    let gy = 3 * (bit(6) - bit(0)) + 10 * (bit(7) - bit(1)) + 3 * (bit(8) - bit(2));
    (gx, gy)
}

/// The structure tensor of the square of `side` pixels at `[x, y]` by Scharr's kernel, at the
/// scale of the windows of 2 × 2.
fn scharr(bits: &Bits, [x, y]: [u32; 2], side: u32) -> Tensor {
    let (x, y) = (i64::from(x), i64::from(y));
    let rows: Vec<u64> = (y - 1..=y + i64::from(side))
        .map(|row| pixels(bits, row, x - 1, side + 2))
        .collect();
    let (mut xx, mut yy, mut xy) = (0i64, 0i64, 0i64);
    for three in rows.windows(3) {
        let [top, middle, bottom] = [0, 1, 2].map(|at| three.get(at).copied().unwrap_or(0));
        for at in 0..side {
            let index =
                ((top >> at) & 7) | (((middle >> at) & 7) << 3) | (((bottom >> at) & 7) << 6);
            let (gx, gy) = gradient(index);
            xx += gx * gx;
            yy += gy * gy;
            xy += gx * gy;
        }
    }
    Tensor {
        xx: xx as f64 / SCHARR,
        yy: yy as f64 / SCHARR,
        xy: xy as f64 / SCHARR,
    }
}

/// The eight bits of a byte as bytes of 0 and 1, the lowest first.
fn spread(byte: u8) -> [u8; 8] {
    // Its copies, each with one bit of its own; a byte that is not 0 gives its highest bit.
    let own = (u64::from(byte) * 0x0101_0101_0101_0101) & 0x8040_2010_0804_0201;
    (((own + 0x7F7F_7F7F_7F7F_7F7F) >> 7) & 0x0101_0101_0101_0101).to_le_bytes()
}

/// The sums of `SMOOTH` × `SMOOTH` pixels about every pixel of one row of squares and about those
/// around it, a pixel each way, for Scharr's kernel on them: run down the columns and along the
/// rows, all squares of the row at once.
struct Smooth {
    /// The pixels across and down, a pixel more on either side.
    wide: usize,
    high: usize,
    /// Row by row.
    sums: Vec<u8>,
    /// The pixels the sums reach, the last `SMOOTH` rows of them in turn, and their sums down each
    /// column.
    rows: Vec<u8>,
    down: Vec<u8>,
}

impl Smooth {
    /// Of a row of squares of `side` pixels, `wide` pixels long.
    fn new(wide: usize, side: usize) -> Smooth {
        let (wide, high) = (wide + 2, side + 2);
        let reach = wide + SMOOTH - 1;
        Smooth {
            wide,
            high,
            sums: vec![0; wide * high],
            rows: vec![0; reach * SMOOTH],
            down: vec![0; reach],
        }
    }

    /// The sums of the row of squares whose first pixel is `[x, y]`.
    fn fill(&mut self, bits: &Bits, [x, y]: [u32; 2]) {
        let half = (SMOOTH / 2) as i64;
        let reach = self.down.len();
        let (left, top) = (i64::from(x) - 1 - half, i64::from(y) - 1 - half);
        self.rows.fill(0);
        self.down.fill(0);
        for row in 0..self.high + SMOOTH - 1 {
            let from = (row % SMOOTH) * reach;
            let Some(line) = self.rows.get_mut(from..from + reach) else {
                continue;
            };
            for (down, old) in self.down.iter_mut().zip(line.iter()) {
                *down -= old;
            }
            for (at, many) in line.chunks_mut(56).enumerate() {
                let bits = pixels(bits, top + row as i64, left + 56 * at as i64, 56);
                let (eights, rest) = many.as_chunks_mut();
                let mut bytes = bits.to_le_bytes().into_iter().map(spread);
                for (eight, of) in eights.iter_mut().zip(&mut bytes) {
                    *eight = of;
                }
                for (pixel, one) in rest.iter_mut().zip(bytes.next().into_iter().flatten()) {
                    *pixel = one;
                }
            }
            for (down, new) in self.down.iter_mut().zip(line.iter()) {
                *down += new;
            }
            let Some(done) = (row + 1).checked_sub(SMOOTH) else {
                continue;
            };
            let out = self.sums.get_mut(done * self.wide..(done + 1) * self.wide);
            let out = out.unwrap_or_default();
            out.fill(0);
            // A pass for each of the `SMOOTH` columns: the compiler takes 16 pixels at once.
            for shift in 0..SMOOTH {
                let down = self.down.get(shift..).unwrap_or_default();
                for (out, down) in out.iter_mut().zip(down) {
                    *out += down;
                }
            }
        }
    }

    /// The structure tensor by Scharr's kernel on the sums of the square `x` pixels along.
    fn tensor(&self, x: usize) -> Tensor {
        let side = self.high - 2;
        // The columns left, at and right of every pixel of a row.
        let line = |row: usize| {
            [0, 1, 2].map(|shift| {
                let from = row * self.wide + x + shift;
                self.sums.get(from..from + side).unwrap_or_default()
            })
        };
        let (mut xx, mut yy, mut xy) = (0i64, 0i64, 0i64);
        for row in 0..side {
            let ([a0, a1, a2], [b0, _, b2], [c0, c1, c2]) =
                (line(row), line(row + 1), line(row + 2));
            // Of one row they fit 32 bits: a gradient is at most 16 times the sum of a window.
            let (mut own_xx, mut own_yy, mut own_xy) = (0i32, 0i32, 0i32);
            let top = a0.iter().zip(a1).zip(a2);
            let foot = c0.iter().zip(c1).zip(c2);
            for ((((a0, a1), a2), (b0, b2)), ((c0, c1), c2)) in top.zip(b0.iter().zip(b2)).zip(foot)
            {
                let less = |one: &u8, other: &u8| i32::from(*one) - i32::from(*other);
                let gx = 3 * (less(a2, a0) + less(c2, c0)) + 10 * less(b2, b0);
                let gy = 3 * (less(c0, a0) + less(c2, a2)) + 10 * less(c1, a1);
                own_xx += gx * gx;
                own_yy += gy * gy;
                own_xy += gx * gy;
            }
            xx += i64::from(own_xx);
            yy += i64::from(own_yy);
            xy += i64::from(own_xy);
        }
        Tensor {
            xx: xx as f64,
            yy: yy as f64,
            xy: xy as f64,
        }
    }
}

/// The sums of `SMOOTH` × `SMOOTH` pixels about the pixels of the square of `side` pixels at
/// `[x, y]` and about those around it, row by row.
#[cfg(test)]
pub(crate) fn smooth(bits: &Bits, at: [u32; 2], side: u32) -> Vec<u8> {
    let mut smooth = Smooth::new(side as usize, side as usize);
    smooth.fill(bits, at);
    smooth.sums
}

/// The squares joined: neighbors on the grid of one direction, then zones of one direction whose
/// rectangles, each grown by a square, touch or overlap. In a code of 0.13 mm a square where many
/// spaces closed fails, and the code would fall in two parts, neither read.
fn join(squares: &[Square]) -> Vec<Zone> {
    let at: HashMap<[u32; 2], usize> = squares
        .iter()
        .enumerate()
        .filter(|(_, square)| !square.weak)
        .map(|(index, square)| (square.at, index))
        .collect();
    let mut taken = vec![false; squares.len()];
    let mut zones: Vec<Zone> = Vec::new();
    for (start, square) in squares.iter().enumerate() {
        if square.weak || taken.get(start).copied().unwrap_or(true) {
            continue;
        }
        let mut zone = Zone::at(square.at);
        let mut open = vec![start];
        if let Some(taken) = taken.get_mut(start) {
            *taken = true;
        }
        while let Some(index) = open.pop() {
            let Some(here) = squares.get(index) else {
                continue;
            };
            zone.add(index, here);
            let [column, row] = here.at;
            let neighbors = [
                column.checked_sub(1).map(|left| [left, row]),
                Some([column + 1, row]),
                row.checked_sub(1).map(|up| [column, up]),
                Some([column, row + 1]),
            ];
            for next in neighbors.into_iter().flatten() {
                let Some(&other) = at.get(&next) else {
                    continue;
                };
                let (Some(seen), Some(there)) = (taken.get_mut(other), squares.get(other)) else {
                    continue;
                };
                if !*seen && apart(here.tensor.direction(), there.tensor.direction()) <= ALIKE {
                    *seen = true;
                    open.push(other);
                }
            }
        }
        zones.push(zone);
    }
    // Zones of one direction that touch, grown by a square: until none is left.
    loop {
        let mut joined = false;
        zones.sort_by_key(|zone| zone.rect[0]);
        let mut index = 0;
        while index < zones.len() {
            let mut other = index + 1;
            while let (Some(one), Some(next)) = (zones.get(index), zones.get(other)) {
                // Grown by a square, `[x0 - 1, x1 + 2]` in squares: they touch two squares apart.
                if next.rect[0] > one.rect[2] + 3 {
                    break;
                }
                let touch = next.rect[1] <= one.rect[3] + 3 && one.rect[1] <= next.rect[3] + 3;
                if touch && apart(one.tensor.direction(), next.tensor.direction()) <= ALIKE {
                    let next = zones.swap_remove(other);
                    if let Some(one) = zones.get_mut(index) {
                        one.take(next);
                    }
                    joined = true;
                    // Its rectangle has grown: ask all again.
                    other = index + 1;
                    if let Some(rest) = zones.get_mut(other..) {
                        rest.sort_by_key(|zone| zone.rect[0]);
                    }
                } else {
                    other += 1;
                }
            }
            index += 1;
        }
        if !joined {
            return zones;
        }
    }
}

/// The weak squares beside a zone's squares across its bars, of their direction, taken into it:
/// a code of 0.13 mm whose end squares the code covers in part keeps too few edges a position
/// without them. Across alone, so
/// they add no position along the bars; one zone each; they join nothing.
fn ends(squares: &[Square], zones: &mut [Zone]) {
    let mut weak: HashMap<[u32; 2], usize> = squares
        .iter()
        .enumerate()
        .filter(|(_, square)| square.weak)
        .map(|(index, square)| (square.at, index))
        .collect();
    for zone in zones {
        // The gradient along a row: the bars upright, their neighbors across left and right.
        let upright = zone.tensor.direction().abs() < 45.0;
        let strong = zone.squares.clone();
        for index in strong {
            let Some(here) = squares.get(index) else {
                continue;
            };
            let [column, row] = here.at;
            let across = if upright {
                [
                    column.checked_sub(1).map(|left| [left, row]),
                    Some([column + 1, row]),
                ]
            } else {
                [
                    row.checked_sub(1).map(|up| [column, up]),
                    Some([column, row + 1]),
                ]
            };
            for next in across.into_iter().flatten() {
                let Some(&other) = weak.get(&next) else {
                    continue;
                };
                let Some(there) = squares.get(other) else {
                    continue;
                };
                if apart(here.tensor.direction(), there.tensor.direction()) <= ALIKE {
                    weak.remove(&next);
                    zone.add(other, there);
                }
            }
        }
    }
}

impl Zone {
    /// One of no square yet, to begin at `[column, row]`.
    fn at([column, row]: [u32; 2]) -> Zone {
        Zone {
            squares: Vec::new(),
            tensor: Tensor::default(),
            rect: [column, row, column, row],
        }
    }

    fn add(&mut self, index: usize, square: &Square) {
        let [column, row] = square.at;
        self.squares.push(index);
        self.tensor.add(&square.tensor);
        let [x0, y0, x1, y1] = &mut self.rect;
        *x0 = (*x0).min(column);
        *y0 = (*y0).min(row);
        *x1 = (*x1).max(column);
        *y1 = (*y1).max(row);
    }

    fn take(&mut self, other: Zone) {
        self.squares.extend(other.squares);
        self.tensor.add(&other.tensor);
        let ([x0, y0, x1, y1], [u0, v0, u1, v1]) = (&mut self.rect, other.rect);
        *x0 = (*x0).min(u0);
        *y0 = (*y0).min(v0);
        *x1 = (*x1).max(u1);
        *y1 = (*y1).max(v1);
    }
}

/// The place of a zone within `STRAIGHT` of a quarter turn that may hold a code read by the lines,
/// its rectangle grown by a square.
fn place(field: &Field<'_>, squares: &[Square], zone: &Zone, side: u32) -> Option<Place> {
    let direction = zone.tensor.direction().abs();
    // The gradient across: the bars stand upright when it lies along a row.
    let upright = direction <= STRAIGHT;
    let [x0, y0, x1, y1] = zone.rect;
    let pixels = [x0 * side, y0 * side, (x1 + 1) * side, (y1 + 1) * side];
    let by = f64::from(side);
    let [u0, v0, u1, v1] = pixels.map(f64::from);
    let grown = [u0 - by, v0 - by, u1 + by, v1 + by];
    if (grown[2] - grown[0]) * (grown[3] - grown[1]) > LARGEST * field.mm * field.mm {
        return None;
    }
    // The edges across, over the positions along the bars that hold a square.
    let mut along: Vec<u32> = zone
        .squares
        .iter()
        .filter_map(|index| squares.get(*index))
        .map(|square| {
            let [column, row] = square.at;
            if upright { row } else { column }
        })
        .collect();
    along.sort_unstable();
    along.dedup();
    let edges: f64 = zone
        .squares
        .iter()
        .filter_map(|index| squares.get(*index))
        .map(|square| square.edges)
        .sum();
    if edges < EDGES * along.len() as f64 {
        return None;
    }
    // A comb of equal lines: the line across at the middle of the zone's length along the bars.
    let (line, from, to) = if upright {
        ((pixels[1] + pixels[3]) / 2, pixels[0], pixels[2])
    } else {
        ((pixels[0] + pixels[2]) / 2, pixels[1], pixels[3])
    };
    let stretches = field.bits.line(!upright, line, from, to);
    if no_code(&stretches, f64::from(to - from) / field.mm) {
        return None;
    }
    let long = if upright { v1 - v0 } else { u1 - u0 };
    Some(Place::straight(
        grown,
        None,
        crate::find::AGAIN,
        long >= TOLD * field.mm,
    ))
}

/// Whether the line across a zone, `across` millimeters long, holds no code: a comb of equal
/// lines, or finer than any code.
///
pub(crate) fn no_code(stretches: &[Stretch], across: f64) -> bool {
    let middle = stretches.iter().max_by_key(|stretch| stretch.edges.len());
    let inner =
        middle.and_then(|stretch| stretch.edges.get(1..stretch.edges.len().saturating_sub(1)));
    if inner.is_some_and(|edges| edges.len() >= EDGES as usize && look::comb(edges)) {
        return true;
    }
    // Finer than any code: more edges on that line than a code of the least module can have.
    inner.is_some_and(|edges| edges.len() as f64 > across / MODULE)
}

/// A zone beyond `STRAIGHT` from a quarter turn: its squares along its direction, grown by a
/// square, as a straight zone's place. The line across is asked in the upright bits
/// (`find::read_turned`).
fn turned(field: &Field<'_>, squares: &[Square], zone: &Zone, side: u32) -> Option<Turned> {
    let turn = zone.tensor.direction();
    let (across, down) = crate::upright::ways(turn);
    let side = f64::from(side);
    let mut along: Vec<i64> = Vec::new();
    let mut edges = 0.0;
    let mut points = Vec::new();
    for square in zone.squares.iter().filter_map(|index| squares.get(*index)) {
        let [column, row] = square.at.map(|at| f64::from(at) * side);
        for [x, y] in [[0.0, 0.0], [side, 0.0], [0.0, side], [side, side]] {
            points.push([column + x, row + y]);
        }
        let middle = [column + side / 2.0, row + side / 2.0];
        along.push(((middle[0] * down[0] + middle[1] * down[1]) / side).round() as i64);
        edges += square.edges;
    }
    let (low, high) = crate::upright::extents(points, [across, down]);
    along.sort_unstable();
    along.dedup();
    if edges < EDGES * along.len() as f64 {
        return None;
    }
    let [wide, long] = [high[0] - low[0], high[1] - low[1]];
    if (wide + 2.0 * side) * (long + 2.0 * side) > LARGEST * field.mm * field.mm {
        return None;
    }
    // Across its bars by a quarter of its length, two squares at least: at 45° a square met by the
    // code's end aslant fails the density, and one square left the end of an EAN-13 at 135° 0.7 mm
    // short of `EDGE`; a code of 0.4 mm has 1.6 edges a millimeter, near `DENSE`, and its zone
    // missed 15 pixels of its 449.
    let more = (2.0 * side).max(wide / 4.0);
    let [u0, v0, u1, v1] = [low[0] - more, low[1] - side, high[0] + more, high[1] + side];
    let corners = crate::square([u0, v0, u1, v1])
        .map(|[u, v]| [u * across[0] + v * down[0], u * across[1] + v * down[1]]);
    Some(Turned {
        corners,
        turn: turn.rem_euclid(180.0),
        matrix: false,
    })
}

/// The sums of the square of `side` pixels at `[x, y]`, word by word.
#[cfg(test)]
pub(crate) fn sums(bits: &Bits, [x, y]: [u32; 2], side: u32) -> Sums {
    let first = x / 64;
    let words = (x + side + 1) / 64 + 1 - first;
    let mut band = Band {
        words: vec![0; words as usize * (side as usize + 1)],
        stride: words as usize,
    };
    band.fill(bits, y, first, side);
    let (h, v) = band.differ(x - first * 64, side);
    Sums {
        h,
        v,
        ..band.tensor(x - first * 64, side)
    }
}

/// The pixel rows of one row of squares and the row under it, as words of 64 pixels.
struct Band {
    words: Vec<u64>,
    /// The words of a row.
    stride: usize,
}

/// The lowest `count` bits.
fn low(count: u32) -> u64 {
    if count >= 64 { !0 } else { (1u64 << count) - 1 }
}

impl Band {
    /// The rows `top..=top + side`, from the word `first` of the page's rows on.
    fn fill(&mut self, bits: &Bits, top: u32, first: u32, side: u32) {
        for (row, words) in self
            .words
            .chunks_mut(self.stride)
            .enumerate()
            .take(side as usize + 1)
        {
            bits.words(top + row as u32, first, words);
        }
    }

    /// The pixels `x..x + count` of the row, `count` at most 64, the first the lowest bit.
    fn take(&self, row: u32, x: u32, count: u32) -> u64 {
        let at = row as usize * self.stride + (x / 64) as usize;
        let word = |index: usize| self.words.get(index).copied().unwrap_or(0);
        let shift = x % 64;
        let high = if shift == 0 {
            0
        } else {
            word(at + 1) << (64 - shift)
        };
        ((word(at) >> shift) | high) & low(count)
    }

    /// `H` and `V` of the square at `x`: the pairs whose left or upper pixel it holds, those that
    /// reach into the next square included.
    fn differ(&self, x: u32, side: u32) -> (u32, u32) {
        let (mut h, mut v) = (0, 0);
        let all = low(side);
        for row in 0..side {
            let here = self.take(row, x, side + 1);
            let under = self.take(row + 1, x, side);
            h += ((here ^ (here >> 1)) & all).count_ones();
            v += ((here ^ under) & all).count_ones();
        }
        (h, v)
    }

    /// The tensor of the square at `x` over its windows of 2 × 2 pixels `a b / c d` that lie in
    /// it: `gx = (b + d) − (a + c)`, `gy = (c + d) − (a + b)`. Each value is the count of the
    /// windows whose bits make it: `gx²` is 4 where both rows step up, or both down, and 1 where
    /// one row steps; `gx·gy` is ±1 where one pixel differs from the three others, +1 when it is
    /// `a` or `d`, and 0 elsewhere.
    fn tensor(&self, x: u32, side: u32) -> Sums {
        let mut sums = Sums::default();
        let inside = low(side - 1);
        for row in 0..side - 1 {
            let (top, foot) = (self.take(row, x, side), self.take(row + 1, x, side));
            let (a, b) = (top & inside, (top >> 1) & inside);
            let (c, d) = (foot & inside, (foot >> 1) & inside);
            let both = |one: u64, other: u64| (one & other & inside).count_ones();
            // One pixel apart from the three others, or one set alone.
            let odd = a ^ b ^ c ^ d;
            // Across, b - a and d - c; down, c - a and d - b.
            sums.xx += 4 * (both(b & !a, d & !c) + both(a & !b, c & !d)) + odd.count_ones();
            sums.yy += 4 * (both(c & !a, d & !b) + both(a & !c, b & !d)) + odd.count_ones();
            let (diagonal, other) = ((odd & (a ^ d)).count_ones(), (odd & (b ^ c)).count_ones());
            sums.xy += diagonal as i32 - other as i32;
        }
        sums
    }
}
