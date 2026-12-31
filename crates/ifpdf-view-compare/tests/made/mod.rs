//! Plates made in memory, for the tests and the examples.
#![allow(dead_code)]

use ifpdf_view_compare::{
    ByTrim, Fault, Ink, InkKind, Kept, Mode, Overview, Pair, Placed, Placement, Plan, Settings,
    Sheet, TILE, Tile, Turn, by_picture,
};

/// One plate of a page; samples from 0 to 1, laid on over what is there.
#[derive(Clone)]
pub struct Plate {
    pub w: usize,
    pub h: usize,
    pub samples: Vec<f32>,
}

impl Plate {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            samples: vec![0.0; w * h],
        }
    }

    /// Lays `tone` on by the share of each pixel that `cover` tells, inside a box alone.
    fn lay(&mut self, [x0, y0, x1, y1]: [f64; 4], tone: f64, cover: impl Fn(f64, f64) -> f64) {
        let range = |a: f64, b: f64, most: usize| {
            a.floor().max(0.0) as usize..(b.ceil().max(0.0) as usize).min(most)
        };
        for y in range(y0, y1, self.h) {
            for x in range(x0, x1, self.w) {
                let share = cover(x as f64, y as f64) as f32;
                let at = &mut self.samples[y * self.w + x];
                *at = *at * (1.0 - share) + tone as f32 * share;
            }
        }
    }

    /// A rectangle by its exact coverage: left, top, right, bottom in pixels.
    pub fn rect(&mut self, [x0, y0, x1, y1]: [f64; 4], tone: f64) -> &mut Self {
        let part = |a: f64, b: f64, p: f64| (b.min(p + 1.0) - a.max(p)).clamp(0.0, 1.0);
        self.lay([x0, y0, x1, y1], tone, |x, y| {
            part(x0, x1, x) * part(y0, y1, y)
        });
        self
    }

    /// Any shape by 8 x 8 samples a pixel, inside its box.
    fn shape(
        &mut self,
        bounds: [f64; 4],
        tone: f64,
        inside: impl Fn(f64, f64) -> bool,
    ) -> &mut Self {
        self.lay(bounds, tone, |x, y| {
            let at = |n: usize| (n as f64 + 0.5) / 8.0;
            (0..64)
                .filter(|n| inside(x + at(n % 8), y + at(n / 8)))
                .count() as f64
                / 64.0
        });
        self
    }

    pub fn disc(&mut self, [x, y]: [f64; 2], r: f64, tone: f64) -> &mut Self {
        self.shape([x - r, y - r, x + r, y + r], tone, |px, py| {
            (px - x).hypot(py - y) <= r
        })
    }

    /// Strokes of one width with round ends, as one shape.
    pub fn strokes(&mut self, lines: &[[f64; 4]], width: f64, tone: f64) -> &mut Self {
        let r = width / 2.0;
        let most = |f: fn(f64, f64) -> f64, n: usize| {
            lines.iter().map(|l| f(l[n], l[n + 2])).reduce(f).unwrap()
        };
        let bounds = [
            most(f64::min, 0) - r,
            most(f64::min, 1) - r,
            most(f64::max, 0) + r,
            most(f64::max, 1) + r,
        ];
        self.shape(bounds, tone, |x, y| {
            lines.iter().any(|&[x0, y0, x1, y1]| {
                let (dx, dy) = (x1 - x0, y1 - y0);
                let long = dx * dx + dy * dy;
                let t = if long > 0.0 {
                    (((x - x0) * dx + (y - y0) * dy) / long).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (x - x0 - t * dx).hypot(y - y0 - t * dy) <= r
            })
        })
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.samples
            .iter()
            .map(|v| (v * 255.0).round() as u8)
            .collect()
    }
}

pub fn ink(name: &str, kind: InkKind) -> Ink {
    Ink {
        name: name.into(),
        kind,
        lab: None,
    }
}

/// A sheet of spot inks at 300 ppi, its default user space with the origin at the bottom left.
pub fn sheet((w, h): (usize, usize), names: &[&str]) -> Sheet {
    let ppi = 300;
    Sheet {
        raster: (w as u32, h as u32),
        ppi,
        to_page: [1.0, 0.0, 0.0, -1.0, 0.0, h as f64 * 72.0 / f64::from(ppi)],
        trim: None,
        inks: names.iter().map(|n| ink(n, InkKind::Spot)).collect(),
    }
}

/// The columns and rows of the tiles of a page.
pub fn tiles((w, h): (usize, usize)) -> Vec<(u32, u32)> {
    let side = TILE as usize;
    let (columns, rows) = (w.div_ceil(side) as u32, h.div_ceil(side) as u32);
    (0..rows)
        .flat_map(|y| (0..columns).map(move |x| (x, y)))
        .collect()
}

/// One tile of a plate of bytes.
pub fn cut(plate: &[u8], (w, h): (usize, usize), at: (u32, u32)) -> Vec<u8> {
    let (x0, y0) = ((at.0 * TILE) as usize, (at.1 * TILE) as usize);
    let (x1, y1) = ((x0 + TILE as usize).min(w), (y0 + TILE as usize).min(h));
    (y0..y1)
        .flat_map(|y| &plate[y * w + x0..y * w + x1])
        .copied()
        .collect()
}

pub fn put(kept: &mut Kept, plates: &[Vec<u8>], size: (usize, usize), at: (u32, u32)) {
    let cuts: Vec<Vec<u8>> = plates.iter().map(|p| cut(p, size, at)).collect();
    let tile = Tile {
        at,
        plates: cuts.iter().map(Vec::as_slice).collect(),
    };
    let packed = kept.pack(&[tile]).unwrap();
    kept.put(packed).unwrap();
}

/// A page kept whole.
pub fn keep(plates: &[Vec<u8>], size: (usize, usize)) -> Kept {
    let mut kept = Kept::new((size.0 as u32, size.1 as u32), plates.len(), 1 << 30).unwrap();
    for at in tiles(size) {
        put(&mut kept, plates, size, at);
    }
    kept
}

/// Numbers that look drawn by lot, the same each time.
pub struct Lot(pub u64);

impl Lot {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// From 0 to 1.
    pub fn share(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Something like the artwork of a carton in a rectangle: panels, bars, rounds, crossing strokes.
pub fn artwork(plate: &mut Plate, [x0, y0, x1, y1]: [f64; 4], seed: u64) {
    let mut lot = Lot(seed);
    let (w, h) = (x1 - x0, y1 - y0);
    let side = w.min(h);
    for _ in 0..12 {
        let [x, y, tone] = [0; 3].map(|_| lot.share());
        let (across, down) = (
            w * (0.05 + 0.2 * lot.share()),
            h * (0.02 + 0.1 * lot.share()),
        );
        let (x, y) = (x0 + x * (w - across), y0 + y * (h - down));
        plate.rect([x, y, x + across, y + down], 0.2 + 0.8 * tone);
    }
    for _ in 0..24 {
        let r = side * (0.01 + 0.03 * lot.share());
        let [x, y] = [
            x0 + r + lot.share() * (w - 2.0 * r),
            y0 + r + lot.share() * (h - 2.0 * r),
        ];
        plate.disc([x, y], r, 0.3 + 0.7 * lot.share());
        let line = [0; 2].map(|_| {
            [
                x0 + 2.0 + lot.share() * (w - 4.0),
                y0 + 2.0 + lot.share() * (h - 4.0),
            ]
        });
        let near = |a: f64, b: f64| a + (b - a) * 0.3;
        let line = [
            line[0][0],
            line[0][1],
            near(line[0][0], line[1][0]),
            near(line[0][1], line[1][1]),
        ];
        plate.strokes(&[line], (side * 0.004).max(1.5), 1.0);
    }
}

/// The page of `size` whose picture, turned and then moved by whole pixels, lies on `first`; paper beyond that.
pub fn laid(
    first: &[u8],
    (across, down): (usize, usize),
    size: (usize, usize),
    turn: Turn,
    by: [i64; 2],
) -> Vec<u8> {
    let (w, h) = (size.0 as i64, size.1 as i64);
    let at = |x: i64, y: i64| {
        let (x, y) = match turn {
            Turn::None => (x, y),
            Turn::Right => (h - 1 - y, x),
            Turn::Half => (w - 1 - x, h - 1 - y),
            Turn::Left => (y, w - 1 - x),
        };
        let (x, y) = (x + by[0], y + by[1]);
        let inside = (0..across as i64).contains(&x) && (0..down as i64).contains(&y);
        if inside {
            first[y as usize * across + x as usize]
        } else {
            0
        }
    };
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| at(x, y))
        .collect()
}

/// Puts every tile of a page into its overview.
pub fn fill(overview: &mut Overview, plates: &[&[u8]], size: (usize, usize)) {
    for at in tiles(size) {
        let cuts: Vec<Vec<u8>> = plates.iter().map(|p| cut(p, size, at)).collect();
        let plates = cuts.iter().map(Vec::as_slice).collect();
        let part = overview.part(&Tile { at, plates }).unwrap();
        overview.put(part).unwrap();
    }
}

/// A page to be placed: its overview and its plates kept.
pub struct Shown {
    pub overview: Overview,
    pub kept: Kept,
}

impl Shown {
    /// The page whole; `order` names the plates of the overview.
    pub fn new(sheet: &Sheet, first_ppi: u32, order: &[usize], plates: &[&[u8]]) -> Self {
        let size = (sheet.raster.0 as usize, sheet.raster.1 as usize);
        let mut overview = Overview::new(sheet, first_ppi, order).unwrap();
        fill(&mut overview, plates, size);
        let plates: Vec<Vec<u8>> = plates.iter().map(|p| p.to_vec()).collect();
        Self {
            overview,
            kept: keep(&plates, size),
        }
    }

    /// A page of one plate, the resolution its own.
    pub fn one(sheet: &Sheet, plate: &[u8]) -> Self {
        Self::new(sheet, sheet.ppi, &[0], &[plate])
    }

    pub fn page(&self) -> ifpdf_view_compare::Page<'_> {
        ifpdf_view_compare::Page {
            overview: &self.overview,
            kept: &self.kept,
        }
    }
}

/// The second page placed on the first at the ratio 1, not stopped.
pub fn placed(by_trim: &ByTrim, first: &Shown, second: &Shown) -> Result<Placed, Fault> {
    let placed = by_picture(by_trim, 1.0, first.page(), second.page(), &|| false)?;
    Ok(placed.unwrap())
}

/// Letters of a kind: a stem and some of four strokes, drawn by lot.
pub fn text(plate: &mut Plate, [x, y]: [f64; 2], count: usize, high: f64, seed: u64) {
    let mut lot = Lot(seed * 7919 + 13);
    for _ in 0..4 {
        lot.next();
    }
    let half = high / 2.0;
    for n in 0..count {
        let x = x + n as f64 * high * 0.8;
        let strokes = [
            [x, y, x, y + high],
            [x, y, x + half, y],
            [x, y + half, x + half, y + half],
            [x, y + high, x + half, y + high],
            [x + half, y, x + half, y + high],
        ];
        let drawn = lot.next();
        let drawn: Vec<[f64; 4]> = (strokes.into_iter().enumerate())
            .filter(|(n, _)| *n == 0 || drawn >> (8 + n) & 1 == 1)
            .map(|(_, stroke)| stroke)
            .collect();
        plate.strokes(&drawn, (high / 8.0).max(1.5), 1.0);
    }
}

/// The lines of a carton blank in a box, the same when turned by half.
pub fn blank(plate: &mut Plate, [x0, y0, x1, y1]: [f64; 4], wide: f64) {
    let r = wide / 2.0;
    for x in [0.0, 0.26, 0.5, 0.74, 1.0].map(|v| x0 + v * (x1 - x0)) {
        plate.rect([x - r, y0 - r, x + r, y1 + r], 1.0);
    }
    for y in [0.0, 0.24, 0.76, 1.0].map(|v| y0 + v * (y1 - y0)) {
        plate.rect([x0 - r, y - r, x1 + r, y + r], 1.0);
    }
}

/// Square dots of a period over the whole page, moved.
pub fn dots(plate: &mut Plate, period: f64, [x, y]: [f64; 2]) {
    let side = (period / 2.0).round();
    let starts = |from: f64, whole: usize| {
        let from = from.rem_euclid(period) - period;
        (0..(whole as f64 / period).ceil() as usize + 2).map(move |n| from + n as f64 * period)
    };
    for y in starts(y, plate.h) {
        for x in starts(x, plate.w) {
            plate.rect([x, y, x + side, y + side], 0.8);
        }
    }
}

/// A page of a file: its sheet and its plates, one an ink.
#[derive(Clone)]
pub struct Page {
    pub sheet: Sheet,
    pub plates: Vec<Vec<u8>>,
}

impl Page {
    pub fn size(&self) -> (usize, usize) {
        (self.sheet.raster.0 as usize, self.sheet.raster.1 as usize)
    }
}

pub fn page(inks: &[(&str, &Plate)]) -> Page {
    let names: Vec<&str> = inks.iter().map(|ink| ink.0).collect();
    Page {
        sheet: sheet((inks[0].1.w, inks[0].1.h), &names),
        plates: inks.iter().map(|ink| ink.1.bytes()).collect(),
    }
}

/// A page of one ink.
pub fn drawn(draw: impl FnOnce(&mut Plate)) -> Page {
    let mut plate = Plate::new(700, 600);
    draw(&mut plate);
    page(&[("Plum", &plate)])
}

/// The second page's corner moved by so many pixels at 300 ppi.
pub fn at(turn: Turn, by: [f64; 2]) -> Placement {
    Placement {
        turn,
        shift: by.map(|v| v * 72.0 / 300.0),
        ratio: 1.0,
    }
}

pub const IN_PLACE: Placement = Placement {
    turn: Turn::None,
    shift: [0.0; 2],
    ratio: 1.0,
};

/// Each ink with the one at the same place, of two pages with as many.
pub fn paired(first: &Page) -> Mode {
    let inks = 0..first.sheet.inks.len();
    Mode::Inks(inks.map(|n| Pair::new(Some(n), Some(n)).unwrap()).collect())
}

/// A comparison of two pages kept whole, no zone run.
pub fn planned(
    first: &Page,
    second: &Page,
    mode: Mode,
    at: Placement,
    settings: &Settings,
) -> (Plan, [Kept; 2]) {
    let plan = Plan::new(&first.sheet, &second.sheet, mode, at, settings).unwrap();
    let kept = [first, second].map(|page| keep(&page.plates, page.size()));
    (plan, kept)
}
