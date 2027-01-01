//! The page of a document and what is drawn on it: what every program of the family that shows a page
//! shows it by, ifPDF View among them. Where the page stands, its
//! zoom and its tiles are `ifpdf-view-commands`'.
//!
//! [`Page`](page::Page) is the whole of it as the middle of a window has it: one to three files side by
//! side, each a [`Body`](body::Body) with a [`Surface`](surface::Surface), or the empty view. The
//! [`navigator`] and the [`thumbnails`] stand in a panel, and the program puts them there.
//!
//! This crate reaches no frame of a window, no shell, no session and no builder of panels: what it
//! needs of those is given to it as plain values and functions, and what it was asked is an action of
//! its own, [`PageAct`](act::PageAct). The zoom field and the page field of the tool bar read a number
//! by the builder of panels, so they are still the program's.
//!
//! The rules of the workspace are in `ifpdf-ui`'s first lines: this crate stands within the screen
//! fence (G1), and the types of the toolkit stay between the crates that hold it (G3).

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

pub mod act;
pub mod body;
pub mod chain;
pub mod look;
pub mod makes;
pub mod navigator;
pub mod over;
pub mod page;
pub mod page_sign;
pub mod panes;
mod reticle;
pub mod shown;
mod sizes;
pub mod surface;
mod tags;
pub mod thumbnails;
pub mod titles;
pub mod told;
pub mod words;
