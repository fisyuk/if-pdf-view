//! What a program of the family has without a window and without a document: its errors, the id of a
//! command and a command to run, its texts and their languages, declared content and its plain data,
//! keys with the layout of the keyboard, and work off the window's thread.
//! ifPDF View stands on it, and so does a program that shows no
//! document.
//!
//! This crate reaches no engine crate and, of View's crates, the interface of extensions alone: a
//! program of no document builds and ships nothing it does not use. It knows nothing of View: where
//! a program gave no name, none is told.
//!
//!
//!
//! - G1, the screen fence: only the crates of the window, `ifpdf-view` and `ifpdf-window`, of the page,
//!   `ifpdf-page`, and of the look with its widgets, `ifpdf-ui`, depend, in any way, on the toolkit,
//!   windowing, graphics, accessibility and menu packages (`masonry*`, `winit`, `wgpu`, `vello*`,
//!   `muda`, `accesskit*`); every other crate builds and tests with no display.
//! - G3, foreign types stay inside: no public item names a type of the toolkit, the graphics
//!   layer or the platform; types of `serde`, `serde_json` and `schemars` are the allowed data
//!   border.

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

mod command;
pub mod content;
mod error;
pub mod input;
mod invocation;
pub mod jobs;
pub mod keys;
mod language;
pub mod layout;
pub mod picture;
pub mod rows;
pub mod texts;

pub use command::CommandId;
pub use content::{Icon, Units};
pub use error::Error;
pub use invocation::{Invocation, OPEN};
pub use language::LanguageChoice;
