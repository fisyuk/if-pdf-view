//! The print of the highlights in flexography by three numbers:
//! an ink weaker than the minimum dot does not print, the minimum dot comes out larger
//! than asked, and the gain falls away to nothing at the end of its range.
//!
//!

use std::collections::BTreeMap;
use std::sync::Arc;

use ifpdf_view_drawing::Table;

use crate::curve::{Curve, Of};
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
    /// The minimum dot in effect, never under the least first printing point of the curve's file.
    pub dot: u32,
    /// Prints at, where it is on.
    pub prints: Option<u32>,
    /// The curve chosen for a spot ink, by its name, where it is not the common one; empty with
    /// one curve for all inks.
    pub inks: BTreeMap<String, Of>,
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

    /// By which curve `ink` prints: a process ink by its own where the file has one,
    /// any other by the one chosen for it; the common one with one curve, and by the numbers,
    /// which are one for all.
    pub fn of(&self, ink: &str) -> Of {
        match self {
            Flexo::Curve(curved) if curved.curve.per_ink() => Of::process(ink)
                .or_else(|| curved.inks.get(ink).copied())
                .unwrap_or_default(),
            _ => Of::Common,
        }
    }

    /// The tenths of a percent under which `ink` is lost at a minimum dot of `dot`: the larger of
    /// it and the first printing point of the ink's own curve; none, the ink never prints, its
    /// solid too. By the numbers and by one curve `dot` itself.
    pub fn dot_of(&self, ink: &str, dot: u32) -> Option<u32> {
        self.dot_by(self.of(ink), dot)
    }

    /// [`Flexo::dot_of`] of the inks that print by the curve `of`.
    fn dot_by(&self, of: Of, dot: u32) -> Option<u32> {
        match self {
            Flexo::Curve(curved) if curved.curve.per_ink() => {
                match curved.curve.first(of, curved.compensated) {
                    u32::MAX => None,
                    first => Some(dot.max(first)),
                }
            }
            _ => Some(dot),
        }
    }

    /// The percent on the print of a tint of `percent` of `ink` in the file. By a curve: nothing
    /// where the ink is lost ([`Flexo::dot_of`]), then the larger of the curve and Prints at,
    /// which a minimum dot of 0 turns off.
    pub fn on_print(&self, ink: &str, percent: f64) -> f64 {
        match self.dot_of(ink, self.dot()) {
            Some(dot) => self.printed(self.of(ink), dot, percent),
            None => 0.0,
        }
    }

    /// The print of a tint by the curve `of`, nothing under `dot`.
    fn printed(&self, of: Of, dot: u32, percent: f64) -> f64 {
        let Flexo::Curve(curved) = self else {
            return match self {
                Flexo::Numbers(numbers) => numbers.on_print(percent),
                Flexo::Curve(_) => percent,
            };
        };
        if percent < f64::from(dot) / 10.0 {
            return 0.0;
        }
        let print = curved.curve.on_print(of, percent, curved.compensated);
        match curved.prints.filter(|_| curved.dot > 0) {
            Some(prints) => print.max(f64::from(prints) / 10.0),
            None => print,
        }
    }

    /// The print of each sample of `ink`'s plate. Lost is what Highlight Break marks, a sample over
    /// 0 and under [`dot`] of the ink's own minimum dot ([`Flexo::dot_of`]). A sample holds the
    /// tints cut down to it, so it reads as the middle of them, 255 as 100 %, and never under the
    /// minimum dot it passed; its print goes back to a sample as a tint does.
    pub fn table(&self, ink: &str) -> Table {
        self.table_by(self.of(ink))
    }

    /// [`Flexo::table`] of the inks that print by the curve `of` ([`Flexo::of`]).
    pub fn table_by(&self, of: Of) -> Table {
        let mut table = [0; 256];
        let Some(tenths) = self.dot_by(of, self.dot()) else {
            return table;
        };
        let (least_sample, least) = (dot(tenths), f64::from(tenths) / 10.0);
        for (v, out) in (0..=u8::MAX).zip(&mut table) {
            if v == 0 || v < least_sample {
                continue;
            }
            let middle = match v {
                u8::MAX => 100.0,
                _ => f64::from(256 * u32::from(v) + 128) / 65535.0 * 100.0,
            };
            let sixteen = (65535.0 * self.printed(of, tenths, middle.max(least)) / 100.0).floor();
            *out = u8::try_from(sixteen as u32 / 256).unwrap_or(u8::MAX);
        }
        table
    }
}
