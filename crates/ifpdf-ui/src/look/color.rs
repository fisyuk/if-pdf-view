//! The colors by what they are for.

use masonry::peniko::Color;
use masonry::theme;

/// The ground of a window of the document and of its panels.
pub const GROUND: Color = Color::from_rgb8(0x29, 0x29, 0x29);
/// The ground of a window of its own: the settings, a panel taken out.
pub const WINDOW: Color = Color::from_rgb8(0x2a, 0x2a, 0x2a);
/// The ground of a bar.
pub const BAR: Color = Color::from_rgb8(0x33, 0x33, 0x33);
/// The ground of what opens over a window: a menu, a tooltip, the color picker.
pub const POPUP: Color = Color::from_rgb8(0x30, 0x30, 0x30);
/// The ground of the sign of a window that moves alone, over the page, and the sign's line.
pub const CARD: Color = Color::from_rgb8(0x2b, 0x2b, 0x2b);
pub const ON_CARD: Color = Color::from_rgb8(0xbb, 0xbb, 0xbb);
/// A palette's button at rest: a step lighter than the panel.
pub const TILE: Color = Color::from_rgb8(0x33, 0x33, 0x33);
/// The ground laid over what is dimmed: a row not shown, a row in the hand.
pub const FADE: Color = Color::from_rgba8(0x29, 0x29, 0x29, 0x80);

/// The line between the parts of a window.
pub const HAIRLINE: Color = Color::from_rgb8(0x4a, 0x4a, 0x4a);
/// The line around a control or a box.
pub const BORDER: Color = Color::from_rgb8(0x55, 0x55, 0x55);
/// The line between the blocks of a page of settings.
pub const RULE: Color = Color::from_rgb8(0x3d, 0x3d, 0x3d);

/// The ground of the chosen one of several, and its text.
pub const CHOSEN: Color = Color::from_rgb8(0x3d, 0x5f, 0x9e);
pub const ON_CHOSEN: Color = Color::WHITE;
/// The ground of the current tool and of what is open, and what is drawn on it.
pub const CURRENT: Color = Color::from_rgb8(0x2f, 0x5f, 0x9e);
pub const ON_CURRENT: Color = Color::WHITE;
/// The ground of a button under the pointer.
pub const HOVER: Color = Color::from_rgb8(0x45, 0x45, 0x45);
/// The ground of a row or a segment under the pointer.
pub const ROW_HOVER: Color = Color::from_rgb8(0x3d, 0x3d, 0x3d);

/// An icon's line, and that of an icon out of use.
pub const INK: Color = Color::from_rgb8(0xe6, 0xe6, 0xe6);
pub const INK_OFF: Color = Color::from_rgba8(0xe6, 0xe6, 0xe6, 0x50);
/// What is in use now among gray ones.
pub const LIT: Color = Color::WHITE;

/// The text of a list, a control and a window of its own.
pub const TEXT: Color = Color::from_rgb8(0xdd, 0xdd, 0xdd);
/// The line of a scale drawn beside its caption.
pub const SCALE: Color = Color::from_rgb8(0xdd, 0xdd, 0xdd);
/// The text that stands behind the main one: a unit, a hint, a label of values.
pub const SECONDARY: Color = Color::from_rgb8(0xa0, 0xa0, 0xa0);
/// The same on [`CURRENT`], where that gray cannot be read.
pub const SECONDARY_ON_CURRENT: Color = Color::from_rgb8(0xdd, 0xdd, 0xdd);
/// The name of a setting.
pub const CAPTION: Color = Color::from_rgb8(0xaa, 0xaa, 0xaa);
/// The note under a setting or a line.
pub const NOTE: Color = Color::from_rgb8(0x88, 0x88, 0x88);
/// Words that open something.
pub const LINK: Color = Color::from_rgb8(0x8f, 0xb4, 0xf0);
/// A wrong value, and one warned of.
pub const WRONG: Color = Color::from_rgb8(0xff, 0x6e, 0x64);
pub const WARNING: Color = Color::from_rgb8(0xf0, 0xc0, 0x4a);
/// The line a dragged thing is caught by on a canvas.
pub const GUIDE: Color = Color::from_rgb8(0xff, 0x00, 0xff);

/// The thumb of a scroll bar.
pub const THUMB: Color = Color::from_rgb8(0x6e, 0x6e, 0x6e);
/// The line a slider's knob goes along.
pub const RAIL: Color = Color::from_rgb8(0x6b, 0x6b, 0x6b);

/// The text of the toolkit's own controls, and the same out of use.
pub const LABEL: Color = theme::TEXT_COLOR;
pub const TEXT_OFF: Color = theme::DISABLED_TEXT_COLOR;
/// The gray words of an empty field.
pub const HINT: Color = theme::PLACEHOLDER_COLOR;
/// The ground of a text field, and the line around it.
pub const FIELD: Color = theme::TEXT_BACKGROUND_COLOR;
pub const FIELD_EDGE: Color = theme::ZYNC_600;
/// The ground under selected text, and the same in a window that is not in front.
pub const SELECTION: Color = theme::ACCENT_COLOR;
pub const SELECTION_BEHIND: Color = theme::DISABLED_TEXT_COLOR;
/// The ring of the control with the keyboard's focus.
pub const FOCUS: Color = theme::FOCUS_COLOR;
/// The ground of a button out of use, the line around one under the pointer and the ground of a
/// pressed one.
pub const BUTTON_OFF: Color = theme::ZYNC_800;
pub const BUTTON_EDGE: Color = theme::ZYNC_500;
pub const BUTTON_PRESSED: Color = theme::ZYNC_700;

/// A button with words: its ground and its line at rest, and its ground out of use. Under the pointer
/// and pressed it takes [`BUTTON_EDGE`] and [`BUTTON_PRESSED`].
pub mod button {
    use super::{Color, theme};

    pub const GROUND: Color = theme::ZYNC_800;
    pub const EDGE: Color = theme::ZYNC_700;
    pub const GROUND_OFF: Color = Color::BLACK;
}

/// The main button of a panel, [`CURRENT`] at rest: its ground under the pointer and pressed.
pub mod main_button {
    use super::Color;

    pub const HOVER: Color = Color::from_rgb8(0x3a, 0x70, 0xb6);
    pub const PRESSED: Color = Color::from_rgb8(0x26, 0x4d, 0x80);
}

/// The box of a checkbox.
pub mod checkbox {
    use super::{Color, theme};

    pub const GROUND: Color = theme::ZYNC_800;
    /// The line around it at rest, under the pointer and with the keyboard's focus.
    pub const EDGE: Color = theme::ZYNC_700;
    pub const EDGE_HOVER: Color = theme::ZYNC_500;
    pub const EDGE_FOCUS: Color = theme::FOCUS_COLOR;
    /// The ground of a pressed one, and of one out of use.
    pub const PRESSED: Color = theme::ZYNC_700;
    pub const GROUND_OFF: Color = Color::BLACK;
    /// The mark in it, and the same out of use.
    pub const MARK: Color = theme::TEXT_COLOR;
    pub const MARK_OFF: Color = theme::DISABLED_TEXT_COLOR;
}

/// A bar of progress.
pub mod progress {
    use super::{Color, theme};

    /// The empty groove and the line around it.
    pub const GROOVE: Color = theme::ZYNC_900;
    pub const EDGE: Color = theme::ZYNC_800;
    /// What is done.
    pub const BAR: Color = theme::ACCENT_COLOR;
}

/// The window of the settings.
pub mod settings {
    use super::Color;

    /// The ground of a tab's name under the pointer.
    pub const HOVER: Color = Color::from_rgb8(0x35, 0x35, 0x35);
}

/// The window of the timing log.
pub mod log {
    use super::Color;

    pub const GROUND: Color = Color::from_rgb8(0x26, 0x26, 0x26);
    /// Under the names of the columns, and the track of the scroll bar.
    pub const RULE: Color = Color::from_rgb8(0x3a, 0x3a, 0x3a);
    /// The names of the columns.
    pub const HEAD: Color = Color::from_rgb8(0x99, 0x99, 0x99);
    /// The ground of the row of what the person did, and its text.
    pub const ACTION: Color = Color::from_rgb8(0x30, 0x3a, 0x4a);
    pub const ON_ACTION: Color = Color::WHITE;
    /// What took long.
    pub const SLOW: Color = Color::from_rgb8(0xff, 0x8a, 0x65);
    pub const THUMB: Color = Color::from_rgb8(0x55, 0x55, 0x55);
}

/// The window of the help.
pub mod help {
    use super::Color;

    /// Between the parts of the window, and under a heading.
    pub const RULE: Color = Color::from_rgb8(0x3c, 0x3c, 0x3c);
    /// The ground of a note.
    pub const NOTE: Color = Color::from_rgb8(0x33, 0x39, 0x42);
    /// Around a badge on a picture and under its line.
    pub const BADGE_EDGE: Color = Color::WHITE;
}

/// The page of the keyboard shortcuts.
pub mod keys {
    use super::Color;

    /// The ground of a field of keys.
    pub const GROUND: Color = Color::from_rgb8(0x24, 0x24, 0x24);
    pub const TEXT: Color = Color::from_rgb8(0xee, 0xee, 0xee);
    /// A command with no keys.
    pub const NONE: Color = Color::from_rgb8(0x77, 0x77, 0x77);
    pub const OFF_EDGE: Color = Color::from_rgb8(0x3d, 0x3d, 0x3d);
    /// Keys the person set, and the line around them.
    pub const OWN: Color = Color::from_rgb8(0xbc, 0xd1, 0xff);
    pub const OWN_EDGE: Color = Color::from_rgb8(0x6f, 0x96, 0xe0);
    /// A field that waits for keys: its ground, the line around it and its text.
    pub const WAIT: Color = Color::from_rgb8(0x3f, 0x63, 0xa5);
    pub const WAIT_EDGE: Color = Color::from_rgb8(0xdf, 0xe8, 0xff);
    pub const ON_WAIT: Color = Color::WHITE;
    /// The ground of the chosen row.
    pub const CHOSEN: Color = Color::from_rgb8(0x35, 0x35, 0x35);
    /// A question about keys taken elsewhere.
    pub const ASK: Color = Color::from_rgb8(0xe9, 0xc4, 0x6a);
    /// The ground of a row under the pointer.
    pub const HOVER: Color = Color::from_rgb8(0x31, 0x31, 0x31);
}

/// The graph of a tool's numbers.
pub mod graph {
    use super::Color;

    pub const FIELD: Color = Color::from_rgb8(0x1b, 0x1b, 0x1b);
    pub const GRID: Color = Color::from_rgb8(0x33, 0x33, 0x33);
    /// The straight line of a curve that changes nothing.
    pub const SAME: Color = Color::from_rgb8(0x77, 0x77, 0x77);
    pub const LINE: Color = Color::from_rgb8(0x6e, 0xa0, 0xf0);
    /// The bar under the pointer.
    pub const POINTED: Color = Color::from_rgb8(0x3b, 0x5f, 0xa3);
    /// The inside of a mark on the curve.
    pub const MARK_FILL: Color = Color::WHITE;
}

/// The color picker.
pub mod picker {
    use super::Color;

    /// The line around a field with a wrong value.
    pub const WRONG: Color = Color::from_rgb8(0xe0, 0x40, 0x40);
}

/// A line of braille.
pub mod braille {
    use super::Color;

    /// A place with no dot.
    pub const PLACE: Color = Color::from_rgb8(0x6a, 0x6a, 0x6a);
}

/// What is drawn on the page and round it. These are there to be seen over any print: a new look of
/// the windows leaves them alone, unless it means the page.
pub mod page {
    use super::{Color, theme};

    /// The ground round the page, and the paper of a page with no picture yet.
    pub const GROUND: Color = Color::from_rgb8(0x80, 0x80, 0x80);
    pub const PAPER: Color = Color::WHITE;
    /// A measurement, a selection, the frame of the navigator.
    pub const MEASURE: Color = Color::from_rgb8(0, 102, 204);
    /// The light line round a mark, and what is drawn on the mark.
    pub const LIGHT: Color = Color::WHITE;
    /// The veil over a page that waits, the empty groove of the bar on it and what is done.
    pub const VEIL: Color = Color::from_rgba8(0x55, 0x55, 0x55, 158);
    pub const GROOVE: Color = theme::ZYNC_900;
    pub const DONE: Color = Color::from_rgb8(0x3c, 0x6e, 0xc8);
    /// The dark edge of the lens.
    pub const LENS_EDGE: Color = Color::from_rgb8(0x29, 0x29, 0x29);
    /// The sign of an error and of a warning, and the line round each.
    pub const ERROR: Color = Color::from_rgb8(220, 0, 0);
    pub const ERROR_EDGE: Color = Color::WHITE;
    pub const WARNING: Color = Color::from_rgb8(255, 200, 0);
    pub const WARNING_EDGE: Color = Color::from_rgb8(0x20, 0x20, 0x20);
    /// The plate of a size, its edge and its text.
    pub const SIZE: Color = Color::from_rgba8(0x29, 0x29, 0x29, 0xEB);
    pub const SIZE_EDGE: Color = Color::from_rgb8(0xC8, 0xC8, 0xC8);
    pub const ON_SIZE: Color = Color::WHITE;
}
