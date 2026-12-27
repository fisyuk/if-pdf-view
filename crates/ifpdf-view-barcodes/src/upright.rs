



use crate::bits::{Bits, SIDE};
use crate::find::Field;
use crate::{Turned, square};

/// Points along each side of an upright pixel at which the plate's bits are asked: the share of
/// ink under it, dark from a half, as `Bits::set_tile` takes samples.
const POINTS: u32 = 4;
// The points of a pixel across are an array of four below.
const _: () = assert!(POINTS == 4);
/// Degrees each way within which a linear candidate's angle is refined, and its step.
///
const SHARPEST: f64 = 2.0;
const SHARP_STEP: f64 = 0.5;
/// The finest step of the halved ones that follow.
const FINEST: f64 = 0.06;
/// The most a solid side's outer edge strays from its line, in pixels, its root mean square: a
/// module of 0.25 mm, 3 pixels at 300 ppi, alternating makes 1.5.
const SOLID: f64 = 1.0;
/// The part of a side at each end that is not asked, for the corners.
const ENDS: f64 = 0.1;
/// The part of a linear candidate's upright area, its margins included, over whose middle the
/// profile is summed along the bars, and the most rows: the more of them, the finer the angle. Of
/// the candidate's height without the margins it is too few in a low code; rows apart from each
/// other over the same height lose single corners by 11 pixels.
const MIDDLE: f64 = 0.6;
const BAND: u32 = 256;

/// The upright bits of a candidate, and the way back to the plate.
pub struct Upright {
    pub bits: Bits,


    pub area: [u32; 4],
    /// The plate's point of the bits' first pixel corner, and the plate's ways of their x and y.
    origin: [f64; 2],
    across: [f64; 2],
    down: [f64; 2],
}

impl Upright {
    /// A point of the upright bits on the plate.
    pub fn back(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [
            self.origin[0] + x * self.across[0] + y * self.down[0],
            self.origin[1] + x * self.across[1] + y * self.down[1],
        ]
    }

    pub fn corners(&self, corners: [[f64; 2]; 4]) -> [[f64; 2]; 4] {
        corners.map(|corner| self.back(corner))
    }

    /// For each of `wide` pixels across, the plate's points of its four `(x, 0)`, `x` given by the
    /// pixel and the point, before their y is added, as [`Upright::back`] sums: `back([x, y])` is
    /// one plus `y` times `down`, to the last bit.
    fn fours(&self, wide: usize, x: impl Fn(usize, usize) -> f64) -> Box<[[[f64; 2]; 4]]> {
        let [o, a] = [self.origin, self.across];
        (0..wide)
            .map(|i| {
                [0, 1, 2, 3]
                    .map(|point| x(i, point))
                    .map(|x| [o[0] + x * a[0], o[1] + x * a[1]])
            })
            .collect()
    }

    /// A rectangle of the upright bits, `[x0, y0, x1, y1]`, as four corners on the plate.
    pub fn rect(&self, rect: [f64; 4]) -> [[f64; 2]; 4] {
        self.corners(square(rect))
    }
}

/// The ways of the upright bits' x and y on the plate, for a candidate turned by `turn` degrees
/// clockwise: its x along the direction of `turn`.
pub(crate) fn ways(turn: f64) -> ([f64; 2], [f64; 2]) {
    let (sin, cos) = turn.to_radians().sin_cos();
    ([cos, sin], [-sin, cos])
}

/// The candidate's rectangle along it, grown by `grow` pixels on every side: its least corner and
/// its size, in the upright ways from the plate's origin.
fn along(turned: &Turned, grow: f64) -> ([f64; 2], [f64; 2]) {
    let (across, down) = ways(turned.turn);
    let ([u0, v0], [u1, v1]) = extents(turned.corners, [across, down]);
    (
        [u0 - grow, v0 - grow],
        [u1 - u0 + 2.0 * grow, v1 - v0 + 2.0 * grow],
    )
}

/// The least and the most of the points along each of two ways.
pub(crate) fn extents(
    points: impl IntoIterator<Item = [f64; 2]>,
    ways: [[f64; 2]; 2],
) -> ([f64; 2], [f64; 2]) {
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for [x, y] in points {
        for ((low, high), [u, v]) in low.iter_mut().zip(high.iter_mut()).zip(ways) {
            let at = x * u + y * v;
            *low = low.min(at);
            *high = high.max(at);
        }
    }
    (low, high)
}

/// The candidate upright, its rectangle grown by `grow` pixels; for a linear one the share of ink
/// is taken over `band` pixel rows along its bars, which evens out the steps every touched pixel
/// gives a turned edge. `Err`: its area reaches a tile not drawn or beyond the area read, and is
/// given as four corners on the plate.
pub fn draw(
    field: &Field<'_>,
    turned: &Turned,
    grow: f64,
    band: u32,
) -> Result<Upright, [[f64; 2]; 4]> {
    let (mut upright, [wide, high]) = placed(turned, grow);
    let tiles = |size: u32| (SIDE + size).div_ceil(SIDE) + 1;
    let (columns, rows) = (tiles(wide), tiles(high));
    upright.bits = Bits::new(columns * SIDE, rows * SIDE);
    let fail = upright.rect(upright.area.map(f64::from));
    let window = Window::new(field, reach(turned, grow));
    let counts = shares(&window, &upright, [wide, high], 0..high).ok_or(fail)?;
    let dark = darks(&counts, [wide, high], band.max(1));
    let mut samples = vec![0u8; (SIDE * SIDE) as usize];
    for row in 1..rows - 1 {
        for column in 1..columns - 1 {
            for (index, sample) in samples.iter_mut().enumerate() {
                let (x, y) = (index as u32 % SIDE, index as u32 / SIDE);
                let (i, j) = (column * SIDE + x - SIDE, row * SIDE + y - SIDE);
                let inside = i < wide && j < high;
                let at = (j as usize) * (wide as usize) + i as usize;
                *sample = if inside && dark.get(at).copied().unwrap_or(false) {
                    255
                } else {
                    0
                };
            }
            upright.bits.set_tile(column, row, &samples, SIDE as usize);
        }
    }
    Ok(upright)
}

/// The candidate's upright frame with no bits yet, and the size of its area in pixels.
fn placed(turned: &Turned, grow: f64) -> (Upright, [u32; 2]) {
    let ([u0, v0], [wide, high]) = along(turned, grow);
    let (across, down) = ways(turned.turn);
    let (wide, high) = (wide.ceil().max(1.0) as u32, high.ceil().max(1.0) as u32);
    let margin = f64::from(SIDE);
    let origin = [
        (u0 - margin) * across[0] + (v0 - margin) * down[0],
        (u0 - margin) * across[1] + (v0 - margin) * down[1],
    ];
    let upright = Upright {
        bits: Bits::new(1, 1),
        area: [SIDE, SIDE, SIDE + wide, SIDE + high],
        origin,
        across,
        down,
    };
    (upright, [wide, high])
}

/// A linear candidate at the sharpest of the angles within `SHARPEST` of its own, by `SHARP_STEP`
/// (variant (b)): the one at which the profile of the bars across, summed along them over the
/// [`MIDDLE`], has the most edges, by the squares of the steps between its quarters of a
/// pixel, as in the skew of a page by its projection profiles (Postl, "Detection of linear oblique
/// structures and skew scan in digitized documents", 1986). An edge summed at a wrong angle smears
/// over several quarters. An angle whose band cannot be drawn is skipped; on a tie the nearer one.
pub(crate) fn sharpest(field: &Field<'_>, turned: &Turned, grow: f64) -> Turned {
    // One window for every angle: the rectangle around the area at the two ends of the range and
    // at its own angle, grown by what a corner sweeps beyond them.
    let [x0, y0, x1, y1] = [-SHARPEST, 0.0, SHARPEST]
        .map(|offset| {
            reach(
                &Turned {
                    turn: turned.turn + offset,
                    ..turned.clone()
                },
                grow,
            )
        })
        .into_iter()
        .reduce(|[x0, y0, x1, y1], [u0, v0, u1, v1]| {
            [x0.min(u0), y0.min(v0), x1.max(u1), y1.max(v1)]
        })
        .unwrap_or_default();
    let sweep = (x1 - x0).hypot(y1 - y0) * (1.0 - SHARPEST.to_radians().cos()) + 2.0;
    let window = Window::new(field, [x0 - sweep, y0 - sweep, x1 + sweep, y1 + sweep]);
    let field = &window;
    let steps = (SHARPEST / SHARP_STEP).round() as i32;
    let offsets = (1..=steps).flat_map(|step| [step, -step]);
    let mut best: Option<(f64, f64)> = None;
    for offset in std::iter::once(0).chain(offsets) {
        let turn = turned.turn + f64::from(offset) * SHARP_STEP;
        let at = Turned {
            turn,
            ..turned.clone()
        };
        let Some(sharp) = sharpness(field, &at, grow) else {
            continue;
        };
        if best.is_none_or(|(most, _)| sharp > most) {
            best = Some((sharp, turn));
        }
    }
    // Then halved steps about the sharpest: a code of 190 mm keeps its far corners within a
    // module of 0.33 mm only within 0.1°.
    let mut step = SHARP_STEP / 2.0;
    while let Some((most, turn)) = best
        && step >= FINEST
    {
        for turn in [turn - step, turn + step] {
            let at = Turned {
                turn,
                ..turned.clone()
            };
            if let Some(sharp) = sharpness(field, &at, grow)
                && best.is_some_and(|(sharpest, _)| sharp > sharpest.max(most))
            {
                best = Some((sharp, turn));
            }
        }
        step /= 2.0;
    }
    let turn = best.map_or(turned.turn, |(_, turn)| turn);
    Turned {
        turn,
        ..turned.clone()
    }
}

/// The sum of the squared steps of the profile across a linear candidate drawn upright at its
/// angle, over its middle rows along the bars.
fn sharpness(window: &Window<'_>, turned: &Turned, grow: f64) -> Option<f64> {
    let (upright, [wide, high]) = placed(turned, grow);
    let band = ((MIDDLE * f64::from(high)).round() as u32).clamp(1, high.min(BAND));
    let from = (high - band) / 2;
    let first = f64::from(SIDE);
    let step = 1.0 / f64::from(POINTS);
    // Four points a pixel across, each of them a place of the profile.
    let across = upright.fours(wide as usize, |i, a| {
        first + ((4 * i + a) as f64 + 0.5) * step
    });
    let mut profile = vec![[0i64; 4]; across.len()];
    for row in from..from + band {
        let y = first + f64::from(row) + 0.5;
        let mut along = Along::new(window, [y * upright.down[0], y * upright.down[1]]);
        let mut points = across.iter();
        for sums in &mut profile {
            if let Some(&[p0, p1, p2, p3]) = points.next() {
                let [s0, s1, s2, s3] = *sums;
                *sums = [
                    s0 + i64::from(along.ink(p0)),
                    s1 + i64::from(along.ink(p1)),
                    s2 + i64::from(along.ink(p2)),
                    s3 + i64::from(along.ink(p3)),
                ];
            }
        }
        if along.failed {
            return None;
        }
    }
    let steps = profile.as_flattened().windows(2).map(|pair| match pair {
        [one, next] => (next - one) * (next - one),
        _ => 0,
    });
    Some(steps.sum::<i64>() as f64)
}

/// Degrees by which a matrix candidate drawn upright, its rectangle grown by `grow`, stands turned
/// there: the line through the outer edge of its longest solid side, the L of a Data Matrix, fitted
/// by least squares (variant (b)). `None` where no side is solid, as a QR code's.
pub(crate) fn solid_side(upright: &Upright, grow: f64) -> Option<f64> {
    let [a0, b0, a1, b1] = upright.area.map(f64::from);
    let [r0, s0, r1, s1] =
        [a0 + grow, b0 + grow, a1 - grow, b1 - grow].map(|side| side.round() as i64);
    if r1 - r0 < 8 || s1 - s0 < 8 {
        return None;
    }
    let get = |x: i64, y: i64| upright.bits.get(x, y) == Some(true);
    // The ground: the ring two pixels outside the rectangle, most of it.
    let ring = (r0..r1)
        .flat_map(|x| [(x, s0 - 2), (x, s1 + 1)])
        .chain((s0..s1).flat_map(|y| [(r0 - 2, y), (r1 + 1, y)]));
    let (mut dark, mut all) = (0usize, 0usize);
    for (x, y) in ring {
        dark += usize::from(get(x, y));
        all += 1;
    }
    let module = 2 * dark < all;
    let depth = (r1 - r0).min(s1 - s0) / 4 + 2;
    let mut best: Option<(usize, f64)> = None;
    for side in 0..4 {
        let (from, to) = if side % 2 == 0 { (r0, r1) } else { (s0, s1) };
        let skip = ((to - from) as f64 * ENDS).ceil() as i64;
        let mut points: Vec<[f64; 2]> = Vec::new();
        let positions = (from + skip..to - skip).count();
        for at in from + skip..to - skip {
            // From two pixels outside, inward: top, right, bottom, left.
            let first = (0..depth).find(|inward| {
                let (x, y) = match side {
                    0 => (at, s0 - 2 + inward),
                    1 => (r1 + 1 - inward, at),
                    2 => (at, s1 + 1 - inward),
                    _ => (r0 - 2 + inward, at),
                };
                get(x, y) == module
            });
            if let Some(inward) = first {
                points.push([at as f64, inward as f64]);
            }
        }
        // Every position on the line: a gap is no solid side.
        if points.len() < 8 || 10 * points.len() < 9 * positions {
            continue;
        }
        let Some((slope, stray)) = fit(&points) else {
            continue;
        };
        if stray > SOLID {
            continue;
        }
        // Clockwise in the upright bits, y down: the top's edge going down to the right.
        let turn = match side {
            0 | 1 => slope.atan(),
            _ => -slope.atan(),
        }
        .to_degrees();
        if best.is_none_or(|(most, _)| points.len() > most) {
            best = Some((points.len(), turn));
        }
    }
    best.map(|(_, turn)| turn)
}

/// The slope of the line `y = a + b x` through the points by least squares, and the root mean
/// square of their distances along y from it.
fn fit(points: &[[f64; 2]]) -> Option<(f64, f64)> {
    let count = points.len() as f64;
    let [sx, sy] = points
        .iter()
        .fold([0.0, 0.0], |[sx, sy], [x, y]| [sx + x, sy + y]);
    let [mx, my] = [sx / count, sy / count];
    let (mut xx, mut xy) = (0.0, 0.0);
    for [x, y] in points {
        xx += (x - mx) * (x - mx);
        xy += (x - mx) * (y - my);
    }
    if xx <= 0.0 {
        return None;
    }
    let slope = xy / xx;
    let squares: f64 = (points.iter())
        .map(|[x, y]| (y - my - slope * (x - mx)).powi(2))
        .sum();
    Some((slope, (squares / count).sqrt()))
}

/// For each pixel of the area's `rows`, row by row, the points of `POINTS²` that fall on ink;
/// `None` where one falls on a tile not drawn or beyond the area read. Beyond the page a point is
/// light: the page's edge is the code's own end.
fn shares(
    window: &Window<'_>,
    upright: &Upright,
    [wide, _]: [u32; 2],
    rows: std::ops::Range<u32>,
) -> Option<Vec<u8>> {
    let step = 1.0 / f64::from(POINTS);
    let wide = wide as usize;
    let mut out = vec![0u8; wide * rows.len()];
    let first = f64::from(SIDE);
    let across = upright.fours(wide, |i, a| first + i as f64 + (a as f64 + 0.5) * step);
    for (line, j) in out.chunks_mut(wide.max(1)).zip(rows) {
        for b in 0..POINTS {
            let y = first + f64::from(j) + (f64::from(b) + 0.5) * step;
            let mut along = Along::new(window, [y * upright.down[0], y * upright.down[1]]);
            // Not zipped: the tests' debug build calls more for a zip than for two `next`.
            let mut counts = line.iter_mut();
            for &[p0, p1, p2, p3] in &across[..] {
                if let Some(count) = counts.next() {
                    *count += along.ink(p0) + along.ink(p1) + along.ink(p2) + along.ink(p3);
                }
            }
            if along.failed {
                return None;
            }
        }
    }
    Some(out)
}

/// A row of points of the upright bits asked of the plate one after another: points in a row fall
/// on one pixel of the plate by fours, and it is asked once.
struct Along<'w, 'a> {
    window: &'w Window<'a>,
    /// What the row's y adds to a point's place on the plate, `y` times `down`.
    down: [f64; 2],
    /// The last pixel asked, and its ink.
    last: [i64; 2],
    ink: u8,
    /// Whether a point fell on a tile not drawn or beyond the area read.
    failed: bool,
}

impl<'w, 'a> Along<'w, 'a> {
    fn new(window: &'w Window<'a>, down: [f64; 2]) -> Self {
        Self {
            window,
            down,
            last: [i64::MIN; 2],
            ink: 0,
            failed: false,
        }
    }

    /// 1 where the point given by [`Upright::fours`] falls on ink, else 0.
    #[inline(always)]
    fn ink(&mut self, [x, y]: [f64; 2]) -> u8 {
        let (x, y) = (floor(x + self.down[0]), floor(y + self.down[1]));
        let [last_x, last_y] = self.last;
        if x != last_x || y != last_y {
            let ink = self.window.at(x, y);
            self.failed |= ink == NOT_DRAWN;
            (self.last, self.ink) = ([x, y], ink & 1);
        }
        self.ink
    }
}

/// The greatest whole number not over `at`, as `f64::floor`, which the debug build calls.
#[inline(always)]
fn floor(at: f64) -> i64 {
    let cut = at as i64;
    cut - i64::from(cut as f64 > at)
}

/// The plate's pixels under a rectangle of it, as words of 64 a row, so that a point of the upright
/// bits is one look; a point outside it is asked of the plate's bits. Only for the speed: it
/// answers as [`Bits::get`] does, light beyond the page.
pub(crate) struct Window<'a> {
    bits: &'a Bits,
    area: [i64; 4],
    /// Its first pixel and the one past its last, within the area read.
    from: [i64; 2],
    to: [i64; 2],
    /// The word of its first pixel across, its words a row, and the words, row by row.
    word: i64,
    words: usize,
    dark: Box<[u64]>,
    /// The first tile it touches, its tiles a row, and whether each is drawn, row by row; whether
    /// all are.
    tile: [i64; 2],
    tiles: usize,
    drawn: Box<[bool]>,
    all_drawn: bool,
}

/// [`Window::at`] of a pixel on a tile not drawn or beyond the area read.
pub(crate) const NOT_DRAWN: u8 = 2;
/// The shift of a pixel's x or y to its tile's: `SIDE` is 256.
const TILE_SHIFT: u32 = SIDE.trailing_zeros();

impl<'a> Window<'a> {
    /// The window of `field` over `[x0, y0, x1, y1]` on the plate, within the area read.
    pub fn new(field: &Field<'a>, [x0, y0, x1, y1]: [f64; 4]) -> Self {
        let bits = field.bits;
        let area = field.area.map(i64::from);
        let side = i64::from(SIDE);
        let inside = |at: f64, low: i64, high: i64| (at as i64).min(high).max(low);
        let from = [
            inside(x0.floor(), area[0], area[2]),
            inside(y0.floor(), area[1], area[3]),
        ];
        let to = [
            inside(x1.ceil(), area[0], area[2]).max(from[0]),
            inside(y1.ceil(), area[1], area[3]).max(from[1]),
        ];
        let word = from[0] / 64;
        let words = (to[0] / 64 - word + 1) as usize;
        let rows = (to[1] - from[1]) as usize;
        let mut dark = vec![0u64; words * rows].into_boxed_slice();
        for (row, y) in dark.chunks_mut(words).zip(from[1]..to[1]) {
            bits.words(y as u32, word as u32, row);
        }
        let tile = [from[0] / side, from[1] / side];
        let tiles = (to[0] / side - tile[0] + 1) as usize;
        let tile_rows = (to[1] / side - tile[1] + 1) as usize;
        let drawn: Box<[bool]> = (0..tiles * tile_rows)
            .map(|index| {
                let column = tile[0] + (index % tiles) as i64;
                let row = tile[1] + (index / tiles) as i64;
                let rect = [
                    column * side,
                    row * side,
                    (column + 1) * side,
                    (row + 1) * side,
                ];
                bits.drawn(rect.map(|at| at as f64))
            })
            .collect();
        let all_drawn = drawn.iter().all(|drawn| *drawn);
        Self {
            bits,
            area,
            from,
            to,
            word,
            words,
            dark,
            tile,
            tiles,
            drawn,
            all_drawn,
        }
    }

    /// The plate's pixel `(x, y)`: 1 dark, 0 light, and light beyond the page, the code's own end;
    /// `NOT_DRAWN` on a tile not drawn or beyond the area read. A number, not an `Option`: the
    /// tests' debug build calls each `?`.
    #[inline(always)]
    pub fn at(&self, x: i64, y: i64) -> u8 {
        let ([u0, v0], [u1, v1]) = (self.from, self.to);
        if x < u0 || y < v0 || x >= u1 || y >= v1 {
            return self.outside(x, y);
        }
        if !self.all_drawn {
            let row = ((y >> TILE_SHIFT) - self.tile[1]) as usize;
            let tile = row * self.tiles + ((x >> TILE_SHIFT) - self.tile[0]) as usize;
            if !matches!(self.drawn.get(tile), Some(true)) {
                return NOT_DRAWN;
            }
        }
        match (self.dark).get((y - v0) as usize * self.words + ((x >> 6) - self.word) as usize) {
            Some(&word) => (word >> (x & 63) & 1) as u8,
            None => NOT_DRAWN,
        }
    }

    /// [`Window::at`] for a pixel outside the window.
    fn outside(&self, x: i64, y: i64) -> u8 {
        if x < 0 || y < 0 || x >= i64::from(self.bits.width()) || y >= i64::from(self.bits.height())
        {
            return 0;
        }
        let [x0, y0, x1, y1] = self.area;
        if x < x0 || y < y0 || x >= x1 || y >= y1 {
            return NOT_DRAWN;
        }
        self.bits.get(x, y).map_or(NOT_DRAWN, u8::from)
    }
}

/// The rectangle around a candidate's upright area on the plate, its rectangle grown by `grow`,
/// and a pixel: the least area that [`draw`] draws it from.
pub(crate) fn reach(turned: &Turned, grow: f64) -> [f64; 4] {
    let (upright, _) = placed(turned, grow);
    let [x0, y0, x1, y1] = crate::around(&upright.rect(upright.area.map(f64::from)));
    [x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0]
}

/// Whether each pixel is dark: its share of the points over `band` rows around it, a half or more.
fn darks(counts: &[u8], [wide, high]: [u32; 2], band: u32) -> Vec<bool> {
    let (wide, high) = (wide as usize, high as usize);
    if band <= 1 {
        let half = (POINTS * POINTS / 2) as u8;
        return counts.iter().map(|count| *count >= half).collect();
    }
    // The sums of each column down to every row, a row of zeros first.
    let mut running = vec![0u32; wide];
    let mut sums = Vec::with_capacity(wide * (high + 1));
    sums.extend_from_slice(&running);
    for row in counts.chunks(wide.max(1)) {
        for (sum, count) in running.iter_mut().zip(row) {
            *sum += u32::from(*count);
        }
        sums.extend_from_slice(&running);
    }
    let (before, after) = ((band as usize - 1) / 2, band as usize / 2);
    let mut out = vec![false; wide * high];
    for (j, line) in out.chunks_mut(wide.max(1)).enumerate() {
        let (from, to) = (j.saturating_sub(before), (j + after + 1).min(high));
        let points = (to - from) as u32 * POINTS * POINTS;
        let row = |at: usize| sums.get(at * wide..(at + 1) * wide).unwrap_or_default();
        for ((dark, &low), &high) in line.iter_mut().zip(row(from)).zip(row(to)) {
            *dark = 2 * (high - low) >= points;
        }
    }
    out
}
