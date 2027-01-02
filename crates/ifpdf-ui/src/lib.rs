//! The look by names and the widgets of the interface: what every program of the family builds its
//! own windows of, ifPDF View among them. The colors, and the sizes
//! two places share, are in [`look`]; no widget writes a color of its own.
//!
//! What a window is made of is here: the menu bar and the menus ([`menu_bar`], [`tool_menu`]), the
//! toolbar, the strips of icon buttons and the row of tabs ([`toolbar`], [`strip`], [`tab_row`]), the
//! panels' sections, their boundaries and their scroll bars ([`section`], [`handle`], [`scroll`]), the
//! lists ([`rows`], [`listing`], [`sortable`], [`sortable_pair`], with the row of any of them, [`list_row`]), the fields
//! and the choices ([`combo_box`], [`amount`], [`text_edit`], [`choice`], [`options`]), names with their
//! values in columns ([`facts`]), and the small parts they share: icons, labels, tooltips, the ring of
//! the focus. What refreshes a window asks its widgets by [`root::Tree`].
//!
//! This crate reaches no engine crate and no other crate of View: a program that shows no document
//! takes it too. It knows no command: an icon is its path, and what a widget was asked is an action
//! of its own. What the program above ties to a row or a button the widget keeps unread
//! ([`given::Given`]), and a press is the toolkit's own, its keys with no modifier told by [`press`].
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

pub mod amount;
pub mod braille;
pub mod choice;
pub mod combo_box;
pub mod detail;
pub mod elided;
pub mod explain;
pub mod facts;
pub mod given;
pub mod graph;
pub mod handle;
pub mod icon;
pub mod line;
pub mod link;
pub mod list_row;
pub mod listing;
pub mod look;
pub mod main_button;
pub mod menu_bar;
pub mod notice;
pub mod options;
pub mod pair;
pub mod palette;
pub mod places;
pub mod popup_box;
pub mod press;
pub mod ring;
pub mod root;
pub mod rows;
pub mod ruler;
pub mod scroll;
pub mod section;
pub mod slider;
pub mod sortable;
pub mod sortable_pair;
pub mod strip;
pub mod swatch;
pub mod tab_row;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod text_edit;
pub mod tip;
pub mod tool_menu;
pub mod toolbar;
pub mod tree;
pub mod two_lines;
