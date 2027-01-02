//! The angle a page is shown turned by, beside the quarter turns of the view,
//! and a document whose pages are shown so: as with
//! [`Document::by_media`], a word of the handle that the Drawing crate reads and gives the engine. The
//! file is not changed by it, nor is [`Document::hash`].

use crate::Document;

/// A quarter turn in thousandths of a degree.
const QUARTER: i32 = 90_000;

/// The angle a page is shown turned by, after its `/Rotate`: whole thousandths of a degree clockwise,
/// −45 to 45 degrees. The view's side, mirror and quarter turns come over the turned page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Tilt(i32);

impl Tilt {
    /// An upright page.
    pub const NONE: Tilt = Tilt(0);

    /// The tilt of so many thousandths of a degree; none past 45 degrees either way.
    pub fn of(thousandths: i32) -> Option<Tilt> {
        (-QUARTER / 2..=QUARTER / 2)
            .contains(&thousandths)
            .then_some(Tilt(thousandths))
    }

    pub fn thousandths(self) -> i32 {
        self.0
    }

    /// The angle as the engine takes it.
    pub fn degrees(self) -> f64 {
        f64::from(self.0) / 1000.0
    }

    /// The sides of the box about a page of these sides turned so; of an upright page its own.
    pub fn size(self, [width, height]: [f64; 2]) -> [f64; 2] {
        if self == Tilt::NONE {
            return [width, height];
        }
        let (sin, cos) = self.sin_cos();
        [
            width * cos + height * sin.abs(),
            width * sin.abs() + height * cos,
        ]
    }

    /// The matrix `[a, b, c, d, e, f]` (`x' = a·x + c·y + e`, `y' = b·x + d·y + f`) from a page of these
    /// sides, upright, to the box about it: points from the top left of each, y down. It turns about
    /// the page's middle, which is the box's. Of an upright page it changes nothing.
    pub fn affine(self, [width, height]: [f64; 2]) -> [f64; 6] {
        if self == Tilt::NONE {
            return [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        }
        let (sin, cos) = self.sin_cos();
        // How far the page's top left corner lies from the box's: clockwise it is the lower left
        // corner that touches the box's left side, counterclockwise the upper right one its top.
        let (left, top) = ((height * sin).max(0.0), (-width * sin).max(0.0));
        [cos, sin, -sin, cos, left, top]
    }

    /// [`Tilt::affine`] after `matrix`, which leads into the upright page of these sides; of an upright
    /// page `matrix` itself, bit for bit.
    pub fn after(self, matrix: [f64; 6], sides: [f64; 2]) -> [f64; 6] {
        if self == Tilt::NONE {
            return matrix;
        }
        let [a, b, c, d, e, f] = self.affine(sides);
        let [ma, mb, mc, md, me, mf] = matrix;
        [
            a * ma + c * mb,
            b * ma + d * mb,
            a * mc + c * md,
            b * mc + d * md,
            a * me + c * mf + e,
            b * me + d * mf + f,
        ]
    }

    /// `point` turned about the corner the points are told from, y down; of an upright page itself.
    pub fn turn(self, [x, y]: [f64; 2]) -> [f64; 2] {
        if self == Tilt::NONE {
            return [x, y];
        }
        let (sin, cos) = self.sin_cos();
        [x * cos - y * sin, x * sin + y * cos]
    }

    /// The same angle the other way.
    pub fn back(self) -> Tilt {
        Tilt(-self.0)
    }

    /// The turn of the picture as it is seen, in degrees clockwise, −45 to 315, over `turns` quarter
    /// turns of a picture that is `mirrored` or not: at most two decimals and no more than it needs;
    /// three where the page is off the level and two would tell the number of a level one.
    pub fn told(self, turns: u8, mirrored: bool) -> String {
        let seen = QUARTER * i32::from(turns % 4) + if mirrored { -self.0 } else { self.0 };
        // To the nearest hundredth, the half away from 0.
        let hundredths = (seen + 5 * seen.signum()) / 10 * 10;
        let level = hundredths % QUARTER == 0;
        let told = if self != Tilt::NONE && level {
            seen
        } else {
            hundredths
        };
        let text = format!("{:.3}", f64::from(told) / 1000.0);
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }

    /// The quarter turns, 0 to 3, and the tilt under which a picture that is `mirrored` or not is seen
    /// turned by `degrees` clockwise, −360 to 360: the nearest quarter, at exactly half way the one
    /// nearer to 0, and the rest. None for what is no such number.
    pub fn apart(degrees: f64, mirrored: bool) -> Option<(u8, Tilt)> {
        if !(-360.0..=360.0).contains(&degrees) {
            return None;
        }
        let seen = (degrees * 1000.0).round() as i32;
        // Of 45 and a thousandth on the quarter is the nearer one.
        let quarters = (seen.abs() + QUARTER / 2 - 1) / QUARTER * seen.signum();
        let rest = seen - quarters * QUARTER;
        let tilt = Tilt::of(if mirrored { -rest } else { rest })?;
        Some((u8::try_from(quarters.rem_euclid(4)).ok()?, tilt))
    }

    fn sin_cos(self) -> (f64, f64) {
        self.degrees().to_radians().sin_cos()
    }
}

impl Document {
    /// This document with its pages shown turned by `tilt`. A clone: what of it depends on the angle
    /// is told apart by `ifpdf_view_drawing::Drawn::tilt`.
    pub fn tilted(&self, tilt: Tilt) -> Document {
        Document {
            tilt,
            ..self.clone()
        }
    }

    /// Whether its pages can be shown turned by any angle: a PDF's, and those of a format whose reader
    /// draws them so ([`crate::FormatFile::turns`]).
    pub fn turns(&self) -> bool {
        self.format().is_none_or(|file| file.turns())
    }

    /// The angle the pages are shown turned by ([`Document::tilted`]).
    pub fn tilt(&self) -> Tilt {
        self.tilt
    }
}

#[cfg(test)]
mod tests {
    use super::Tilt;

    /// the number told is the turn as it is seen, and a page off the level is never
    /// told as a level one; a number typed is taken apart into the quarter turns and the rest.
    #[test]
    fn an_angle_is_told_as_it_is_seen() {
        for (thousandths, turns, mirrored, told) in [
            (0, 0, false, "0"),
            (0, 3, true, "270"),
            (297, 0, false, "0.3"),
            (3, 0, false, "0.003"),
            (2, 1, false, "90.002"),
            (-300, 0, false, "-0.3"),
            (-300, 0, true, "0.3"),
            (45_000, 3, false, "315"),
        ] {
            let tilt = Tilt::of(thousandths).expect("within 45 degrees");
            assert_eq!(tilt.told(turns, mirrored), told, "{thousandths}, {turns}");
        }
        for (typed, mirrored, turns, thousandths) in [
            (45.0, false, 0, 45_000),
            (50.0, false, 1, -40_000),
            (50.0, true, 1, 40_000),
            (-135.0, false, 3, -45_000),
            (-360.0, false, 0, 0),
        ] {
            let apart = Tilt::apart(typed, mirrored).map(|(turns, tilt)| (turns, tilt.0));
            assert_eq!(apart, Some((turns, thousandths)), "{typed}, {mirrored}");
        }
        assert_eq!(Tilt::apart(360.5, false), None);
        assert_eq!(Tilt::apart(f64::NAN, false), None);
    }
}
