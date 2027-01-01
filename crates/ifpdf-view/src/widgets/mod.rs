//! The widgets View's windows are built of. Those that know no command and no document are of the crate
//! `ifpdf-ui`, the base of every program of the family, and have their names here for the rest of View.
//! What is left here knows the document or the commands: the comparison bar, the tabs over a
//! column of panels, the color picker, the mark of an ink's kind, the value of
//! the ink meter and the list of the Timing Log. What draws the page is of the crate
//! `ifpdf-page`.

// What draws the page and what stands on it.
#[cfg(test)]
pub(crate) use ifpdf_page::{chain, page_sign};
pub(crate) use ifpdf_page::{navigator, panes, thumbnails};

// Those that hang on nothing of View.
pub(crate) use ifpdf_ui::{
    amount, braille, choice, combo_box, detail, elided, explain, graph, handle, icon, line, link,
    list_row, listing, menu_bar, notice, options, places, ring, rows, ruler, scroll, section,
    slider, sortable, strip, swatch, tab_row, text_edit, tip, tool_menu, toolbar,
};

// The picture an extension draws.
pub(crate) use ifpdf_window::inner::picture;

pub(crate) mod compare_bar;
pub(crate) mod log_list;
pub(crate) mod mark;
pub(crate) mod picker;
pub(crate) mod values;
pub(crate) mod word_tabs;

/// The commands count rows by a number of their own, for a program without a window.
const _: () = assert!(ifpdf_ui::look::size::ROW == ifpdf_view_commands::ROW_HEIGHT);
const _: () = assert!(ifpdf_ui::facts::CELL_ORIGINAL == ifpdf_view_commands::CELL_ORIGINAL);
