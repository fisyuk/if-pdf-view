//! The look by names: every color in [`color`], every size two places share in [`size`], the toolkit's
//! own widgets by these names in [`properties`], and a [`label`] of the interface's type, so that a new
//! look is written here alone.
//!
//! A name says what a thing is for, never its value: one value with two meanings has two names. One
//! meaning that has several near shades in the windows of today keeps a name for each in a module of
//! its window.

use masonry::core::{ArcStr, DefaultProperties, NewWidget, PropertySet, PropertyStack, Selector};
use masonry::core::{StyleProperty, StyleSet};
use masonry::layout::AsUnit;
use masonry::parley::{GenericFamily, LineHeight, OverflowWrap};
use masonry::peniko::Color;
use masonry::properties::{
    Background, BarColor, BorderColor, BorderWidth, CaretColor, CheckmarkColor,
    CheckmarkStrokeWidth, ContentColor, CornerRadius, Gap, Padding, SelectionColor,
};
use masonry::theme;
use masonry::widgets::{Button, Checkbox, Flex, Label, ProgressBar, TextArea, TextInput};

pub mod color;
pub mod size;

/// The properties the toolkit's own widgets start with: those a window shows are set here by the names
/// of the look, in every state; the rest are the toolkit's.
pub fn properties() -> DefaultProperties {
    let mut all = theme::default_property_set();
    button(&mut all);
    checkboxes(&mut all);
    all.insert::<Flex, _>(Gap::new(size::DEFAULT_GAP));
    label_colors(&mut all);
    progress_bar(&mut all);
    text_area::<false>(&mut all);
    text_area::<true>(&mut all);
    // The toolkit's box around a text: no window shows it, `text_edit` has the same room by this name.
    all.insert::<TextInput, _>(pad(size::TEXT_BOX_PAD));
    all
}

/// The room over and beside what stands inside.
fn pad((over, beside): (f64, f64)) -> Padding {
    Padding::from_vh(over.px(), beside.px())
}

fn corners(radius: f64) -> CornerRadius {
    CornerRadius {
        radius: radius.px(),
    }
}

/// The states of a control with a ground and an edge, one over another: the later wins.
fn states(
    (hover, focus): (Color, Color),
    pressed: Color,
    off: impl Into<PropertySet>,
) -> PropertyStack {
    let mut states = PropertyStack::new();
    let edge = |color| BorderColor { color };
    states.push_layer(Selector::new().with_hovered(true), edge(hover));
    states.push_layer(Selector::new().with_focused(true), edge(focus));
    let pressed = Background::Color(pressed);
    states.push_layer(Selector::new().with_active(true), pressed);
    states.push_layer(Selector::new().with_disabled(true), off);
    states
}

fn button(all: &mut DefaultProperties) {
    use color::button::{EDGE, GROUND, GROUND_OFF};

    all.insert::<Button, _>(pad(size::BUTTON_PAD));
    all.insert::<Button, _>(corners(size::CORNERS_BOX));
    all.insert::<Button, _>(BorderWidth { width: size::LINE });
    all.insert::<Button, _>(Background::Color(GROUND));
    all.insert::<Button, _>(BorderColor { color: EDGE });
    all.insert_stack::<Button>(states(
        (color::BUTTON_EDGE, color::FOCUS),
        color::BUTTON_PRESSED,
        Background::Color(GROUND_OFF),
    ));
}

fn checkboxes(all: &mut DefaultProperties) {
    use color::checkbox::{
        EDGE, EDGE_FOCUS, EDGE_HOVER, GROUND, GROUND_OFF, MARK, MARK_OFF, PRESSED,
    };

    all.insert::<Checkbox, _>(corners(size::CHECK_CORNERS));
    all.insert::<Checkbox, _>(BorderWidth { width: size::LINE });
    all.insert::<Checkbox, _>(Background::Color(GROUND));
    all.insert::<Checkbox, _>(BorderColor { color: EDGE });
    all.insert::<Checkbox, _>(CheckmarkStrokeWidth {
        width: size::CHECK_STROKE,
    });
    all.insert::<Checkbox, _>(CheckmarkColor { color: MARK });
    let off = PropertySet::new()
        .with(Background::Color(GROUND_OFF))
        .with(CheckmarkColor { color: MARK_OFF });
    all.insert_stack::<Checkbox>(states((EDGE_HOVER, EDGE_FOCUS), PRESSED, off));
}

/// The one state of a text: out of use.
fn text_off() -> PropertyStack {
    let mut states = PropertyStack::new();
    let off = ContentColor::new(color::TEXT_OFF);
    states.push_layer(Selector::new().with_disabled(true), off);
    states
}

fn label_colors(all: &mut DefaultProperties) {
    all.insert::<Label, _>(ContentColor::new(color::LABEL));
    all.insert_stack::<Label>(text_off());
}

fn progress_bar(all: &mut DefaultProperties) {
    use color::progress::{BAR, EDGE, GROOVE};

    all.insert::<ProgressBar, _>(corners(size::PROGRESS_CORNERS));
    all.insert::<ProgressBar, _>(BorderWidth { width: size::LINE });
    all.insert::<ProgressBar, _>(Background::Color(GROOVE));
    all.insert::<ProgressBar, _>(BorderColor { color: EDGE });
    all.insert::<ProgressBar, _>(BarColor(BAR));
}

fn text_area<const EDITABLE: bool>(all: &mut DefaultProperties) {
    all.insert::<TextArea<EDITABLE>, _>(ContentColor::new(color::LABEL));
    all.insert::<TextArea<EDITABLE>, _>(CaretColor {
        color: color::LABEL,
    });
    all.insert::<TextArea<EDITABLE>, _>(SelectionColor {
        color: color::SELECTION,
    });
    all.insert_stack::<TextArea<EDITABLE>>(text_off());
}

/// The face and the height of a line, of every text of the interface.
fn type_styles() -> [StyleProperty; 2] {
    [
        StyleProperty::LineHeight(LineHeight::FontSizeRelative(size::LINE_HEIGHT)),
        GenericFamily::SystemUi.into(),
    ]
}

/// Puts the text styles every line of text starts with into `styles`: the face and the height of a
/// line.
pub fn text_styles(styles: &mut StyleSet) {
    for style in type_styles() {
        styles.insert(style);
    }
}

/// A label of the interface's type, line and face. One of another size sets it after.
pub fn label(text: impl Into<ArcStr>) -> Label {
    let label = Label::new(text).with_style(StyleProperty::FontSize(size::TEXT));
    (type_styles().into_iter()).fold(label, |label, style| label.with_style(style))
}

/// A text that, where it wraps, breaks inside a word wider than its place too.
pub fn wrapping(text: impl Into<ArcStr>) -> Label {
    label(text).with_style(StyleProperty::OverflowWrap(OverflowWrap::Anywhere))
}

/// A checkbox `on` or not with its `label`; not `enabled`, disabled on the panel's ground, as a
/// disabled button (the toolkit's own black would stand behind its label too).
pub fn checkbox(on: bool, label: NewWidget<Label>, enabled: bool) -> NewWidget<Checkbox> {
    let checkbox = NewWidget::new(Checkbox::from_label(on, label));
    match enabled {
        true => checkbox,
        false => checkbox
            .disabled(true)
            .with_props(Background::Color(color::BUTTON_OFF)),
    }
}
