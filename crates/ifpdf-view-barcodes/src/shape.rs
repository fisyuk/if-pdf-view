//! What a measure of a code needs of the reader's inside: how a
//! code read is made and stands on its plate. That and no more.

use crate::Code;

/// The bits of a plate over an area.
pub use crate::find::Field;
/// Whether a type is of bars, not of cells.
pub use crate::find::is_linear;
/// A bar or a space of a linear code by its decoded character.
pub use crate::linear::Element;
/// The elements of a linear code by its content.
pub use crate::linear::elements;
/// The places of EAN's and UPC's guard bars among their elements.
pub use crate::linear::guard_bars;
/// The cells along a side of a matrix code.
pub use crate::matrix::cells;
/// The bars of a Pharmacode by its content.
pub use crate::pharmacode::bars;
/// The upright bits of a turned code and the way back to its plate.
pub use crate::upright::Upright;
/// Draws a turned code upright.
pub use crate::upright::draw;

/// The module a code was read by, in pixels of its plate.
pub fn module(code: &Code) -> f64 {
    code.module
}
