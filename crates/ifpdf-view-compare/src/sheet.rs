//! What comes in: the page of a file, its inks, its tiles.

use std::fmt;

/// The side of a tile and of a zone, in pixels, as View's tiles are.
pub const TILE: u32 = 256;

/// The longest side of a raster, in pixels: 5.5 m at 300 ppi, 23.1 m at 72 ppi. A page of a PDF may be
/// longer by its `/UserUnit` (ISO 32000-2, 7.7.3.3).
pub const MAX_SIDE: u32 = 1 << 16;

/// Which of the two files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    First,
    Second,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InkKind {
    Process,
    Spot,
    Varnish,
    Technical,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ink {
    pub name: String,
    pub kind: InkKind,
    /// The color of the solid, where it is known.
    pub lab: Option<[f32; 3]>,
}

/// The page of a file as it is drawn. Points "as shown" have their origin at the page's top left corner and y down;
/// the pixel (x, y) covers `x * 72 / ppi` and on.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub raster: (u32, u32),
    pub ppi: u32,
    /// From points as shown to the default user space: `x' = a x + c y + e`, `y' = b x + d y + f`.
    pub to_page: [f64; 6],
    /// The trim box in points as shown: left, top, right, bottom.
    pub trim: Option<[f64; 4]>,
    pub inks: Vec<Ink>,
}

impl Sheet {
    pub(crate) fn check(&self) -> Result<(), Fault> {
        check_raster(self.raster)?;
        let matrix = self.to_page.iter().all(|v| v.is_finite());
        let trim = self.trim.is_none_or(|[l, t, r, b]| {
            [l, t, r, b].iter().all(|v| v.is_finite()) && l < r && t < b
        });
        let labs =
            (self.inks.iter().filter_map(|i| i.lab)).all(|l| l.iter().all(|v| v.is_finite()));
        if matrix && trim && labs && (1..=100_000).contains(&self.ppi) {
            Ok(())
        } else {
            Err(Fault::Value)
        }
    }

    /// Points a pixel.
    pub fn step(&self) -> f64 {
        72.0 / f64::from(self.ppi)
    }

    /// The page's width and height in points: those of its raster, so that turns are exact on pixels. Of its box they
    /// may be up to a pixel off.
    pub fn extent(&self) -> [f64; 2] {
        [
            f64::from(self.raster.0) * self.step(),
            f64::from(self.raster.1) * self.step(),
        ]
    }

    /// A rectangle of pixels in the default user space: left, bottom, right, top.
    pub(crate) fn on_page(&self, [x0, y0, x1, y1]: [i64; 4]) -> [f64; 4] {
        let [a, b, c, d, e, f] = self.to_page;
        let step = self.step();
        let at = |x: i64, y: i64| {
            let (x, y) = (x as f64 * step, y as f64 * step);
            (a * x + c * y + e, b * x + d * y + f)
        };
        let (p, q, r, s) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
        [
            p.0.min(q.0).min(r.0).min(s.0),
            p.1.min(q.1).min(r.1).min(s.1),
            p.0.max(q.0).max(r.0).max(s.0),
            p.1.max(q.1).max(r.1).max(s.1),
        ]
    }
}

pub(crate) fn check_raster((w, h): (u32, u32)) -> Result<(), Fault> {
    if w == 0 || h == 0 {
        Err(Fault::Empty)
    } else if w > MAX_SIDE || h > MAX_SIDE {
        Err(Fault::TooLarge)
    } else {
        Ok(())
    }
}

/// A tile of [`TILE`] pixels from the page's corner, the last of a row and of a column shorter.
#[derive(Debug, Clone)]
pub struct Tile<'a> {
    /// Its column and row.
    pub at: (u32, u32),
    /// A plate an ink of the sheet, rows from the top.
    pub plates: Vec<&'a [u8]>,
}

/// The size in pixels of the tile at a column and row; none off the page.
pub fn tile_size(raster: (u32, u32), at: (u32, u32)) -> Option<(u32, u32)> {
    let side = |whole: u32, n: u32| {
        let left = whole.checked_sub(n.checked_mul(TILE)?)?;
        (left > 0).then_some(left.min(TILE))
    };
    Some((side(raster.0, at.0)?, side(raster.1, at.1)?))
}

/// The columns and rows of tiles.
pub(crate) fn tiles_of(raster: (u32, u32)) -> (usize, usize) {
    (
        raster.0.div_ceil(TILE) as usize,
        raster.1.div_ceil(TILE) as usize,
    )
}

/// Why something cannot be done. It says nothing of the pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// A raster of no pixels.
    Empty,
    /// A tile off the page or a plate of a wrong length.
    Tile,
    /// A wrong count of plates or of `InPlanes`, or an ink that is not there or named twice.
    Count,
    /// A number that is not finite or out of its range.
    Value,
    /// Over the bound of memory or of a raster's side: the next lower resolution may do.
    TooLarge,
    /// Resolutions that do not answer to the ratio.
    Grid,
    /// The pages as placed have no common part.
    Apart,
    /// Neither page has an ink.
    NoInks,
    /// No ink is paired.
    NoPair,
    /// Of another plan, or of a page of another size.
    Stale,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Fault {}
