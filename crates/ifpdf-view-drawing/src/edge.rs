//! The even edge where inks end, one alone or several together.
//! A plate's sample is the mean of k × k; a color made of such
//! samples ink by ink shows a pixel three quarters covered by two solid inks as two tints of 75 %
//! overprinted, nearly the solid, and one ink alone as a tint, whose color is not that share of
//! the solid's either, so a slanted edge looks stepped. What the pixel holds is a share of the one
//! side and a share of the other: its color is the mix of the two sides' in those shares, as the
//! page made at k × and averaged has it.

use crate::compose::ShownInks;
use crate::tiles::Tile;

/// How far the two sides of an edge stand apart on the ink that differs most, of 255: three
/// quarters of a solid. An edge of solid inks reaches it at every angle, and so do two opposite
/// neighbors of a shade from 0 to 100 % only when it runs over fewer than 4 pixels. An image seldom
/// does, and then almost never with its inks in one proportion; at a quarter of a solid up to one
/// pixel of thirty of a photograph took another color.
const LEAST: u8 = 192;

/// How far they stand apart on an ink that ends at the edge. Where two or more end, their one
/// proportion is the sign of an edge. An ink alone is in proportion with itself anywhere, in a gray
/// image too: there the pixel has to hold a whole number of samples of the far side ([`whole`]).
const SECOND: u8 = 32;

/// How near its place between the two sides each sample lies, in levels. Rounding alone takes one;
/// the sides of a shade or an image differ from what the pixel holds of them by a little more, and
/// with one level its edge came out dotted, even beside uneven. Of an ink that ends elsewhere, a
/// trap or a misregistration, a single sample is 16 levels at 4 × 4 and 64 at 2 × 2. With five
/// levels pixels inside a photograph took another color, by 35 levels.
const NEAR: i32 = 4;

/// Gives each pixel of `rgba`, the composite of `tile` by `shown`, that lies on an edge where inks
/// end the mix of its two sides: of its opposite neighbors, left and right, above and below and on
/// the two diagonals, the pair that differs most on an ink; every shown ink's sample between the
/// pair's in one proportion, and where one ink alone ends, that of whole samples; the colors mixed
/// as the screen's values are averaged, each channel by itself. The neighbors' colors are those
/// before any mix. Every other pixel stays as it is, and a tile of one sample a pixel, or a rough
/// one, whole. On the tile's border the pairs within it alone.
///
/// A substrate other than white paper is laid after this, by the share the covering inks leave
/// uncovered, a mean of the pixel too. Where a covering ink ends at the edge, the far side would be
/// mixed in as white paper and the substrate laid over that mean: a dark build over White on a
/// brown board came out lighter than both its sides. Such an edge keeps its color here. It is even
/// after the two passes that follow the substrate (`light.rs`), in both overlay modes: the substrate
/// is in the picture then, and this is told white paper.
pub(crate) fn even(rgba: &mut [u16], tile: &Tile, shown: &ShownInks) {
    if tile.key.k < 2 {
        return;
    }
    let (width, height) = (tile.region.width as usize, tile.region.height as usize);
    // The inks laid unevenly over the tile, for an even one is in any proportion; of them those
    // that may lead an edge and those that cover a substrate laid later.
    let (mut plates, mut leads, mut covers) = (Vec::new(), Vec::new(), Vec::new());
    let laid = !shown.substrate.white();
    for ink in &shown.inks {
        let Some(plate) = tile.plate(&ink.name) else {
            continue;
        };
        let samples = &plate.samples[..];
        if samples.len() != width * height {
            return;
        }
        let span = span(samples);
        if span > 0 {
            plates.push(samples);
            if laid && ink.kind.covers() {
                covers.push(samples);
            }
        }
        if span >= LEAST {
            leads.push(samples);
        }
    }
    if leads.is_empty() {
        return;
    }
    let taken = i32::from(tile.key.k) * i32::from(tile.key.k);
    let mut mixed: Vec<(usize, [u16; 3])> = Vec::new();
    let mut far = vec![0; width];
    for y in 0..height {
        if !stands(&mut far, &leads, y, height) {
            continue;
        }
        for (x, _) in (far.iter().enumerate()).filter(|(_, far)| **far >= LEAST) {
            let Some(Sides { a, b, n, d }) =
                between(&plates, &leads, (x, y), (width, height), taken)
            else {
                continue;
            };
            if covers.iter().any(|plate| plate.get(a) != plate.get(b)) {
                continue;
            }
            let color = |at: usize| rgba.get(at * 4..at * 4 + 3)?.try_into().ok();
            let (Some(one), Some(other)): (Option<[u16; 3]>, Option<[u16; 3]>) =
                (color(a), color(b))
            else {
                continue;
            };
            let mix = [0, 1, 2].map(|c: usize| {
                let of = |color: [u16; 3]| color.get(c).copied().map_or(0, i32::from);
                let sum = of(one) * (d - n) + of(other) * n;
                u16::try_from((sum + d / 2) / d).unwrap_or(u16::MAX)
            });
            mixed.push((y * width + x, mix));
        }
    }
    for (at, color) in mixed {
        if let Some(pixel) = rgba.get_mut(at * 4..at * 4 + 3) {
            pixel.copy_from_slice(&color);
        }
    }
}

/// How far the least and the greatest of `samples` stand apart.
fn span(samples: &[u8]) -> u8 {
    let (mut least, mut most) = (u8::MAX, 0);
    for v in samples {
        least = least.min(*v);
        most = most.max(*v);
    }
    most.saturating_sub(least)
}

/// Fills `far` for the row `y`: how far the opposite neighbors stand apart that a pixel's sample
/// lies between, by the pair and the plate of `leads` most apart, else 0; whether any reaches
/// [`LEAST`]. A whole row at once, for most of a page lies on no edge.
fn stands(far: &mut [u8], leads: &[&[u8]], y: usize, height: usize) -> bool {
    let width = far.len();
    far.fill(0);
    for samples in leads {
        let line = |y: usize| samples.get(y * width..(y + 1) * width);
        let Some(own) = line(y) else {
            continue;
        };
        beside(far, own, own, own);
        if y > 0
            && y + 1 < height
            && let (Some(above), Some(below)) = (line(y - 1), line(y + 1))
        {
            apart(far, own, above, below);
            beside(far, own, above, below);
            beside(far, own, below, above);
        }
    }
    far.iter().fold(0, |most: u8, far| most.max(*far)) >= LEAST
}

/// The pairs of each pixel's left neighbor on the row `left` and its right one on `right`.
fn beside(far: &mut [u8], own: &[u8], left: &[u8], right: &[u8]) {
    if let (Some(far), Some(own), Some(right)) = (far.get_mut(1..), own.get(1..), right.get(2..)) {
        apart(far, own, left, right);
    }
}

/// Raises each of `far` to how far the samples of `one` and `other` stand apart, where the one of
/// `own` lies between them.
fn apart(far: &mut [u8], own: &[u8], one: &[u8], other: &[u8]) {
    for (((far, own), one), other) in far.iter_mut().zip(own).zip(one).zip(other) {
        let (low, high) = ((*one).min(*other), (*one).max(*other));
        let within = u8::from(*own > low) & u8::from(*own < high);
        *far = (*far).max((high - low) * within);
    }
}

/// Two sides of a pixel, their places among the samples, and the pixel's share of the second,
/// `n` of `d`, by the plate they stand most apart on, `d` there.
#[derive(Clone, Copy)]
struct Sides {
    a: usize,
    b: usize,
    n: i32,
    d: i32,
}

impl Sides {
    /// Whether the pixel, the mean of `taken` samples, holds a part of each side: half a sample's
    /// or more.
    fn cut(self, taken: i32) -> bool {
        2 * taken * self.n >= self.d && 2 * taken * (self.d - self.n) >= self.d
    }
}

/// The two sides of the edge the pixel at (`x`, `y`), the mean of `taken` samples, lies on, by the
/// plates `leads` that may lead one and all the `plates`; `None` where it lies on none.
fn between(
    plates: &[&[u8]],
    leads: &[&[u8]],
    (x, y): (usize, usize),
    (width, height): (usize, usize),
    taken: i32,
) -> Option<Sides> {
    let value = |plate: &[u8], at: usize| i32::from(plate.get(at).copied().unwrap_or(0));
    let at = y * width + x;
    let (across, down) = (x > 0 && x + 1 < width, y > 0 && y + 1 < height);
    let pairs = [
        (across, 1),
        (down, width),
        (across && down, width + 1),
        (across && down, width.wrapping_sub(1)),
    ];
    // The pair most apart, the first of equals. A pair as far apart that holds the pixel whole on
    // one side says that no edge cuts it: a shade or an image beside an edge that runs along the
    // pixels' own border lies between two values only on a diagonal.
    let mut widest: Option<Sides> = None;
    for (_, step) in pairs.into_iter().filter(|(within, _)| *within) {
        let (a, b) = (at.checked_sub(step)?, at + step);
        let (mut n, mut d) = (0, 0);
        for plate in leads {
            let (one, other) = (value(plate, a), value(plate, b));
            if (other - one).abs() > d {
                d = (other - one).abs();
                n = (value(plate, at) - one) * (other - one).signum();
            }
        }
        if d < i32::from(LEAST) {
            continue;
        }
        let sides = Sides { a, b, n, d };
        if !sides.cut(taken) {
            return None;
        }
        if widest.is_none_or(|widest| d > widest.d) {
            widest = Some(sides);
        }
    }
    let Sides { a, b, n, d } = widest?;
    let mut inks = 0;
    for plate in plates {
        let (one, own, other) = (value(plate, a), value(plate, at), value(plate, b));
        if (one * d + (other - one) * n - own * d).abs() > NEAR * d {
            return None;
        }
        inks += u32::from((other - one).abs() >= i32::from(SECOND));
    }
    let samples = |plate: &&[u8]| [a, at, b].map(|at| value(plate, at));
    let several = inks >= 2;
    widest.filter(|_| several || (plates.iter().map(samples)).all(|of| whole(of, (n, d), taken)))
}

/// Whether the sample `own` is what the engine makes of `taken` samples, a whole number of them of
/// the side `other` and the rest of the side `one`: their mean rounded to nearest (`average` in the
/// engine's composite). How many follows from `n` of `d`, the pixel's share of the second side.
fn whole([one, own, other]: [i32; 3], (n, d): (i32, i32), taken: i32) -> bool {
    let of_other = (n * taken + d / 2) / d;
    (one * (taken - of_other) + other * of_other + taken / 2) / taken == own
}
