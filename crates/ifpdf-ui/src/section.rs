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

/// A drawer's title line and the ids of its mode button and its "?"; `mode` the button's
/// text, none without a full mode; `help` the "?"'s tooltip.
pub fn title(
    title: &str,
    mode: Option<&str>,
    help: &str,
) -> (NewWidget<SizedBox>, Option<WidgetId>, WidgetId) {
    // Cut with "…", so a long title keeps the drawer's width.
    let label = Elided::told(title.to_string());
    let label = NewWidget::new(label).with_props(Padding::left(GAP.px()));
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
    let help = IconButton::new(HELP, help, false, BUTTON, ICON).keys(Keys::Stop);
    let help = NewWidget::new(help.tip(side));
    let help_id = help.id();
    let row = NewWidget::new(row.with_fixed(help)).with_props(Gap::ZERO);
    let stops = mode_id.into_iter().chain([help_id]).collect();
    let row = NewWidget::new(Strip::new(row, Axis::Horizontal, stops, title.to_string()));
    (
        NewWidget::new(SizedBox::new(row).height(HEADER.px())),
        mode_id,
        help_id,
    )
}

/// A section's header and the ids of its fold, close, mode and "?" buttons, and of its
/// own window's button before the close; `mode` the mode button's text,
/// none without a full mode; `help` the "?"'s tooltip; `window` the window button's, none for a
/// section with no window of its own.
pub fn header(
    title: &str,
    folded: bool,
    [fold, close, help]: [&str; 3],
    mode: Option<&str>,
    window: Option<&str>,
) -> (
    NewWidget<SizedBox>,
    [WidgetId; 3],
    Option<WidgetId>,
    Option<WidgetId>,
) {
    // Their tooltips cover no button: above a header stand those of the section over it. Left of
    // "?" is the title's free room, or the mode's button; left of "×" is "?".
    let icon = if folded { FOLDED } else { UNFOLDED };
    let button = |icon: &'static str, tip: &str, size: f64, side: Side, keys: Keys| {
        NewWidget::new(
            IconButton::new(icon, tip, false, BUTTON, size)
                .tip(side)
                .keys(keys),
        )
    };
    let fold = button(icon, fold, ICON, Side::Left, Keys::Stop);
    let side = match mode {
        Some(_) => Side::Above,
        None => Side::Left,
    };
    let help = button(HELP, help, ICON, side, Keys::Arrows);
    let close = button(CLOSE, close, ICON_SMALL, Side::Above, Keys::Arrows);
    let ids = [fold.id(), close.id(), help.id()];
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
    let mut row = row.with_fixed(help);
    let mut window_id = None;
    if let Some(window) = window {
        let own = button(OWN_WINDOW, window, ICON, Side::Above, Keys::Arrows);
        window_id = Some(own.id());
        row = row.with_fixed(own);
    }
    let row = NewWidget::new(row.with_fixed(close));
    let [fold, close, help] = ids;
    let stops = [Some(fold), mode_id, Some(help), window_id, Some(close)];
    let stops = stops.into_iter().flatten().collect();
    let row = NewWidget::new(Strip::new(row, Axis::Horizontal, stops, title.to_string()));
    let header = SizedBox::new(row).height(HEADER.px());
    (NewWidget::new(header), ids, mode_id, window_id)
}
