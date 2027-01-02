//! What a program of the family has without a window and without a document: its errors, its declared
//! commands and a command to run, its texts and their languages, declared content and its plain data,
//! keys with the layout of the keyboard, their table and a person's sets of them, the panels it
//! declares and what it keeps of their arrangement, its toolbar as a list, its settings as data, the files opened last, and
//! work off the window's thread. How a command runs is said above it.
//! ifPDF View stands on it, and so does a program that shows no document.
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

#[cfg(test)]
mod alone_tests;
pub mod clean;
mod command;
pub mod content;
mod error;
pub mod input;
mod invocation;
pub mod jobs;
pub mod kept;
#[doc(hidden)]
pub mod key_file;
pub mod key_sets;
pub mod keys;
mod language;
pub mod layout;
pub mod own_toolbar;
pub mod panels;
pub mod picture;
pub mod ready_set;
pub mod recent;
pub mod rows;
pub mod settings;
pub mod shortcuts;
pub mod texts;

pub use command::{
    ABOUT, APP_LANGUAGE, APP_SETTINGS, CHECK_PICK, Catalog, CommandId, Effect, LOG_KEEP, MINIMIZE,
    MenuId, MenuPlace, NoOutput, NoSettings, QUIT, Spec, SwitchOf, TOOL_PICK, ToolbarPlace,
};
#[doc(hidden)]
pub use command::{is_id, settings_keys};
pub use content::{Icon, Units};
pub use error::Error;
pub use invocation::{Invocation, OPEN};
pub use language::{LANGUAGES, LanguageChoice};
