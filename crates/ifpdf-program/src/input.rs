//! What the person's hands give a program: a pointer's button, a key, the turn of a wheel.

use crate::keys::{Key, Mods};

/// A pointer button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Primary,
    Secondary,
    Middle,
}

/// A key pressed while a tool is active.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyEvent {
    pub key: Key,
    pub mods: Mods,
    /// The text the key typed, empty if none.
    pub text: String,
}

/// The logical pixels a wheel's event scrolls by for one line. On Windows and Linux a notch of
/// the mouse wheel is one line; on macOS it is not ([`notches`]).
pub const WHEEL_NOTCH: f64 = 40.0;

/// What parts of a notch may add up short by: far under the smallest part a system sends
/// (Windows: 1/120 of a notch, `WHEEL_DELTA`).
pub const NOTCH_ROUNDING: f64 = 1e-3;

/// The notches a wheel's `turn` in lines, logical pixels, stands for. macOS (`mac`) gives an
/// event for a notch, its size the system's acceleration, about 0.1 of a line for a slow one:
/// an event with a turn is one notch by its sign, and a trackpad comes in
/// pixels. Windows and Linux give lines, and a part of a line is a part of a notch.
pub fn notches(turn: f64, mac: bool) -> f64 {
    if mac && turn != 0.0 {
        turn.signum()
    } else {
        turn / WHEEL_NOTCH
    }
}

/// The logical pixels a wheel's event of `lines` stands for in a panel, where the event is passed on
/// in pixels: [`WHEEL_NOTCH`] a notch, a notch as over the page. `mac`,
/// macOS.
pub fn wheel_pixels(lines: f64, mac: bool) -> f64 {
    notches(lines * WHEEL_NOTCH, mac) * WHEEL_NOTCH
}

#[cfg(test)]
mod tests {
    use super::wheel_pixels;

    /// a slow notch on macOS, 0.1 of a line, is a whole one over the Navigator and a
    /// picture too, by its sign; a part of a line elsewhere is a part of a notch.
    #[test]
    fn a_notch_is_a_notch_in_a_panel() {
        assert_eq!(wheel_pixels(0.1, true), 40.0);
        assert_eq!(wheel_pixels(-0.1, true), -40.0);
        assert_eq!(wheel_pixels(0.5, false), 20.0);
    }
}
