//! The print of the highlights in flexography by three numbers:
//! an ink weaker than the minimum dot does not print, the minimum dot comes out larger
//! than asked, and the gain falls away to nothing at the end of its range.
//!
//!

use std::sync::Arc;

use ifpdf_view_drawing::Table;

use crate::curve::Curve;
use crate::dot;

/// What the minimum dot prints at in tenths of a percent: the default.
pub const PRINTS: u32 = 50;
/// The percent up to which the print strengthens the highlights, in tenths: the default, the
/// most.
pub const RANGE: [u32; 2] = [500, 1000];

/// The numbers of the print in tenths of a percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Numbers {
    /// The minimum dot: the weakest tint of the file that prints; 0, the print is the file.
    pub dot: u32,
    /// What it comes out as on the print.
    pub prints: u32,
    /// From here up the print is the file's, and from the minimum dot up where that is larger.
    pub range: u32,
}

impl Numbers {
    /// What the minimum dot prints at in effect: the larger of the two numbers, for nothing
    /// printed looks weaker than the minimum dot.
    pub fn step(&self) -> u32 {
        self.prints.max(self.dot)
    }

    /// Whether `prints` has something to act on: there is a minimum dot, and the gain's range
    /// begins over it.
    pub fn gains(&self) -> bool {
        0 < self.dot && self.dot < self.range
    }

    /// The percent on the print of a tint of `percent` in the file: nothing under the minimum
    /// dot; from it the gain, falling in a line to the end of its range; the file's own after.
    pub fn on_print(&self, percent: f64) -> f64 {
        let [dot, step, range] = [self.dot, self.step(), self.range].map(|t| f64::from(t) / 10.0);
        if percent < dot {
            return 0.0;
        }
        if !self.gains() || percent >= range {
            return percent;
        }
        percent + (step - dot) * (range - percent) / (range - dot)
    }
}

/// The print in effect by a curve of the press, tenths of a percent.
#[derive(Clone, Debug, PartialEq)]
pub struct Curved {
    pub curve: Arc<Curve>,
    /// The print of plates made with the file's compensation; where it has none, the points'.
    pub compensated: bool,
    /// The minimum dot in effect, never under the curve's first printing point.
    pub dot: u32,
    /// Prints at, where it is on.
    pub prints: Option<u32>,
}

/// What the print of the highlights goes by.
#[derive(Clone, Debug, PartialEq)]
pub enum Flexo {
    Numbers(Numbers),
    Curve(Curved),
}

impl Flexo {
    /// The minimum dot in effect, in tenths of a percent.
    pub fn dot(&self) -> u32 {
        match self {
            Flexo::Numbers(numbers) => numbers.dot,
            Flexo::Curve(curved) => curved.dot,
        }
    }

    /// The percent on the print of a tint of `percent` in the file. By a curve: nothing under
    /// the minimum dot, then the larger of the curve and Prints at, which a minimum dot of 0
    /// turns off.
    pub fn on_print(&self, percent: f64) -> f64 {
        let Flexo::Curve(curved) = self else {
            return match self {
                Flexo::Numbers(numbers) => numbers.on_print(percent),
                Flexo::Curve(_) => percent,
            };
        };
        if percent < f64::from(curved.dot) / 10.0 {
            return 0.0;
        }
        let print = curved.curve.on_print(percent, curved.compensated);
        match curved.prints.filter(|_| curved.dot > 0) {
            Some(prints) => print.max(f64::from(prints) / 10.0),
            None => print,
        }
    }

    /// The print of each sample of a plate. Lost is what Highlight Break marks, a sample over 0
    /// and under [`dot`] of the minimum dot. A sample holds the tints cut down to it, so it reads
    /// as the middle of them, 255 as 100 %, and never under the minimum dot it passed; its print
    /// goes back to a sample as a tint does.
    pub fn table(&self) -> Table {
        let (dot, least) = (dot(self.dot()), f64::from(self.dot()) / 10.0);
        let mut table = [0; 256];
        for (v, out) in (0..=u8::MAX).zip(&mut table) {
            if v == 0 || v < dot {
                continue;
            }
            let middle = match v {
                u8::MAX => 100.0,
                _ => f64::from(256 * u32::from(v) + 128) / 65535.0 * 100.0,
            };
            let sixteen = (65535.0 * self.on_print(middle.max(least)) / 100.0).floor();
            *out = u8::try_from(sixteen as u32 / 256).unwrap_or(u8::MAX);
        }
        table
    }
}
