//! Lines and the panels they bound: the plain types of
//! a drawing of lines ([`Line`], [`Panel`], [`Structure`]), the panels found from the lines or
//! from closed rings, and the geometry they stand on. View's own tools and the extensions share it:
//! the stepped cut of Simulate Seamless Print (`ifpdf_view_qc`,
//! `die`) stands on it.
//!
//! Everything lies in a flat space of its own, in points as a PDF counts them (1/72 inch), y up;
//! millimeters only where a rule is stated in them, converted by [`POINTS_PER_MM`]. No file is
//! read and nothing is drawn here.
//!
//! Broken input gives an error, never a panic: a coordinate that is not finite or lies beyond
//! ±10⁷ points is [`ShapeError::Coordinate`], and work over the input's size is refused by
//! [`ShapeError::TooLarge`] before it is done.
//!
//! The crate reaches no engine crate and no other crate of View, so an extension holds its values.
//!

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

pub mod flatten;
pub mod geom;
pub mod model;
mod planar;
mod rings;

pub use model::{
    CadLink, Checksum, Line, LineKind, LineProfile, LineRole, Matrix, POINTS_PER_MM, Panel,
    PanelsFrom, Path, Point, Polygon, PrintSide, Segment, ShapeError, Step, Structure,
    StructureError,
};
