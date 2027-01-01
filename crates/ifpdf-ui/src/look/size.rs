//! The sizes by what they are for, in logical pixels. A size is here when it is one thing in two
//! places; what holds one part together stays in the part.

use masonry::layout::Length;
use masonry::theme;

/// The type of the interface.
pub const TEXT: f32 = theme::TEXT_SIZE_NORMAL;
/// The type of a service window: About, the help, the report, the updates; and of a document's tab.
pub const TEXT_SERVICE: f32 = 13.0;
/// The type of a caption in a picture: a graph's axis, a thumbnail's number.
pub const TEXT_SMALL: f32 = 12.0;
/// The type of a heading and of a title in a service window.
pub const HEAD: f32 = 16.0;
pub const TITLE: f32 = 22.0;

/// A line of text, of its type.
pub const LINE_HEIGHT: f32 = 1.2;
/// The height of a line of [`TEXT`], whole, so that what is counted from it falls on whole pixels.
pub const TEXT_LINE: f64 = ((TEXT * LINE_HEIGHT) as f64).ceil();

/// A width measured on words or digits when the type was `was`, in a type of `size`, whole: no edge
/// falls between two pixels. Only the room of the words is counted so; paddings, lines, icons and gaps
/// are added by their names.
pub const fn at_type(width: f64, size: f32, was: f32) -> f64 {
    if size == was {
        width
    } else {
        (width * size as f64 / was as f64).round()
    }
}

/// [`at_type`] of a width measured on [`TEXT`].
pub const fn by_text(width: f64) -> f64 {
    at_type(width, TEXT, 15.0)
}

/// [`at_type`] of a width measured on [`TEXT_SERVICE`].
pub const fn by_service(width: f64) -> f64 {
    at_type(width, TEXT_SERVICE, 13.0)
}

/// [`at_type`] of a width measured on [`TEXT_SMALL`].
pub const fn by_small(width: f64) -> f64 {
    at_type(width, TEXT_SMALL, 12.0)
}

/// How far from the top of a room `room` high a thing `high` stands in its middle, whole.
pub const fn middle(room: f64, high: f64) -> f64 {
    ((room - high) / 2.0).floor()
}

/// The toolkit's gap between two things in a row or a column.
pub const DEFAULT_GAP: Length = theme::DEFAULT_GAP;
/// The width of a control's line.
pub const LINE: Length = theme::BORDER_WIDTH;
/// The height of the toolkit's least control.
pub const CONTROL: Length = theme::BASIC_WIDGET_HEIGHT;

/// The bars of a window: the menu bar's and the toolbar's height, the width of the strip of drawers,
/// the height of a tool's options and of the status bar, the width of a panel's draggable edge.
pub const MENU_BAR: f64 = 28.0;
pub const TOOLBAR: f64 = 40.0;
pub const STRIP: f64 = 40.0;
pub const OPTIONS: f64 = 32.0;
pub const STATUS: f64 = 24.0;
pub const BOUNDARY: f64 = 4.0;

/// The focus ring's width and the radius of its corners.
pub const RING: f64 = 2.0;
pub const RING_CORNERS: f64 = 3.0;
/// How far a press goes before it is a drag.
pub const DRAG: f64 = 4.0;
/// The width of the line round what is held or chosen on a canvas.
pub const STRONG: f64 = 2.0;

/// A row of a list, a tree, a menu. The commands count rows by the same number.
pub const ROW: f64 = 24.0;
/// The head of a section and of a pane.
pub const HEADER: f64 = 28.0;
/// The side of an icon's button in a head, a panel, a bar inside a window.
pub const BUTTON: f64 = 24.0;
/// The same in the tool bar, the strip of drawers, a palette.
pub const BAR_BUTTON: f64 = 32.0;
/// The height of a button with words in a window of its own.
pub const SERVICE_BUTTON: f64 = 28.0;
/// The room over and beside the words of a button.
pub const BUTTON_PAD: (f64, f64) = (6.0, 16.0);
/// The room over and beside the text of a value's field, and the height of the field.
pub const FIELD_PAD: (f64, f64) = (3.0, 6.0);
pub const FIELD: f64 = TEXT_LINE + 2.0 * FIELD_PAD.0;
/// The room over and beside the text of a box of text.
pub const TEXT_BOX_PAD: (f64, f64) = (6.0, 12.0);
/// A part of a switch, the cell of a key.
pub const CELL: f64 = TEXT_LINE + 8.0;

/// An icon in a row or a small button; a mark after a head; a step's minus and plus and a notice's
/// close; an icon in a bar; in a palette.
pub const ICON: f64 = 16.0;
pub const ICON_SMALL: f64 = 14.0;
pub const ICON_STEP: f64 = 18.0;
pub const ICON_BAR: f64 = 20.0;
pub const ICON_TOOL: f64 = 22.0;
/// The line of an icon, and of the sign of a hint.
pub const STROKE: f64 = 1.5;
pub const STROKE_THIN: f64 = 1.2;
/// The line of a checkbox's mark.
pub const CHECK_STROKE: f64 = 2.0;

/// The radius of corners: of a small ground (a tab's cross); of a button, a menu's row, a field; of a
/// cell, a tab of the settings, a thumbnail; of a box over the window and a button with words.
pub const CORNERS_SMALL: f64 = 3.0;
pub const CORNERS: f64 = 4.0;
pub const CORNERS_CELL: f64 = 5.0;
pub const CORNERS_BOX: f64 = 6.0;
/// Of a checkbox's box, and of a bar of progress.
pub const CHECK_CORNERS: f64 = 4.0;
pub const PROGRESS_CORNERS: f64 = 2.0;

/// Between things that are one (two buttons, a mark and its word); between two things of a row;
/// between two groups.
pub const GAP_SMALL: f64 = 4.0;
pub const GAP: f64 = 8.0;
pub const GAP_LARGE: f64 = 12.0;
/// From the edge of a panel or a bar; of a window of its own.
pub const PANEL_MARGIN: f64 = 8.0;
pub const WINDOW_MARGIN: f64 = 24.0;
/// One level of a tree.
pub const INDENT: f64 = 16.0;

// What holds in any look.

/// A line of text goes into a head and into the status bar.
const _: () = assert!(HEADER >= TEXT_LINE && STATUS >= TEXT_LINE);
/// A field stands in a row of a list.
const _: () = assert!(FIELD <= ROW);
/// A field's text keeps off its line.
const _: () = assert!(FIELD_PAD.0 >= 2.0 * LINE.get());
/// A button goes into the head, the bar, the strip it stands in.
const _: () = assert!(BUTTON <= HEADER && BAR_BUTTON <= TOOLBAR && BAR_BUTTON <= STRIP);
/// A tool's options hold a field, a button and a switch.
const _: () = assert!(FIELD <= OPTIONS && BUTTON <= OPTIONS && CELL <= OPTIONS);
