//! Barcodes on a plate of a page: every linear and
//! matrix code of it found and read, and what looks like a code and could not be read.
//!
//! The finder and the reader of the linear types are our own, by the published tables of GS1; the
//! cells of a matrix code found here are decoded by a library, whose types stay inside
//! (`cells.rs`). No interface, no page, no ink: a plate as bits comes in, codes in its pixels come
//! out. Which plates are read, when, and what is drawn again at a higher resolution is the
//! business of the commands.
//!
//! The crate follows the rules of the workspace (`ifpdf-view-drawing`, G1 to G4).

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod bits;
mod cells;
mod components;
mod find;
mod gs1;
mod linear;
mod look;
mod matrix;
mod pharmacode;
pub mod shape;
mod tables;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;
mod upright;
mod zones;

pub use bits::{Bits, DARK, SIDE};
pub use find::{Page, both, read, read_turned, together};
pub use gs1::{Part, parts};
pub use pharmacode::reversed;

/// Millimeters around a straight place that its second look reads.
pub const AROUND: f64 = 4.7;
const _: () = assert!(AROUND > look::RUN);

/// The types read. A name of GS1 is the same symbol with FNC1 in its first place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Type {
    Ean13,
    Ean8,
    UpcA,
    UpcE,
    /// ITF of 14 digits, the last a check digit.
    Itf14,
    /// Any other number of digits, with no check asked.
    Itf,
    Code128,
    Gs1_128,
    Code39,
    /// One track; no start or end, so read both ways ([`reversed`]).
    Pharmacode,
    DataMatrix,
    Gs1DataMatrix,
    Qr,
    Gs1Qr,
}

/// What a code's own check says.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Verdict {
    /// The type has none, or an optional one that cannot be told from content.
    None,
    Right,
    /// The check digit, or the value of Code 128's check character.
    Wrong {
        found: String,
        expected: String,
    },
}

/// A code read.
#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub kind: Type,
    /// The content, the separators of a GS1 code as the character 29.
    pub text: String,
    /// The two or five digits beside an EAN or UPC code.
    pub add_on: Option<String>,
    pub verdict: Verdict,
    /// Pixels of the plate, from the code's own lower left corner, clockwise.
    pub corners: [[f64; 2]; 4],
    /// The bars are left open in the ink.
    pub light: bool,
    /// Pixels; not shown yet.
    pub(crate) module: f64,
    pub(crate) gain: f64,
    /// Something stands in its quiet zone, within 5 modules of an ITF-14 or a UPC-E. False says
    /// nothing of the zone: no other type is looked at so, and the standards ask for wider margins.
    pub tight: bool,
}

impl Code {
    /// Whether both are one code: the same type and content at the same place, as two plates or
    /// both colors of one give it.
    pub fn same(&self, other: &Code) -> bool {
        let ([x, y], [u, v]) = (center(self), center(other));
        self.reads(other) && (x - u).hypot(y - v) <= 5.0 * self.module.max(other.module)
    }

    /// Whether `other` is this code as [`together`] has it: the same, or one of its type and content
    /// where the middle of one lies in the other, a module around, for two codes never cover one
    /// place. Then the corners of the better reading are its own from here on, a Pharmacode's `text`
    /// with them: of the one that does not slant, else, where they stand apart, of the larger; its
    /// content, verdict and rank stay. The word of a quiet zone not free comes from either.
    pub fn join(&mut self, other: &Code) -> bool {
        let has = |code: &Code, at: [f64; 2]| within(&code.corners, code.module, at);
        let same = self.same(other);
        let within = has(self, center(other)) || has(other, center(self));
        if !(same || within && self.reads(other)) {
            return false;
        }
        self.tight |= other.tight;
        let room = |code: &Code| {
            let [c0, c1, _, c3] = code.corners;
            (c1[0] - c0[0]).hypot(c1[1] - c0[1]) * (c3[0] - c0[0]).hypot(c3[1] - c0[1])
        };
        let better = match (self.slants(), other.slants()) {
            (true, false) => true,
            (false, true) => false,
            _ => !same && room(other) > room(self),
        };
        if better {
            self.corners = other.corners;
            if self.kind == Type::Pharmacode {
                self.text.clone_from(&other.text);
            }
        }
        true
    }

    /// Whether it is a sliver of a turned code: a reading by straight lines, at a slant.
    pub fn slants(&self) -> bool {
        slant(&self.corners) > zones::STRAIGHT
    }

    /// Whether both have one type and content.
    pub(crate) fn reads(&self, other: &Code) -> bool {
        self.kind == other.kind
            && (self.text == other.text || self.other_reading().as_deref() == Some(&other.text))
    }

    /// A Pharmacode's reading from its other end (`text` being its first): its two readings may
    /// come in either order, a straight one at a slant and one by its bars on two sides of a
    /// quarter turn.
    fn other_reading(&self) -> Option<String> {
        (self.kind == Type::Pharmacode)
            .then(|| reversed(&self.text))
            .flatten()
    }

    /// A Pharmacode with its turn brought to 270 to 359 or 0 to 89: where it would be 90 to 269,
    /// its corners go round by two and `text` becomes its other reading, for a half turn gives the
    /// same code read the other way. The straight
    /// reading and the turned one alike; any other code as it is.
    pub(crate) fn upward(mut self) -> Code {
        if (90..270).contains(&self.turn())
            && let Some(other) = self.other_reading()
        {
            self.corners.rotate_left(2);
            self.text = other;
        }
        self
    }

    /// The rectangle around it, `[x0, y0, x1, y1]`.
    pub fn rect(&self) -> [f64; 4] {
        around(&self.corners)
    }

    /// Whether the point lies within its corners.
    pub fn holds(&self, point: [f64; 2]) -> bool {
        within(&self.corners, 0.0, point)
    }

    /// Whole degrees from 0 to 359, clockwise as the plate is seen, of its upward side (its
    /// corners 0 to 1); within 2° of a quarter turn that quarter turn, for the ends of a line stand
    /// to a pixel.
    ///
    ///
    pub fn turn(&self) -> u16 {
        let [c0, c1, ..] = self.corners;
        let up = [c1[0] - c0[0], c1[1] - c0[1]];
        let angle = up[0].atan2(-up[1]).to_degrees().rem_euclid(360.0);
        let quarter = (angle / 90.0).round() * 90.0;
        let near = (angle - quarter).abs() <= SNAP || slant(&self.corners) > zones::STRAIGHT;
        let turn = if near { quarter } else { angle.round() };
        (turn as u16) % 360
    }
}

/// Degrees within which a turn is the quarter turn near it.
const SNAP: f64 = 2.0;

/// How far the angle between the sides 0 to 1 and 0 to 3 lies from a right one, in degrees.
pub(crate) fn slant(corners: &[[f64; 2]; 4]) -> f64 {
    let [c0, c1, _, c3] = corners;
    let (up, foot) = (
        [c1[0] - c0[0], c1[1] - c0[1]],
        [c3[0] - c0[0], c3[1] - c0[1]],
    );
    let cross = up[0] * foot[1] - up[1] * foot[0];
    let dot = up[0] * foot[0] + up[1] * foot[1];
    (90.0 - cross.abs().atan2(dot).to_degrees()).abs()
}

/// The corners of a rectangle `[x0, y0, x1, y1]`, from its lower left, clockwise.
pub(crate) fn square([x0, y0, x1, y1]: [f64; 4]) -> [[f64; 2]; 4] {
    [[x0, y1], [x0, y0], [x1, y0], [x1, y1]]
}

/// Whether the point lies within four corners in turn, each side moved `by` outward.
pub fn within(corners: &[[f64; 2]; 4], by: f64, [x, y]: [f64; 2]) -> bool {
    // The signed area tells which way round they go.
    let next = |index: usize| corners.get((index + 1) % 4).copied().unwrap_or_default();
    let mut area = 0.0;
    for (index, [ax, ay]) in corners.iter().enumerate() {
        let [u, v] = next(index);
        area += ax * v - u * ay;
    }
    let way = area.signum();
    corners.iter().enumerate().all(|(index, [ax, ay])| {
        let [u, v] = next(index);
        let long = (u - ax).hypot(v - ay).max(1e-9);
        // Within when the point is on the inner side of each, or no farther than `by` beyond it.
        way * ((u - ax) * (y - ay) - (v - ay) * (x - ax)) / long >= -by
    })
}

/// The rectangle around four corners, `[x0, y0, x1, y1]`.
fn around(corners: &[[f64; 2]; 4]) -> [f64; 4] {
    let none = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    corners.iter().fold(none, |[x0, y0, x1, y1], [x, y]| {
        [x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)]
    })
}

fn center(code: &Code) -> [f64; 2] {
    let [x0, y0, x1, y1] = code.rect();
    [(x0 + x1) / 2.0, (y0 + y1) / 2.0]
}

/// A place to look at again at a higher resolution: what looks like a code and was not read, or a
/// code read with doubt.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// `[x0, y0, x1, y1]` in pixels.
    pub rect: [f64; 4],
    /// The reading in doubt: its module under 3 pixels, or a failed check at a first look, under 6
    /// pixels, or with the bars off their widths in one place, as damage leaves them. It is
    /// nobody's fault yet.
    pub read: Option<Code>,
    /// The resolution of the second look, in ppi: 1200, or 600 for a matrix code, whose rows
    /// drawn with gaps fall apart above it.
    pub again: f64,
    /// Whether it may be told as "looks like a barcode, not read" when the second look reads
    /// nothing: 4 mm high and more, or read with doubt.
    pub told: bool,
    /// Its own corners, `rect` the rectangle around them: of a turned place, along it.
    pub corners: [[f64; 2]; 4],
    /// Degrees clockwise of a turned place's bars or side, its second look read by
    /// [`read_turned`]; 0 a straight place.
    pub turn: f64,
}

impl Place {
    /// A straight place.
    pub(crate) fn straight(rect: [f64; 4], read: Option<Code>, again: f64, told: bool) -> Place {
        Place {
            rect,
            read,
            again,
            told,
            corners: square(rect),
            turn: 0.0,
        }
    }

    /// The rectangle its second look reads, `[x0, y0, x1, y1]` in pixels at `again` (its own
    /// pixels times `again / ppi`, `ppi` its own resolution): a straight place's rectangle and
    /// [`AROUND`]; a turned place's upright area, as [`read_turned`] draws it.
    pub fn look(&self, ppi: f64) -> [f64; 4] {
        let by = self.again / ppi;
        match self.turned() {
            Some(mut turned) => {
                turned.corners = turned.corners.map(|corner| corner.map(|side| side * by));
                find::look_area(&turned, self.again)
            }
            None => {
                let around = AROUND * self.again / 25.4;
                let [x0, y0, x1, y1] = self.rect.map(|side| side * by);
                [x0 - around, y0 - around, x1 + around, y1 + around]
            }
        }
    }

    /// The candidate its second look reads, for a turned place.
    pub fn turned(&self) -> Option<Turned> {
        (self.turn != 0.0).then_some(Turned {
            corners: self.corners,
            turn: self.turn,
            matrix: self.again != find::AGAIN,
        })
    }
}

/// Where a code may stand at an angle: a zone of a linear code
/// whose bars stand beyond `STRAIGHT` from a quarter turn, or a component of a matrix code.
#[derive(Clone, Debug, PartialEq)]
pub struct Turned {
    /// Pixels, along it.
    pub corners: [[f64; 2]; 4],
    /// Degrees clockwise of the direction across its bars, or of a side of a matrix code.
    pub turn: f64,
    pub matrix: bool,
}

/// What [`read`] finds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub codes: Vec<Code>,
    pub places: Vec<Place>,
    /// What the edge of the area cuts, at its sides that are not the page's own edge:
    /// a larger area may read it.
    pub cut: Vec<Cut>,
    /// The zones of linear codes at an angle that [`read`] has found and not read: for
    /// [`read_turned`].
    pub turned: Vec<Turned>,
    /// In the page's search, the Pharmacodes it does not list for their bars, as high as a frame
    /// asks and lower than the search does (3 to 5 mm), read sure and whole: a frame on the page
    /// shows those inside it with the page's answers, without reading again.
    /// Never listed by
    /// the search.
    pub held: Vec<Code>,
}

/// Something the edge of the area cuts.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    /// `[x0, y0, x1, y1]` in pixels.
    pub rect: [f64; 4],
    /// A code by its looks, which may be told as one not read; not a side alone, which a fine
    /// screen has too, nor a zone at an angle that cannot be drawn upright and may be a table's
    /// rules: a frame grows by either, and nothing is told.
    pub told: bool,
}

impl Answer {
    /// The same in the pixels of another resolution, `by` times as fine.
    pub fn scaled(mut self, by: f64) -> Answer {
        for code in &mut self.codes {
            code.scale(by);
        }
        for place in &mut self.places {
            place.rect = place.rect.map(|side| side * by);
            place.corners = place.corners.map(|corner| corner.map(|side| side * by));
            if let Some(code) = &mut place.read {
                code.scale(by);
            }
        }
        for cut in &mut self.cut {
            cut.rect = cut.rect.map(|side| side * by);
        }
        for turned in &mut self.turned {
            turned.corners = turned.corners.map(|corner| corner.map(|side| side * by));
        }
        for code in &mut self.held {
            code.scale(by);
        }
        self
    }
}

impl Code {
    fn scale(&mut self, by: f64) {
        self.corners = self.corners.map(|corner| corner.map(|side| side * by));
        self.module *= by;
        self.gain *= by;
    }
}
