//! The header of a section of the side panel, 28 high: a fold triangle, the title, for a section
//! with a full mode the text button "More" ("Less" while full), and a close button, built of the
//! icon button, a label and the toolkit's button; between the title and the close button the help's
//! "?". A drawer's title line, as high: the title and, with a full mode, the same text
//! button, then "?" at the right edge.

use crate::look;
use crate::look::size::{BUTTON, GAP, GAP_SMALL, HEADER, ICON, ICON_SMALL};
use masonry::core::{NewWidget, WidgetId};
use masonry::kurbo::Axis;
use masonry::layout::AsUnit;
use masonry::properties::types::CrossAxisAlignment;
use masonry::properties::{Gap, Padding};
use masonry::widgets::{Align, Button, Flex, SizedBox};

use super::elided::Elided;
use super::icon::{IconButton, Keys};
use super::strip::Strip;
use super::tip::Side;

pub const UNFOLDED: &str = "M7 10L12 15L17 10";
pub const FOLDED: &str = "M10 7L15 12L10 17";
const CLOSE: &str = "M7 7L17 17M17 7L7 17";
/// Show in Its Own Window: a window open at its upper right, an arrow
/// leaving it there.
const OWN_WINDOW: &str = "M11 6H6V18H18V13M14 6H18V10M18 6L11 13";
/// The help's "?": a hook and its dot.
pub const HELP: &str = "M9 9.5C9 7.8 10.3 6.5 12 6.5C13.7 6.5 15 7.8 15 9.5C15 11 13.9 11.6 13 12.2C12.4 12.6 12 13.1 12 14V14.5M12 16.8V18";

/// A drawer's title line and the ids of its label and of the row that is called by it, of its mode
/// button and its "?"; `mode` the button's text, none without a full mode; `help` the "?"'s
/// tooltip, none in a program without help.
pub fn title(
    title: &str,
    mode: Option<&str>,
    help: Option<&str>,
) -> (
    NewWidget<SizedBox>,
    [WidgetId; 2],
    Option<WidgetId>,
    Option<WidgetId>,
) {
    // Cut with "…", so a long title keeps the drawer's width.
    let label = Elided::told(title.to_string());
    let label = NewWidget::new(label).with_props(Padding::left(GAP.px()));
    let label_id = label.id();
    // In a box of the row's free room, as wide as its text where that fits.
    let label = NewWidget::new(Align::left(label));
    let mut row = Flex::row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .with(label, 1.0);
    let mut mode_id = None;
    if let Some(mode) = mode {
        let button = NewWidget::new(Button::new(NewWidget::new(look::label(mode))));
        mode_id = Some(button.id());
        // The toolkit's button is higher than the line, whose top is the drawer's.
        let button = NewWidget::new(SizedBox::new(button).height(BUTTON.px()));
        row = row
            .with_fixed_spacer(GAP.px())
            .with_fixed(button)
            .with_fixed_spacer(GAP_SMALL.px());
    }
    let side = if mode.is_some() {
        Side::Under
    } else {
        Side::Left
    };
    let help = help.map(|help| {
        let help = IconButton::new(HELP, help, false, BUTTON, ICON).keys(Keys::Stop);
        NewWidget::new(help.tip(side))
    });
    let help_id = help.as_ref().map(NewWidget::id);
    if let Some(help) = help {
        row = row.with_fixed(help);
    }
    let row = NewWidget::new(row).with_props(Gap::ZERO);
    let stops = mode_id.into_iter().chain(help_id).collect();
    let row = NewWidget::new(Strip::new(row, Axis::Horizontal, stops, title.to_string()));
    let named = [label_id, row.id()];
    (
        NewWidget::new(SizedBox::new(row).height(HEADER.px())),
        named,
        mode_id,
        help_id,
    )
}

/// A section's header and the ids of its buttons.
pub struct Header {
    pub widget: NewWidget<SizedBox>,
    pub fold: WidgetId,
    pub close: WidgetId,
    /// The "?" and the mode button.
    pub help: Option<WidgetId>,
    pub mode: Option<WidgetId>,
    /// The button of its own window, before the close.
    pub window: Option<WidgetId>,
}

/// A section's [`Header`]; `state` whether it is open, in a word for a screen reader; `mode` the mode button's text,
/// none without a full mode; `help` the "?"'s tooltip, none in a program without help; `window` the
/// window button's, none for a section with no window of its own.
pub fn header(
    title: &str,
    folded: bool,
    [fold, state, close]: [&str; 3],
    help: Option<&str>,
    mode: Option<&str>,
    window: Option<&str>,
) -> Header {
    // Their tooltips cover no button: above a header stand those of the section over it. Left of
    // "?" is the title's free room, or the mode's button; left of "×" is "?".
    let icon = if folded { FOLDED } else { UNFOLDED };
    let plain = |icon: &'static str, tip: &str, size: f64, side: Side, keys: Keys| {
        IconButton::new(icon, tip, false, BUTTON, size)
            .tip(side)
            .keys(keys)
    };
    let button = |icon: &'static str, tip: &str, size: f64, side: Side, keys: Keys| {
        NewWidget::new(plain(icon, tip, size, side, keys))
    };
    let fold = plain(icon, fold, ICON, Side::Left, Keys::Stop);
    let fold = NewWidget::new(fold.folding(!folded, state.to_string()));
    let side = match mode {
        Some(_) => Side::Above,
        None => Side::Left,
    };
    let help = help.map(|help| button(HELP, help, ICON, side, Keys::Arrows));
    let close = button(CLOSE, close, ICON_SMALL, Side::Above, Keys::Arrows);
    let ids = [fold.id(), close.id()];
    let help_id = help.as_ref().map(NewWidget::id);
    let mut row = Flex::row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .with_fixed(fold)
        // Cut with "…" where the panel is narrow, so the header keeps the panel's width.
        .with(NewWidget::new(Elided::told(title.to_string())), 1.0);
    let mut mode_id = None;
    if let Some(mode) = mode {
        let button = NewWidget::new(Button::new(NewWidget::new(look::label(mode))));
        mode_id = Some(button.id());
        row = row.with_fixed(button).with_fixed_spacer(GAP_SMALL.px());
    }
    if let Some(help) = help {
        row = row.with_fixed(help);
    }
    let mut window_id = None;
    if let Some(window) = window {
        let own = button(OWN_WINDOW, window, ICON, Side::Above, Keys::Arrows);
        window_id = Some(own.id());
        row = row.with_fixed(own);
    }
    let row = NewWidget::new(row.with_fixed(close));
    let [fold, close] = ids;
    let stops = [Some(fold), mode_id, help_id, window_id, Some(close)];
    let stops = stops.into_iter().flatten().collect();
    let row = NewWidget::new(Strip::new(row, Axis::Horizontal, stops, title.to_string()));
    let header = SizedBox::new(row).height(HEADER.px());
    Header {
        widget: NewWidget::new(header),
        fold,
        close,
        help: help_id,
        mode: mode_id,
        window: window_id,
    }
}
