//! The test of a pixel: how far the values of two plates lie from each other when an edge may move a little.
//!
//! For plates A and B, a pixel p and the square N of `2r + 1` pixels round it, `range(A, B)` is the greater of how far
//! A(p) lies outside the least and the greatest of B in N, and B(p) outside those of A. The strength is the lesser of
//! `range(A, B)` and `range(mean A, mean B)`, the mean over 3 x 3 pixels. The first forgives an edge and a stroke of 2 px
//! or more on a shifted grid, for they have a pixel of full value in both files; the second a thinner stroke, which has
//! none. With `r = 0` the first alone counts.

use crate::lab::{decoded, delta_e};
use crate::settings::{MAX_TOLERANCE, of_delta};
use crate::sheet::Fault;

/// The test for one tolerance, with its room for the windows, so that a job asks for memory once.
#[derive(Debug, Default)]
pub struct Kernel {
    tolerance: usize,
    strengths: Vec<u8>,
    bytes: Bounds<u8>,
    sums: [Vec<u16>; 2],
    means: Bounds<u16>,
    lines: Vec<u16>,
    planes: [Planes; 3],
}

/// The room of one plane of a color.
#[derive(Debug, Default)]
struct Planes {
    bytes: Bounds<u8>,
    sums: [Vec<u16>; 2],
    means: Bounds<u16>,
}

/// What the test of a window found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tested<'a> {
    /// The strength of each pixel, rows from the top; none where every pixel is under the floor.
    pub strengths: Option<&'a [u8]>,
    /// The pixels whose two values differ by the floor or more while their strength is under it.
    pub forgiven: u32,
}

impl Kernel {
    pub fn new(tolerance: u32) -> Result<Self, Fault> {
        if tolerance > MAX_TOLERANCE {
            return Err(Fault::Value);
        }
        Ok(Self {
            tolerance: tolerance as usize,
            ..Self::default()
        })
    }

    /// The pixels a window needs beyond the tested ones on each side: the tolerance's and one for the mean.
    pub fn margin(&self) -> usize {
        margin(self.tolerance)
    }

    /// Tests `w` x `h` pixels of two plates. Each window has the margin round them, rows from the top.
    pub fn test(
        &mut self,
        a: &[u8],
        b: &[u8],
        (w, h): (usize, usize),
        floor: u8,
    ) -> Result<Tested<'_>, Fault> {
        let (r, m) = (self.tolerance, self.margin());
        let area = Area::new(w, h, m).ok_or(Fault::Tile)?;
        if a.len() != area.len || b.len() != area.len {
            return Err(Fault::Tile);
        }
        let same = Tested {
            strengths: None,
            forgiven: 0,
        };
        if a == b {
            return Ok(same);
        }
        self.strengths.clear();
        self.strengths.resize(w * h, 0);
        self.bytes.beyond(
            a,
            b,
            area,
            r,
            |out: &mut u8, v| *out = v,
            &mut self.strengths,
        );
        if r > 0 && self.strengths.iter().fold(0, |m, &v| v.max(m)) >= floor {
            // The sums reach the tolerance beyond the tested pixels.
            let [sums_a, sums_b] = &mut self.sums;
            sum(a, area.width, &mut self.lines, sums_a);
            sum(b, area.width, &mut self.lines, sums_b);
            let inner = Area::new(w, h, r).ok_or(Fault::Tile)?;
            let lesser = |out: &mut u8, v: u16| *out = (*out).min(((v + 4) / 9) as u8);
            self.means
                .beyond(sums_a, sums_b, inner, r, lesser, &mut self.strengths);
        }
        let mut forgiven = 0;
        for (y, line) in self.strengths.chunks_exact(w).enumerate() {
            let pairs = area.row(a, y).iter().zip(area.row(b, y)).zip(line);
            forgiven += pairs
                .map(|((a, b), &s)| u32::from(a.abs_diff(*b) >= floor && s < floor))
                .sum::<u32>();
        }
        let any = self.strengths.iter().fold(0, |m, &v| v.max(m)) >= floor;
        Ok(Tested {
            strengths: any.then_some(&self.strengths),
            forgiven,
        })
    }

    /// Tests `w` x `h` pixels of two pages by color, three planes at once: how far A(p) lies from the nearest point of
    /// the box of B's ranges, in half steps of a Delta E.
    pub fn test_color(
        &mut self,
        a: [&[u8]; 3],
        b: [&[u8]; 3],
        (w, h): (usize, usize),
        floor: u8,
    ) -> Result<Tested<'_>, Fault> {
        let (r, m) = (self.tolerance, self.margin());
        let (area, inner) = (
            Area::new(w, h, m).ok_or(Fault::Tile)?,
            Area::new(w, h, r).ok_or(Fault::Tile)?,
        );
        if a.iter().chain(&b).any(|plane| plane.len() != area.len) {
            return Err(Fault::Tile);
        }
        self.strengths.clear();
        self.strengths.resize(w * h, 0);
        let mut forgiven = 0;
        if a != b {
            for ((room, a), b) in self.planes.iter_mut().zip(a).zip(b) {
                room.bytes.fill(a, b, area, r);
                if r > 0 {
                    let [sums_a, sums_b] = &mut room.sums;
                    sum(a, area.width, &mut self.lines, sums_a);
                    sum(b, area.width, &mut self.lines, sums_b);
                    room.means.fill(sums_a, sums_b, inner, r);
                }
            }
            for (n, strength) in self.strengths.iter_mut().enumerate() {
                let (x, y) = (n % w, n / w);
                let value = |plane: &&[u8]| area.row(plane, y).get(x).copied().unwrap_or(0);
                let (at_a, at_b) = (a.each_ref().map(value), b.each_ref().map(value));
                if at_a == at_b {
                    continue;
                }
                let planes = self.planes.each_ref();
                let mut values = at_a.into_iter().zip(at_b);
                let bytes = planes.map(|p| {
                    let (a, b) = values.next().unwrap_or((0, 0));
                    p.bytes.at(a, b, n)
                });
                *strength = beyond_color(bytes, 1.0);
                if r > 0 && *strength >= floor {
                    let mean = |sums: &Vec<u16>| inner.row(sums, y).get(x).copied().unwrap_or(0);
                    let means = planes.map(|p| {
                        let [sums_a, sums_b] = &p.sums;
                        p.means.at(mean(sums_a), mean(sums_b), n)
                    });
                    *strength = beyond_color(means, 9.0).min(*strength);
                }
                if *strength < floor {
                    let [one, other] = [at_a, at_b].map(|v| decoded(v.map(f64::from)));
                    forgiven += u32::from(of_delta(delta_e(one, other)) >= floor);
                }
            }
        }
        let any = self.strengths.iter().any(|&s| s >= floor);
        Ok(Tested {
            strengths: any.then_some(&self.strengths),
            forgiven,
        })
    }
}

/// A plane at a pixel: the values of the two files, each with the least and the greatest of its square.
type Near = [[f64; 3]; 2];

/// The greater of how far each color lies from the nearest point of the other's box, as a strength.
fn beyond_color(planes: [Near; 3], times: f64) -> u8 {
    let part = |side: usize, n: usize| {
        planes.map(|p| p.get(side).and_then(|v| v.get(n)).copied().unwrap_or(0.0) / times)
    };
    let far = |one: usize, other: usize| {
        let color = part(one, 0);
        let (low, high) = (part(other, 1), part(other, 2));
        let mut nearest = color;
        for (v, (low, high)) in nearest.iter_mut().zip(low.into_iter().zip(high)) {
            *v = v.max(low).min(high);
        }
        if nearest == color {
            0
        } else {
            of_delta(delta_e(decoded(color), decoded(nearest)))
        }
    };
    far(0, 1).max(far(1, 0))
}

pub(crate) fn margin(tolerance: usize) -> usize {
    if tolerance == 0 { 0 } else { tolerance + 1 }
}

/// A window of `w` x `h` pixels with a margin round them.
#[derive(Debug, Clone, Copy)]
struct Area {
    w: usize,
    h: usize,
    margin: usize,
    width: usize,
    len: usize,
}

impl Area {
    /// None for no pixels and for a window whose size cannot be counted.
    fn new(w: usize, h: usize, margin: usize) -> Option<Self> {
        let width = w.checked_add(2 * margin)?;
        let len = width.checked_mul(h.checked_add(2 * margin)?)?;
        (w > 0 && h > 0).then_some(Self {
            w,
            h,
            margin,
            width,
            len,
        })
    }

    /// The tested pixels of row `y`.
    fn row<'a, T>(&self, window: &'a [T], y: usize) -> &'a [T] {
        let start = (y + self.margin) * self.width + self.margin;
        window.get(start..start + self.w).unwrap_or(&[])
    }
}

trait Sample: Copy + Ord + Default + Into<f64> {
    /// `self - other`, not under zero.
    fn over(self, other: Self) -> Self;
}

impl Sample for u8 {
    fn over(self, other: Self) -> Self {
        self.saturating_sub(other)
    }
}

impl Sample for u16 {
    fn over(self, other: Self) -> Self {
        self.saturating_sub(other)
    }
}

/// The least and the greatest of each pixel's square, for both plates, with the room for the lines they are made of.
#[derive(Debug, Default)]
struct Bounds<T> {
    least: [Vec<T>; 2],
    greatest: [Vec<T>; 2],
    lines: Vec<T>,
}

impl<T: Sample> Bounds<T> {
    fn fill(&mut self, a: &[T], b: &[T], area: Area, r: usize) {
        for (n, window) in [a, b].into_iter().enumerate() {
            if let Some(least) = self.least.get_mut(n) {
                squares(window, area, r, T::min, &mut self.lines, least);
            }
            if let Some(greatest) = self.greatest.get_mut(n) {
                squares(window, area, r, T::max, &mut self.lines, greatest);
            }
        }
    }

    /// The values given for the tested pixel `n`, with its squares.
    fn at(&self, a: T, b: T, n: usize) -> Near {
        let of = |lines: &Vec<T>| lines.get(n).copied().unwrap_or_default().into();
        let ([low_a, low_b], [high_a, high_b]) = (&self.least, &self.greatest);
        [
            [a.into(), of(low_a), of(high_a)],
            [b.into(), of(low_b), of(high_b)],
        ]
    }

    /// Gives `take` for each tested pixel how far the values lie beyond each other's squares.
    fn beyond(
        &mut self,
        a: &[T],
        b: &[T],
        area: Area,
        r: usize,
        take: impl Fn(&mut u8, T),
        out: &mut [u8],
    ) {
        self.fill(a, b, area, r);
        let ([low_a, low_b], [high_a, high_b]) = (&self.least, &self.greatest);
        let low = low_a.chunks_exact(area.w).zip(low_b.chunks_exact(area.w));
        let high = high_a.chunks_exact(area.w).zip(high_b.chunks_exact(area.w));
        for (y, ((out, low), high)) in out.chunks_exact_mut(area.w).zip(low).zip(high).enumerate() {
            let values = area.row(a, y).iter().zip(area.row(b, y));
            let low = low.0.iter().zip(low.1);
            let high = high.0.iter().zip(high.1);
            for (((out, (&a, &b)), (&low_a, &low_b)), (&high_a, &high_b)) in
                out.iter_mut().zip(values).zip(low).zip(high)
            {
                let of_a = a.over(high_b).max(low_b.over(a));
                let of_b = b.over(high_a).max(low_a.over(b));
                take(out, of_a.max(of_b));
            }
        }
    }
}

/// For each tested pixel the `pick` of all in the square of `r` round it: along the rows first, then down.
fn squares<T: Sample>(
    window: &[T],
    area: Area,
    r: usize,
    pick: impl Fn(T, T) -> T + Copy,
    lines: &mut Vec<T>,
    out: &mut Vec<T>,
) {
    let w = area.w;
    let beside = area.margin - r;
    lines.clear();
    lines.resize(w * (area.h + 2 * r), T::default());
    for (line, row) in lines
        .chunks_exact_mut(w)
        .zip(window.chunks_exact(area.width).skip(beside))
    {
        line.copy_from_slice(row.get(beside..beside + w).unwrap_or(&[]));
        for n in 1..=2 * r {
            for (to, &v) in line.iter_mut().zip(row.get(beside + n..).unwrap_or(&[])) {
                *to = pick(*to, v);
            }
        }
    }
    out.clear();
    out.resize(w * area.h, T::default());
    for (y, to) in out.chunks_exact_mut(w).enumerate() {
        let mut rows = lines.chunks_exact(w).skip(y).take(2 * r + 1);
        if let Some(first) = rows.next() {
            to.copy_from_slice(first);
        }
        for row in rows {
            for (to, &v) in to.iter_mut().zip(row) {
                *to = pick(*to, v);
            }
        }
    }
}

/// The sums over 3 x 3 pixels of a window `width` wide; the result is a pixel less on each side.
fn sum(window: &[u8], width: usize, lines: &mut Vec<u16>, out: &mut Vec<u16>) {
    let w = width - 2;
    lines.clear();
    for row in window.chunks_exact(width) {
        let [a, b, c] = [0, 1, 2].map(|n| row.get(n..n + w).unwrap_or(&[]));
        lines.extend(
            a.iter()
                .zip(b)
                .zip(c)
                .map(|((&a, &b), &c)| u16::from(a) + u16::from(b) + u16::from(c)),
        );
    }
    out.clear();
    let down = |n: usize| lines.get(n * w..).unwrap_or(&[]).iter();
    out.extend(
        down(0)
            .zip(down(1))
            .zip(down(2))
            .map(|((a, b), c)| a + b + c),
    );
}
