//! The numbers a comparison is run with.

use crate::sheet::Fault;

/// The greatest tolerance, in pixels: at 3 exchanged digits of 6 pt at 300 ppi would go unseen.
pub const MAX_TOLERANCE: u32 = 2;

/// The least height of digits, in pixels, at which every exchange is told, by the tolerance 0, 1 and 2: calculated
/// on made digits of solid ink, strokes of 1/12 to 1/5 of the height.
const DIGITS: [u32; 3] = [0, 12, 22];

/// What is fixed for a run: another value needs the plates again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// How far an edge may move and still be no difference, in pixels, 0 to [`MAX_TOLERANCE`]. A guess.
    pub tolerance: u32,
    /// Below it nothing is a difference, by inks, percent. A guess.
    pub floor_percent: f64,
    /// Below it nothing is a difference, by color, Delta E. A guess, but over one step of 8 bits on all three
    /// planes, which gives at most 1.8.
    pub floor_delta: f64,
    /// The most bytes of differences for the caller to keep; nothing in this crate reads it. A guess.
    pub bytes: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tolerance: 1,
            floor_percent: 1.0,
            floor_delta: 2.0,
            bytes: 256 << 20,
        }
    }
}

impl Settings {
    pub(crate) fn check(&self) -> Result<(), Fault> {
        let inks = (0.2..=100.0).contains(&self.floor_percent);
        let color = (0.5..=100.0).contains(&self.floor_delta);
        if inks && color && self.tolerance <= MAX_TOLERANCE {
            Ok(())
        } else {
            Err(Fault::Value)
        }
    }

    /// The least height of digits told apart, in pixels.
    pub fn digits(&self) -> u32 {
        DIGITS.get(self.tolerance as usize).copied().unwrap_or(0)
    }
}

/// A strength of `percent` of ink: 255 is solid.
pub fn of_percent(percent: f64) -> u8 {
    (2.55 * percent).round().clamp(0.0, 255.0) as u8
}

/// A strength of a Delta E, a step for each half, rounded down.
pub fn of_delta(delta: f64) -> u8 {
    (2.0 * delta).floor().clamp(0.0, 255.0) as u8
}
