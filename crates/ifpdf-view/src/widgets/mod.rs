//! View's own widgets of the frame: an icon button painted
//! from an [`ifpdf_view_commands::Icon`] path, the draggable boundary of a panel, the header
//! of a section, a box clipping a row wider than it, a label ending in "…" when short of
//! width, the in-window menu bar and the inks section's row, the values of the ink meter's pop-up,
//! the kind's mark and the sortable rows, the toolbar with its zoom field, the
//! palette of tools and the line of a setting with its number field, two settings on a
//! line, the mark of a note and the navigator, the scrolling box of the drawer and the
//! side panel with its own bar, a strip of icon buttons and the focus's ring, the
//! graph of a tool's numbers, the text typed into, the lines of a tool's box. Masonry's `CollapsePanel`
//! and `Split` cannot tell View of a click, so these are ours.

pub(crate) mod amount;
pub(crate) mod braille;
pub(crate) mod chain;
pub(crate) mod choice;
pub(crate) mod compare_bar;
pub(crate) mod detail;
pub(crate) mod elided;
pub(crate) mod explain;
pub(crate) mod graph;
pub(crate) mod handle;
pub(crate) mod icon;
pub(crate) mod ink_row;
pub(crate) mod line;
pub(crate) mod link;
pub(crate) mod listing;
pub(crate) mod log_list;
pub(crate) mod mark;
pub(crate) mod menu_bar;
pub(crate) mod navigator;
pub(crate) mod notice;
pub(crate) mod options;
pub(crate) mod page_sign;
pub(crate) mod pair;
pub(crate) mod palette;
pub(crate) mod picker;
pub(crate) mod picture;
pub(crate) mod places;
pub(crate) mod popup_box;
pub(crate) mod ring;
pub(crate) mod rows;
pub(crate) mod ruler;
pub(crate) mod scroll;
pub(crate) mod section;
pub(crate) mod sortable;
pub(crate) mod strip;
pub(crate) mod swatch;
pub(crate) mod tab_row;
pub(crate) mod text_edit;
pub(crate) mod thumbnails;
pub(crate) mod tip;
pub(crate) mod told;
pub(crate) mod tool_menu;
pub(crate) mod toolbar;
pub(crate) mod tree;
pub(crate) mod zoom_field;
