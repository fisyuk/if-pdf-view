//! Barcodes: what is made of the answers of the
//! crate `ifpdf-view-barcodes`, a library its guests call: the
//! records and the lists gathered from them, the frame, the rows, the marks and the pop-ups. View
//! draws a page's blocks, keeps their bits and runs the passes over them; it hands over each
//! plate's answer.

#[cfg(feature = "guest")]
mod ask;
#[cfg(feature = "guest")]
mod frames;
#[cfg(feature = "guest")]
pub mod guest;
pub mod list;
mod read;
mod records;
#[cfg(feature = "guest")]
pub mod section;

#[cfg(feature = "guest")]
pub use ask::*;
#[cfg(feature = "guest")]
pub use frames::*;
pub use read::*;
pub use records::*;
