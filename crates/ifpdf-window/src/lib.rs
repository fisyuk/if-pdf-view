//! The window of a program of the family, without a document: the widgets made of declared content and
//! what they run, the keys as the toolkit gives them, the focus that goes through them, the fields
//! half typed, and the root of a panel's own window. ifPDF View stands on
//! it, and so does a program that shows no document.
//!
//! This crate reaches no engine crate and, of View's crates, `ifpdf-ui`, `ifpdf-program` and the
//! interface of extensions alone: a program of no document builds and ships nothing it does
//! not use. What is View's own it takes as a parameter (`inner::content::Kinds`).
//!
//!
//!
//! - G1, the screen fence: only the crates of the window, `ifpdf-view` and `ifpdf-window`, of the page,
//!   `ifpdf-page`, and of the look with its widgets, `ifpdf-ui`, depend, in any way, on the toolkit,
//!   windowing, graphics, accessibility and menu packages (`masonry*`, `winit`, `wgpu`, `vello*`,
//!   `muda`, `accesskit*`); every other crate builds and tests with no display.
//! - G3, foreign types stay inside: between the crates that hold the toolkit its types may pass;
//!   nothing a program above is given names one.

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

use inner::{content, focus, hold, key_events, picture, second_press, shown};

#[doc(hidden)]
pub mod inner;
