//! The color picker: a subwindow attached to the frame's root,
//! its root spanning the window so every pointer event outside its box lands on it and goes no
//! further (modal to its window), the box 296 × 336 left of the side panel, its top at the ink
//! row's top, moved up to stay over the side panel's bottom less 4, never above its top plus 4.
//!
//!
//!
//!
//!
//!
//!
//! every control is a stop of Tab ([`Stop`]), ringed where
//! it is no field: the fields, the switch (Left and Right), Kind, Opacity, Printing method, Print order
//! (Up and Down), the ready colors (the arrows), the buttons. Space presses the control with the focus
//! at its release; Enter on Reset or Cancel presses that one.
//!
//! two rows taller, 296 × 372. The "Kind" row
//! (y 276–300): a drop-down button 112–224 with the pending kind and "▾", reached by Tab after
//! the fields, Up and Down stepping the kind while it has the focus; its list (x 112–224, y
//! 180–276, four rows of 24) opens upward over the switch and the fields, the pending kind
//! marked; a press on a row picks it, a press elsewhere in the picker or Escape closes it (the
//! picker stays). The "Print order" row (y 304–328): ▲ 112–136, "5 of 7" 136–200, ▼ 200–224,
//! disabled at the ends. The buttons at y 336–364.
//!
//! an ink's picker 352 wide; right of the Kind
//! button and of ▼, at x 232–340, the source of the pending kind and of the pending place in the
//! secondary text color, cut with "…". The box's x is at least 4, even over the side panel.
//!
//! the substrate's picker, 296 × 344, titled
//! "Substrate": its Kind row (y 276–300) a drop-down button 112–284 with the pending kind's name
//! cut with "…", its list (x 112–284, y 204–276, three rows) of the substrate's kinds; no Print
//! order row; the buttons at y 308–336.
//!
//! a mark's picker, 296 × 356: "Ready colors" and
//! their squares (x 130–284), the mark's own ringed, in the place of the Kind row; no Print order
//! row and no Reset; Cancel and OK at y 320–348, 20 under the squares. Tab goes round the fields.
//!
//! a mark's picker opened from the options
//! bar's swatch stands with its top left at the swatch's lower left, moved only to stay 4 inside
//! the window; it needs no side panel. In a panel's own window a swatch opens it so too, but over the
//! swatch where the window has no room under it and has over it.
//!
//! an ink's picker 384 × 400, its column of controls at
//! x 128–256 and the sources at x 264–372. Between Kind and Print order (y 332–356, the buttons at
//! y 364–392) the "Printing method" row (y 304–328): a button with the pending method's name cut
//! with "…", reached by Tab after Kind, Up and Down stepping the method; its list (x 128–372,
//! opening upward from y 304) has at most eleven rows of 24, the last "Printing Methods…",
//! and the wheel goes through the rest. In a window too low for the box above the side panel's
//! bottom it ends 8 above the window's bottom.
//!
//! in the Simulation mode an ink's picker is 28 taller,
//! 384 × 428: under Kind (y 304–328) the "Opacity" row, the opacity OK would leave as plain text and
//! the source of the value, Kind's own; the rows and the buttons under it are 28 lower.
//!
//! the Kind list has Semi-opaque after Opaque where the
//! ink's sources give 1–99 %, five rows then; the Opacity row has a number for Semi-opaque alone,
//! else it keeps its place with its name dimmed, an en dash and no source.
//!
//! where an extension lets the number be set the row has
//! a fourth field for it, 56 × 24 at x 128, "%" after it, then the mark of the extension's note.
//! Tab reaches it after Kind; Up and Down step it, taken before its text area by the frame.
//!
//!
//!
//!

use std::cell::Cell;
use std::rc::Rc;

use ifpdf_ui::look;
use ifpdf_ui::look::size::{
    CORNERS, CORNERS_BOX, FIELD_PAD, GAP, GAP_LARGE, GAP_SMALL, HEADER, ICON, ROW, SERVICE_BUTTON,
    STROKE, TEXT_LINE, by_text, middle,
};
use ifpdf_view_commands::{MarkColor, ShownKind};
use ifpdf_view_drawing::SubstrateKind;
use masonry::TextAlign;
use masonry::accesskit::{Action, Node, Role};
use masonry::core::keyboard::{Key, KeyState, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ActionCtx, ChildrenIds, ErasedAction, EventCtx, KeyboardEvent,
    LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx, PointerButton, PointerEvent,
    PointerScrollEvent, PropertiesMut, PropertiesRef, RegisterCtx, Subwindow, TextEvent, Update,
    UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::dpi::{LogicalPosition, PhysicalPosition};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, BezPath, Circle, Point, Rect, RoundedRect, Size, Stroke, Vec2};
use masonry::layout::{AsUnit, LenReq, Length, SizeDef};
use masonry::peniko::{Color, Gradient};
use masonry::properties::{ContentColor, Padding};
use masonry::widgets::{Button, ButtonPress, Label, TextAction};
use tracing::{Span, trace_span};

use super::elided::Elided;
use super::icon::{CURRENT, INK};
use super::ring;
use super::strip;
use super::swatch::{CHOICE, Swatch, SwatchPressed};
use super::tip::{self, Tip};
use crate::content::SECONDARY;
use crate::frame::HAIRLINE;
use crate::picker::{FIELD, Form, Model, OPACITY, PickerInput, PickerShown, rgb_of};
use crate::widgets::handle::number_of;
use crate::widgets::text_edit::{AROUND, TextBox, TextEdit};

/// The width of the line around the box, its lists and its controls.
const LINE: f64 = look::size::LINE.get();
/// The room kept from the side panel, [`GAP`], and from the window's edges.
const MARGIN: f64 = GAP_SMALL;
pub(crate) const BACK: Color = look::color::POPUP;
const WRONG: Color = look::color::picker::WRONG;

/// The box's inner edge; how far one row stands under another; how far under the top of its row a
/// label begins, one pixel under the middle.
const EDGE: f64 = GAP_LARGE;
const PITCH: f64 = ROW + GAP_SMALL;
const LABEL_TOP: f64 = middle(ROW, TEXT_LINE) + 1.0;

/// The parts of the box, in its own coordinates, from the top down: each is counted from what stands
/// over it or before it. The title goes as far as the inner edge of the substrate's box.
const TITLE: Rect = {
    let top = middle(HEADER, TEXT_LINE) + 1.0;
    Rect::new(EDGE, top, RIGHT, top + TEXT_LINE)
};
const SV: Rect = {
    let top = HEADER + GAP;
    Rect::new(EDGE, top, EDGE + FIELD.0, top + FIELD.1)
};
const HUE: Rect = Rect::new(SV.x1 + GAP, SV.y0, SV.x1 + GAP + ICON, SV.y1);
/// The height of the word over the new color and of that under the current one, and the two colors.
const WORD: f64 = TEXT_LINE - 2.0;
const COLOR: Size = Size::new(36.0, 32.0);
const NEW: Rect = {
    let (x, y) = (HUE.x1 + GAP_LARGE, SV.y0 + WORD);
    Rect::new(x, y, x + COLOR.width, y + COLOR.height)
};
const OLD: Rect = Rect::new(NEW.x0, NEW.y1, NEW.x1, NEW.y1 + COLOR.height);
/// The width of a box that ends with those words, the substrate's; its inner right edge, where the
/// title and the buttons of an ink's box end too.
const NARROW: f64 = NEW.x0 + by_text(72.0) + GAP_SMALL;
const RIGHT: f64 = NARROW - EDGE;
const SWITCH: Rect = {
    let top = SV.y1 + GAP_LARGE;
    Rect::new(EDGE, top, EDGE + by_text(72.0), top + ROW)
};
/// A field's letter, the field after it, and how far one letter stands from the next.
const LETTER: f64 = by_text(12.0);
const FIELD_WIDE: f64 = 2.0 * (AROUND.1 + LINE) + by_text(30.0);
const FIELD_PITCH: f64 = LETTER + FIELD_WIDE + GAP_LARGE;
const LETTERS: [f64; 3] = [EDGE, EDGE + FIELD_PITCH, EDGE + 2.0 * FIELD_PITCH];
const FIELDS: [f64; 3] = [
    LETTERS[0] + LETTER,
    LETTERS[1] + LETTER,
    LETTERS[2] + LETTER,
];
const FIELD_ROW: (f64, f64) = {
    let top = SWITCH.y1 + GAP_LARGE;
    (top, top + look::size::FIELD)
};

const KIND_ROW: (f64, f64) = (FIELD_ROW.1 + GAP, FIELD_ROW.1 + GAP + ROW);
const LIST_ROW: f64 = ROW;
/// How far in the words of a row's button stand; its caret, and the room it takes from the words.
const INSET: f64 = FIELD_PAD.1;
const CARET: f64 = 12.0;
const CARET_ROOM: f64 = CARET + GAP_SMALL;
/// Where the value of an ink's row begins, after its name, and ends.
const VALUE: (f64, f64) = {
    let x = EDGE + by_text(112.0) + GAP_SMALL;
    (x, x + INSET + by_text(106.0) + CARET_ROOM)
};
const KIND: Rect = Rect::new(VALUE.0, KIND_ROW.0, VALUE.1, KIND_ROW.1);
/// The source column of an ink's picker.
const SOURCES: (f64, f64) = (VALUE.1 + GAP, VALUE.1 + GAP + by_text(136.0));

const METHOD_ROW: (f64, f64) = under(KIND_ROW);
const METHOD: Rect = Rect::new(VALUE.0, METHOD_ROW.0, VALUE.1, METHOD_ROW.1);
const METHOD_LIST: (f64, f64) = (VALUE.0, SOURCES.1);
const METHOD_ROWS: usize = 11;


const OPACITY_ROW: (f64, f64) = METHOD_ROW;
const OPACITY_ROOM: f64 = PITCH;
/// That row's field, and what is left before "%" and before the note's mark.
const PERCENT: Rect = {
    let top = OPACITY_ROW.0 + middle(ROW, look::size::FIELD);
    let bottom = top + look::size::FIELD;
    Rect::new(VALUE.0, top, VALUE.0 + FIELD_WIDE, bottom)
};
const AFTER: f64 = 6.0;
/// The Print order row: an arrow at each end of the value, the place between them.
const ORDER_ROW: (f64, f64) = under(METHOD_ROW);
const EARLIER: Rect = Rect::new(VALUE.0, ORDER_ROW.0, VALUE.0 + ROW, ORDER_ROW.1);
const LATER: Rect = Rect::new(VALUE.1 - ROW, ORDER_ROW.0, VALUE.1, ORDER_ROW.1);
const PLACE: Rect = Rect::new(EARLIER.x1, ORDER_ROW.0, LATER.x0, ORDER_ROW.1);
/// An ink's buttons, and its box.
const BUTTON_ROW: (f64, f64) = buttons_from(ORDER_ROW.1 + GAP);
pub(crate) const BOX: Size = Size::new(SOURCES.1 + EDGE, BUTTON_ROW.1 + GAP);

/// The row under `row`.
const fn under((top, bottom): (f64, f64)) -> (f64, f64) {
    (top + PITCH, bottom + PITCH)
}

/// A label in `row` from `x0` to `x1`: it ends with the row.
const fn label_in((top, bottom): (f64, f64), x0: f64, x1: f64) -> Rect {
    Rect::new(x0, top + LABEL_TOP, x1, bottom)
}

/// The words of a row's button, and its caret.
const fn words_of(button: Rect) -> Rect {
    let row = (button.y0, button.y1);
    label_in(row, button.x0 + INSET, button.x1 - CARET_ROOM)
}

const fn caret_of(button: Rect) -> Rect {
    let end = button.x1 - GAP_SMALL;
    Rect::new(end - CARET, button.y0, end, button.y1)
}

/// The field of a number of the color, at `x`.
const fn field_at(x: f64) -> Rect {
    Rect::new(x, FIELD_ROW.0, x + FIELD_WIDE, FIELD_ROW.1)
}

/// The buttons' row from `top` down.
const fn buttons_from(top: f64) -> (f64, f64) {
    (top, top + SERVICE_BUTTON)
}

/// Reset at the left edge, then Cancel and OK, which end at `right`.
const fn buttons_to(right: f64) -> [(f64, f64); 3] {
    let word = by_text(72.0);
    let last = right - word;
    let before = last - GAP;
    [
        (EDGE, EDGE + by_text(80.0)),
        (before - word, before),
        (last, right),
    ]
}

/// A list of `rows` rows that opens upward from `row`, as wide as `across`.
const fn list_over(row: f64, across: (f64, f64), rows: usize) -> Rect {
    let top = row - LIST_ROW * rows as f64;
    Rect::new(across.0, top, across.1, row)
}

/// A wheel notch's travel, the scrolled columns' (`scroll.rs` of `ifpdf-ui`).
const WHEEL: f64 = 120.0;

/// The method list's place in the box, `rows` rows long: it opens upward from its row, which lies
/// `lower` down.
fn method_list(rows: usize, lower: f64) -> Rect {
    list_over(METHOD_ROW.0 + lower, METHOD_LIST, rows.min(METHOD_ROWS))
}

/// Where the parts that differ between an ink's picker, the substrate's and a mark's
/// lie.
#[derive(Clone, Copy)]
struct Geometry {
    size: Size,
    /// The title's right end.
    title: f64,
    /// The Kind button, or the ready colors, of which there is no button and no list.
    kind: Rect,
    /// The Kind button and Reset are there.
    kinds: bool,
    list: Rect,
    buttons: (f64, f64),
    /// Where each of them begins and ends.
    across: [(f64, f64); 3],
    /// The ink's rows: Printing method and Print order.
    order: bool,
    /// How much lower the Opacity row puts them; 0 without it.
    lower: f64,
}

impl Geometry {
    /// A part of the rows Printing method and Print order.
    fn lowered(&self, rect: Rect) -> Rect {
        rect + Vec2::new(0.0, self.lower)
    }
}

/// An ink's picker; its list has as many rows as the ink has kinds.
const FOR_INK: Geometry = Geometry {
    size: BOX,
    title: TITLE.x1,
    kind: KIND,
    kinds: true,
    list: Rect::ZERO,
    buttons: BUTTON_ROW,
    across: buttons_to(RIGHT),
    order: true,
    lower: 0.0,
};

/// The substrate's picker: its one row is the last.
const FOR_SUBSTRATE: Geometry = {
    let across = (EDGE + by_text(96.0) + GAP_SMALL, RIGHT);
    let buttons = buttons_from(KIND_ROW.1 + GAP);
    Geometry {
        size: Size::new(NARROW, buttons.1 + GAP),
        title: TITLE.x1,
        kind: Rect::new(across.0, KIND_ROW.0, across.1, KIND_ROW.1),
        kinds: true,
        list: list_over(KIND_ROW.0, across, SubstrateKind::ALL.len()),
        buttons,
        across: buttons_to(RIGHT),
        order: false,
        lower: 0.0,
    }
};

/// A mark's picker: the ready colors end at its inner right edge, and it is wider than the
/// substrate's where their row is.
const FOR_MARK: Geometry = {
    let ready = CHOICE.width * MarkColor::READY.len() as f64;
    let row = EDGE + by_text(108.0) + GAP_SMALL + ready + EDGE;
    let width = NARROW.max(row);
    let right = width - EDGE;
    let buttons = buttons_from(KIND_ROW.1 + GAP + GAP_LARGE);
    Geometry {
        size: Size::new(width, buttons.1 + GAP),
        title: width - GAP_SMALL,
        kind: Rect::new(right - ready, KIND_ROW.0, right, KIND_ROW.1),
        kinds: false,
        list: Rect::ZERO,
        buttons,
        across: buttons_to(right),
        order: false,
        lower: 0.0,
    }
};
/// An arrow that cannot act.
const DISABLED: Color = look::color::INK_OFF;

/// What a field says to the picker.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FieldAct {
    Focused,
    /// The text edited.
    Changed(String),
    /// The focus left it: an edited text is applied.
    Left,
    Entered(String),
    Escape,
}

/// A text field of the picker: a text input that says when the focus leaves it.
pub(crate) struct PickerField {
    input: WidgetPod<TextBox>,
}

impl PickerField {
    fn new(area: NewWidget<TextEdit>) -> PickerField {
        // Above and below as in the panels' number fields: the toolkit's padding is for a taller box.
        let padding = Padding {
            top: FIELD_PAD.0.px(),
            bottom: FIELD_PAD.0.px(),
            ..Padding::horizontal(AROUND.1.px())
        };
        PickerField {
            input: TextBox::new(area).padded(padding).to_pod(),
        }
    }

    fn set_text(this: &mut WidgetMut<'_, Self>, text: &str) {
        let mut input = this.ctx.get_mut(&mut this.widget.input);
        let mut area = TextBox::text_mut(&mut input);
        TextEdit::reset_text(&mut area, text);
    }
}

impl Widget for PickerField {
    type Action = FieldAct;

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        _source: WidgetId,
    ) {
        if let Some(action) = action.downcast_ref::<TextAction>() {
            match action {
                TextAction::Changed(text) => {
                    ctx.submit_action::<FieldAct>(FieldAct::Changed(text.clone()));
                }
                TextAction::Entered(text) => {
                    ctx.submit_action::<FieldAct>(FieldAct::Entered(text.clone()));
                }
                // The text area's Escape (its third action, named in Masonry's spelling).
                _ => ctx.submit_action::<FieldAct>(FieldAct::Escape),
            }
            ctx.set_handled();
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::ChildFocusChanged(true) => ctx.submit_action::<FieldAct>(FieldAct::Focused),
            Update::ChildFocusChanged(false) => {
                ctx.submit_action::<FieldAct>(FieldAct::Left);
            }
            _ => {}
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.input);
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match axis {
            Axis::Horizontal => FIELD_WIDE.px(),
            Axis::Vertical => look::size::FIELD.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.input, size);
        ctx.place_child(&mut self.input, Point::ORIGIN);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.input.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("PickerField", id = id.trace())
    }
}





pub(crate) struct PickerTexts {
    pub title: String,
    pub words: [String; 7],
    pub kind: String,
    pub order: String,
    pub kinds: Vec<String>,
    pub ready: Vec<String>,
    pub places: Vec<String>,
    /// OK stands before Cancel, as on Windows.
    pub ok_first: bool,
    /// "Printing method".
    pub method_label: String,
    /// "Opacity".
    pub opacity_label: String,
    /// "Hue", "Saturation and value", "Saturation", "Value": the strip and the field for a screen
    /// reader.
    pub shades: [String; 4],
    pub live: PickerLive,
}

/// The texts that change while the picker is open.
pub(crate) struct PickerLive {
    /// The sources of the pending kind, place and method.
    pub sources: [String; 3],
    /// The pending method's name, or "Not Set".
    pub method: String,
    /// The method list's rows.
    pub methods: Vec<String>,
    /// The opacity OK would leave, with its unit, the unit alone after a field; empty without its
    /// row.
    pub opacity: String,
    /// The row's name and the note of the field's extension.
    pub tip: Option<(String, String)>,
    /// The saturation and the value of the color, whole percent with the unit.
    pub percents: [String; 2],
}

/// The index of the pending kind among the kinds' names.
fn index(shown: &PickerShown) -> usize {
    match shown.form {
        Form::Substrate(kind) => SubstrateKind::ALL.iter().position(|&k| k == kind),
        Form::Ink => ShownKind::ALL.iter().position(|&k| k == shown.kind),
        Form::Mark(_) => None,
    }
    .unwrap_or(0)
}

/// The names the Kind list shows, by their place among all the names: an ink's rows,
/// the substrate's three.
fn list_rows(shown: &PickerShown) -> Vec<usize> {
    match shown.form {
        Form::Substrate(_) => (0..SubstrateKind::ALL.len()).collect(),
        Form::Ink => (shown.kinds.iter())
            .filter_map(|kind| ShownKind::ALL.iter().position(|k| k == kind))
            .collect(),
        Form::Mark(_) => Vec::new(),
    }
}

/// The pending kind's row in the list.
fn marked(shown: &PickerShown) -> usize {
    let at = index(shown);
    list_rows(shown)
        .iter()
        .position(|&name| name == at)
        .unwrap_or(0)
}

/// An ink's Kind list: its rows open upward from the button.
fn ink_list(shown: &PickerShown) -> Rect {
    list_over(KIND_ROW.0, VALUE, shown.kinds.len())
}

/// The geometry of the picker shown.
fn geometry(shown: &PickerShown) -> Geometry {
    match shown.form {
        Form::Ink if shown.opacity.is_some() => Geometry {
            size: Size::new(BOX.width, BOX.height + OPACITY_ROOM),
            buttons: (BUTTON_ROW.0 + OPACITY_ROOM, BUTTON_ROW.1 + OPACITY_ROOM),
            lower: OPACITY_ROOM,
            list: ink_list(shown),
            ..FOR_INK
        },
        Form::Ink => Geometry {
            list: ink_list(shown),
            ..FOR_INK
        },
        Form::Substrate(_) => FOR_SUBSTRATE,
        Form::Mark(_) => FOR_MARK,
    }
}

/// The Kind list, open: an ink's four or five kinds in rows of 24, the pending one
/// marked, on the dropdowns' background and border. It answers no event: a press goes on
/// to the picker.
struct KindList {
    /// Every kind's name; `rows` says which show, in their order.
    labels: Vec<WidgetPod<Label>>,
    rows: Vec<usize>,
    marked: usize,
    size: Size,
}

impl Widget for KindList {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for label in &mut self.labels {
            ctx.register_child(label);
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match axis {
            Axis::Horizontal => self.size.width.px(),
            Axis::Vertical => self.size.height.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {
        for (name, label) in self.labels.iter_mut().enumerate() {
            let row = self.rows.iter().position(|&shown| shown == name);
            ctx.set_stashed(label, row.is_none());
            if let Some(row) = row {
                ctx.run_layout(label, Size::new(self.size.width - 2.0 * GAP, TEXT_LINE));
                ctx.place_child(label, Point::new(GAP, LIST_ROW * row as f64 + LABEL_TOP));
            }
        }
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let area = ctx.content_box();
        painter.fill(area, BACK).draw();
        let y = LIST_ROW * self.marked as f64;
        let marked = Rect::new(area.x0, y, area.x1, y + LIST_ROW);
        painter.fill(marked.inset(-LINE), CURRENT).draw();
        painter
            .stroke(area.inset(-LINE / 2.0), &Stroke::new(LINE), HAIRLINE)
            .draw();
    }

    fn accessibility_role(&self) -> Role {
        Role::ListBox
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.extend(self.labels.iter().map(WidgetPod::id));
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("KindList", id = id.trace())
    }
}

/// The method list, open: at most eleven rows of 24, each cut with "…", the pending
/// method's marked; the wheel goes through the rest by rows, a thumb showing where. It takes the
/// wheel alone: a press goes on to the picker.
struct MethodList {
    rows: Vec<WidgetPod<Elided>>,
    /// The rows' texts.
    texts: Vec<String>,
    marked: Option<usize>,
    /// The first row shown: the picker reads by it the row a press falls on.
    first: Rc<Cell<usize>>,
    /// The wheel's travel short of a row.
    travel: f64,
}

impl MethodList {
    fn new(texts: Vec<String>, marked: Option<usize>, first: Rc<Cell<usize>>) -> MethodList {
        MethodList {
            rows: (texts.iter())
                .map(|text| NewWidget::new(Elided::new(text.as_str())).to_pod())
                .collect(),
            texts,
            marked,
            first,
            travel: 0.0,
        }
    }

    /// The furthest the first row may stand.
    fn last_first(&self) -> usize {
        self.rows.len().saturating_sub(METHOD_ROWS)
    }

    /// Brings the marked row into view, the first rows with none.
    fn reveal(&mut self) {
        let marked = self.marked.unwrap_or(0);
        let first = (self.first.get())
            .clamp((marked + 1).saturating_sub(METHOD_ROWS), marked)
            .min(self.last_first());
        self.first.set(first);
    }

    /// The rows and the marked one anew; just `opened`, or another row marked, shows it.
    fn set(this: &mut WidgetMut<'_, Self>, texts: &[String], marked: Option<usize>, opened: bool) {
        let moved = opened || this.widget.marked != marked;
        if this.widget.texts != texts {
            this.widget.texts = texts.to_vec();
            if this.widget.rows.len() > texts.len() {
                for pod in this.widget.rows.split_off(texts.len()) {
                    this.ctx.remove_child(pod);
                }
            }
            let mut texts = texts.iter();
            for (pod, text) in this.widget.rows.iter_mut().zip(&mut texts) {
                Elided::set_text(&mut this.ctx.get_mut(pod), text.as_str());
            }
            for text in texts {
                let pod = NewWidget::new(Elided::new(text.as_str())).to_pod();
                this.widget.rows.push(pod);
            }
            this.ctx.children_changed();
        }
        this.widget.marked = marked;
        if moved {
            this.widget.reveal();
        }
        let first = this.widget.first.get().min(this.widget.last_first());
        this.widget.first.set(first);
        this.ctx.request_layout();
        this.ctx.request_paint_only();
    }
}

impl Widget for MethodList {
    type Action = ();

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let PointerEvent::Scroll(PointerScrollEvent { delta, .. }) = event else {
            return;
        };
        let scale = ctx.scale_factor();
        let line = PhysicalPosition {
            x: WHEEL * scale,
            y: WHEEL * scale,
        };
        let size = ctx.content_box().size();
        let page = PhysicalPosition {
            x: size.width * scale,
            y: size.height * scale,
        };
        let LogicalPosition { y, .. } = delta.to_pixel_delta(line, page).to_logical::<f64>(scale);
        self.travel -= y;
        let rows = (self.travel / LIST_ROW).trunc();
        self.travel -= rows * LIST_ROW;
        let first = (self.first.get() as f64 + rows).clamp(0.0, self.last_first() as f64) as usize;
        if first != self.first.get() {
            self.first.set(first);
            ctx.request_layout();
            ctx.request_paint_only();
        }
        ctx.set_handled();
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for row in &mut self.rows {
            ctx.register_child(row);
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        let size = method_list(self.rows.len(), 0.0).size();
        match axis {
            Axis::Horizontal => size.width.px(),
            Axis::Vertical => size.height.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let first = self.first.get();
        for (at, row) in self.rows.iter_mut().enumerate() {
            let shown = (first..first + METHOD_ROWS).contains(&at);
            ctx.set_stashed(row, !shown);
            if shown {
                ctx.run_layout(row, Size::new(size.width - 2.0 * GAP, TEXT_LINE));
                let y = LIST_ROW * (at - first) as f64 + LABEL_TOP;
                ctx.place_child(row, Point::new(GAP, y));
            }
        }
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let area = ctx.content_box();
        let first = self.first.get();
        painter.fill(area, BACK).draw();
        let marked = self.marked.and_then(|at| at.checked_sub(first));
        if let Some(row) = marked.filter(|&row| row < METHOD_ROWS) {
            let y = LIST_ROW * row as f64;
            let marked = Rect::new(area.x0, y, area.x1, y + LIST_ROW);
            painter.fill(marked.inset(-LINE), CURRENT).draw();
        }
        if self.rows.len() > METHOD_ROWS {
            let of = area.height() / self.rows.len() as f64;
            let y = area.y0 + of * first as f64;
            let thumb = Rect::new(area.x1 - 6.0, y, area.x1 - 3.0, y + of * METHOD_ROWS as f64);
            painter.fill(thumb.to_rounded_rect(1.5), HAIRLINE).draw();
        }
        painter
            .stroke(area.inset(-LINE / 2.0), &Stroke::new(LINE), HAIRLINE)
            .draw();
    }

    fn accessibility_role(&self) -> Role {
        Role::ListBox
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.extend(self.rows.iter().map(WidgetPod::id));
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("MethodList", id = id.trace())
    }
}

/// What a press in the box is dragging.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    Field,
    Hue,
}

/// A value of the color a screen reader reads and sets: a slider is one value, and the field holds two.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shade {
    Hue,
    Saturation,
    Value,
}

impl Shade {
    /// The greatest number it has: degrees of the hue, percent of the others.
    fn most(self) -> f64 {
        match self {
            Shade::Hue => 360.0,
            Shade::Saturation | Shade::Value => 100.0,
        }
    }

    /// Its number, whole, in a color of the picker.
    fn of(self, [h, s, v]: [f64; 3]) -> f64 {
        match self {
            Shade::Hue => h.round(),
            Shade::Saturation => (100.0 * s).round(),
            Shade::Value => (100.0 * v).round(),
        }
    }

    /// The press in the strip or the field that sets it to `to` and leaves the others: the field's y
    /// runs down, the value up.
    fn pressed(self, to: f64, [_, s, v]: [f64; 3]) -> PickerInput {
        let part = to / self.most();
        let field = |s: f64, v: f64| PickerInput::Field {
            x: s * FIELD.0,
            y: (1.0 - v) * FIELD.1,
        };
        match self {
            Shade::Hue => PickerInput::Hue { y: part * FIELD.1 },
            Shade::Saturation => field(part, v),
            Shade::Value => field(s, part),
        }
    }
}

/// A [`Shade`] set to a number by a screen reader.
#[derive(Debug)]
struct Shaded(Shade, f64);

/// The slider of a [`Shade`] for a screen reader, over the strip or the field the picker draws: it
/// paints nothing, takes no pointer and is no stop of Tab (the three fields set the same color by
/// the keys).
struct ShadeSlider {
    shade: Shade,
    name: String,
    at: f64,
    /// The number with its unit; empty for the hue, whose number is read as it is.
    said: String,
}

impl ShadeSlider {
    fn set(this: &mut WidgetMut<'_, Self>, at: f64, said: String) {
        if this.widget.at != at || this.widget.said != said {
            this.widget.at = at;
            this.widget.said = said;
            this.ctx.request_accessibility_update();
        }
    }
}

impl Widget for ShadeSlider {
    type Action = Shaded;

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        let to = match event.action {
            Action::Increment => Some((self.at + 1.0).min(self.shade.most())),
            Action::Decrement => Some((self.at - 1.0).max(0.0)),
            Action::SetValue => {
                number_of(event.data.as_ref()).filter(|to| (0.0..=self.shade.most()).contains(to))
            }
            _ => return,
        };
        if let Some(to) = to.filter(|to| *to != self.at) {
            ctx.submit_action::<Shaded>(Shaded(self.shade, to));
        }
        ctx.set_handled();
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        Length::ZERO
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::Slider
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(self.shade.most());
        node.set_numeric_value_step(1.0);
        node.set_numeric_value(self.at);
        if !self.said.is_empty() {
            node.set_value(self.said.clone());
        }
        for action in [Action::SetValue, Action::Increment, Action::Decrement] {
            node.add_action(action);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("ShadeSlider", id = id.trace())
    }
}

/// The place in the print order for a screen reader, over the number the picker draws: it paints
/// nothing and takes no pointer; the keys are the picker's.
struct PlaceNumber {
    name: String,
    at: usize,
    count: usize,
}

/// The place set by a screen reader: a place later in the order, or earlier.
#[derive(Debug)]
struct Placed(bool);

impl Widget for PlaceNumber {
    type Action = Placed;

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        let (later, moves) = match event.action {
            Action::Increment => (true, self.at < self.count),
            Action::Decrement => (false, self.at > 1),
            _ => return,
        };
        if moves {
            ctx.submit_action::<Placed>(Placed(later));
        }
        ctx.set_handled();
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        Length::ZERO
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::SpinButton
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        node.set_min_numeric_value(1.0);
        node.set_max_numeric_value(self.count as f64);
        node.set_numeric_value_step(1.0);
        node.set_numeric_value(self.at as f64);
        for action in [Action::Increment, Action::Decrement] {
            node.add_action(action);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("PlaceNumber", id = id.trace())
    }
}

/// The color field for a screen reader: a group with the sliders of the saturation and of the value.
struct ShadeField {
    name: String,
    sliders: [WidgetPod<ShadeSlider>; 2],
}

impl Widget for ShadeField {
    type Action = NoAction;

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for slider in &mut self.sliders {
            ctx.register_child(slider);
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        Length::ZERO
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        for slider in &mut self.sliders {
            ctx.run_layout(slider, size);
            ctx.place_child(slider, Point::ZERO);
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::Group
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        self.sliders.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("ShadeField", id = id.trace())
    }
}

/// The ready colors of a mark: for a screen reader a group that names them.
struct ReadyColors {
    name: String,
    squares: Vec<WidgetPod<Swatch>>,
}

impl Widget for ReadyColors {
    type Action = NoAction;

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for square in &mut self.squares {
            ctx.register_child(square);
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        Length::ZERO
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {
        for (at, square) in self.squares.iter_mut().enumerate() {
            ctx.run_layout(square, CHOICE);
            ctx.place_child(square, Point::new(CHOICE.width * at as f64, 0.0));
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::RadioGroup
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        node.set_size_of_set(self.squares.len());
    }

    fn children_ids(&self) -> ChildrenIds {
        self.squares.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("ReadyColors", id = id.trace())
    }
}

/// What Tab stops at.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// A field, by its place among them.
    Field(usize),
    /// "RGB | Lab".
    Switch,
    Kind,
    Method,
    Order,
    /// The ready colors, one stop for all.
    Ready,
    /// A button, by its place among them.
    Button(usize),
}

pub(crate) struct Picker {
    shown: PickerShown,
    /// The side panel in the window, its left edge the boundary's, as the frame last laid it out.
    side: Rc<Cell<Rect>>,
    /// The box's top left in the window, at the last layout.
    origin: Point,
    title: WidgetPod<Elided>,
    /// New, Current, RGB, Lab, then the three fields' letters.
    labels: Vec<WidgetPod<Label>>,
    fields: Vec<WidgetPod<PickerField>>,
    /// The fields' text areas, for Tab.
    areas: Vec<WidgetId>,
    focused: Option<usize>,
    /// The fields' texts edited and not yet applied.
    edits: [Option<String>; 4],
    /// Whether the Opacity row's field has the focus: the frame takes Up and Down then.
    in_percent: Rc<Cell<bool>>,
    /// The mark with the note of that field's extension.
    tip: Option<WidgetPod<Tip>>,
    /// Reset, then Cancel and OK, on Windows OK and Cancel.
    buttons: Vec<WidgetPod<Button>>,
    /// The place of OK among them.
    ok: usize,
    drag: Option<Drag>,
    /// "Kind", "Print order", the pending kind's name, the place, "Printing method",
    /// "Opacity", its value.
    rows: Vec<WidgetPod<Label>>,
    /// A mark's ready colors.
    ready: Option<WidgetPod<ReadyColors>>,
    /// Their squares, for the press.
    ready_ids: Vec<WidgetId>,
    /// The substrate's pending kind's name, cut with "…".
    name: WidgetPod<Elided>,
    list: WidgetPod<KindList>,
    kinds: Vec<String>,
    /// The title's text, the box's accessible name.
    title_text: String,
    places: Vec<String>,
    /// The control with the focus that is no field; of the ready colors the one the arrows came to.
    stop: Option<Stop>,
    ready_at: usize,
    /// The keys came to it, not the pointer: it is ringed.
    ringed: bool,
    /// Where Space went down: its release acts there alone.
    space: Option<Stop>,
    /// The last press closed the open list: a button it fell on does not act.
    closed_list: bool,
    /// The sources of the pending kind, place and method, then the opacity's, which
    /// is the kind's.
    sources: Vec<WidgetPod<Elided>>,
    /// The pending method's name, in its button.
    method: WidgetPod<Elided>,
    methods: WidgetPod<MethodList>,
    /// The method list's first row shown.
    method_first: Rc<Cell<usize>>,
    /// The place in the print order for a screen reader.
    order: WidgetPod<PlaceNumber>,
    /// The strip and the field for a screen reader.
    hue: WidgetPod<ShadeSlider>,
    field: WidgetPod<ShadeField>,
}

/// The fields' letters of a model.
fn letters(model: Model) -> [&'static str; 3] {
    match model {
        Model::Rgb => ["R", "G", "B"],
        Model::Lab => ["L", "a", "b"],
    }
}

impl Picker {
    pub(crate) fn new(
        shown: PickerShown,
        texts: PickerTexts,
        side: Rc<Cell<Rect>>,
        in_percent: Rc<Cell<bool>>,
    ) -> Picker {
        in_percent.set(false);
        let ready_name = texts.kind.clone();
        let slider = |shade: Shade, name: String, said: String| {
            let at = shade.of(shown.hsv);
            let slider = ShadeSlider {
                shade,
                name,
                at,
                said,
            };
            NewWidget::new(slider).to_pod()
        };
        let [hue, name, saturation, value] = texts.shades;
        let [first, second] = texts.live.percents;
        let hue = slider(Shade::Hue, hue, String::new());
        let sliders = [
            slider(Shade::Saturation, saturation, first),
            slider(Shade::Value, value, second),
        ];
        let field = NewWidget::new(ShadeField { name, sliders }).to_pod();
        let percent = shown.entry.as_ref().map(|entry| entry.text.clone());
        let [new, current, reset, cancel, ok, rgb, lab] = texts.words;
        let kinds = texts.kinds;
        let places = texts.places;
        // The substrate's picker has no place (0).
        let place = shown.place.checked_sub(1).and_then(|at| places.get(at));
        let place = place.cloned().unwrap_or_default();
        let name = kinds.get(index(&shown)).cloned().unwrap_or_default();
        let opacity = texts.opacity_label.clone();
        let order = PlaceNumber {
            name: texts.order.clone(),
            at: shown.place,
            count: shown.count,
        };
        let rows = [
            look::label(texts.kind),
            look::label(texts.order),
            look::label(if shown.form == Form::Ink {
                name.clone()
            } else {
                String::new()
            }),
            look::label(place).with_text_alignment(TextAlign::Center),
            look::label(texts.method_label),
            look::label(texts.opacity_label),
            look::label(texts.live.opacity),
        ]
        .into_iter()
        .enumerate()
        .map(|(at, label)| {
            let label = NewWidget::new(label);
            // The Opacity row with no number is dimmed.
            match shown.opacity {
                Some(None) if at >= 5 => label.with_props(ContentColor::new(DISABLED)).to_pod(),
                _ => label.to_pod(),
            }
        })
        .collect();
        let list = KindList {
            labels: kinds
                .iter()
                .map(|name| NewWidget::new(look::label(name.clone())).to_pod())
                .collect(),
            rows: list_rows(&shown),
            marked: marked(&shown),
            size: geometry(&shown).list.size(),
        };
        let mut labels: Vec<WidgetPod<Label>> = [new, current, rgb, lab]
            .into_iter()
            .map(|text| NewWidget::new(look::label(text)).to_pod())
            .collect();
        for letter in letters(shown.model) {
            labels.push(NewWidget::new(look::label(letter)).to_pod());
        }
        let mut areas = Vec::new();
        let mut names = letters(shown.model).into_iter().chain([opacity.as_str()]);
        let fields = shown
            .fields
            .iter()
            .chain([&percent.unwrap_or_default()])
            .map(|text| {
                let area = TextEdit::new(text).with_word_wrap(false);
                let area = NewWidget::new(area.named(names.next().unwrap_or_default()));
                areas.push(area.id());
                NewWidget::new(PickerField::new(area)).to_pod()
            })
            .collect();
        let (pair, ok) = match texts.ok_first {
            true => ([ok, cancel], 1),
            false => ([cancel, ok], 2),
        };
        let buttons = ([reset].into_iter().chain(pair))
            .map(|text| NewWidget::new(Button::new(NewWidget::new(look::label(text)))).to_pod())
            .collect();
        let [kind, place, method] = texts.live.sources;
        let sources = [kind.clone(), place, method, kind]
            .into_iter()
            .map(|text| NewWidget::new(Elided::new(text).color(SECONDARY)).to_pod())
            .collect();
        let ready = match &shown.form {
            Form::Mark(pick) => {
                let colors = pick.ready().zip(texts.ready).enumerate();
                let squares = colors.map(|(at, ((_, color), name))| {
                    let square = Swatch::choice(color.rgb(), name, color == pick.color);
                    NewWidget::new(square.placed(at)).to_pod()
                });
                Some(ReadyColors {
                    name: ready_name,
                    squares: squares.collect(),
                })
            }
            _ => None,
        };
        let ready_ids = (ready.iter().flat_map(|ready| &ready.squares))
            .map(WidgetPod::id)
            .collect();
        let ready = ready.map(|ready| NewWidget::new(ready).to_pod());
        let method_first = Rc::new(Cell::new(0));
        let mut methods = MethodList::new(texts.live.methods, shown.marked, method_first.clone());
        methods.reveal();
        Picker {
            ok,
            sources,
            method: NewWidget::new(Elided::new(texts.live.method)).to_pod(),
            methods: NewWidget::new(methods).to_pod(),
            method_first,
            ready,
            ready_ids,
            title: NewWidget::new(Elided::new(texts.title.clone())).to_pod(),
            title_text: texts.title,
            name: NewWidget::new(Elided::new(name)).to_pod(),
            shown,
            side,
            origin: Point::ZERO,
            labels,
            fields,
            areas,
            focused: None,
            edits: Default::default(),
            in_percent,
            tip: (texts.live.tip).map(|(name, note)| NewWidget::new(Tip::new(name, note)).to_pod()),
            buttons,
            drag: None,
            rows,
            list: NewWidget::new(list).to_pod(),
            kinds,
            places,
            stop: None,
            ready_at: 0,
            ringed: false,
            space: None,
            order: NewWidget::new(order).to_pod(),
            closed_list: false,
            hue,
            field,
        }
    }

    /// Brings the picker to the Window's state: the colors, the model's letters, the fields whose
    /// text the state changed.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, shown: PickerShown, live: PickerLive) {
        let old = std::mem::replace(&mut this.widget.shown, shown);
        let shown = this.widget.shown.clone();
        if old.hsv != shown.hsv {
            let mut hue = this.ctx.get_mut(&mut this.widget.hue);
            ShadeSlider::set(&mut hue, Shade::Hue.of(shown.hsv), String::new());
            drop(hue);
            let mut field = this.ctx.get_mut(&mut this.widget.field);
            for (pod, said) in field.widget.sliders.iter_mut().zip(live.percents) {
                let mut slider = field.ctx.get_mut(pod);
                let at = slider.widget.shade.of(shown.hsv);
                ShadeSlider::set(&mut slider, at, said);
            }
        }
        if old.sources != shown.sources {
            let [kind, place, method] = live.sources;
            let texts = [kind.clone(), place, method, kind];
            for (pod, text) in this.widget.sources.iter_mut().zip(texts) {
                Elided::set_text(&mut this.ctx.get_mut(pod), text);
            }
        }
        if old.method != shown.method {
            Elided::set_text(&mut this.ctx.get_mut(&mut this.widget.method), live.method);
        }
        if old.entry != shown.entry {
            match &shown.entry {
                Some(entry) if old.entry.as_ref().is_some_and(|old| old.text == entry.text) => {}
                Some(entry) => {
                    if let Some(pod) = this.widget.fields.get_mut(OPACITY) {
                        PickerField::set_text(&mut this.ctx.get_mut(pod), &entry.text);
                    }
                }
                None => this.widget.edits[OPACITY] = None,
            }
            let note = |shown: &PickerShown| shown.entry.as_ref().and_then(|at| at.tip.clone());
            if note(&old) != note(&shown) {
                if let Some(pod) = this.widget.tip.take() {
                    this.ctx.remove_child(pod);
                }
                let tip = live.tip.map(|(name, note)| Tip::new(name, note));
                this.widget.tip = tip.map(|tip| NewWidget::new(tip).to_pod());
                this.ctx.children_changed();
            }
            this.ctx.request_layout();
        }
        if old.opacity != shown.opacity || old.entry.is_some() != shown.entry.is_some() {
            if let Some(pod) = this.widget.rows.get_mut(6) {
                Label::set_text(&mut this.ctx.get_mut(pod), live.opacity);
            }
            let ink = if shown.opacity == Some(None) {
                DISABLED
            } else {
                INK
            };
            for pod in this.widget.rows.iter_mut().skip(5) {
                this.ctx.get_mut(pod).insert_prop(ContentColor::new(ink));
            }
            // The mode may have changed, and the row come or gone with it.
            this.ctx.request_layout();
        }
        let opened = shown.method_listing && !old.method_listing;
        let changed = old.methods != shown.methods || old.marked != shown.marked;
        if opened || changed {
            let mut list = this.ctx.get_mut(&mut this.widget.methods);
            MethodList::set(&mut list, &live.methods, shown.marked, opened);
        }
        if old.methods.len() != shown.methods.len() || old.method_listing != shown.method_listing {
            this.ctx.request_layout();
        }
        if old.model != shown.model {
            let pods = this.widget.labels.iter_mut().skip(4);
            for (pod, letter) in pods.zip(letters(shown.model)) {
                let mut label = this.ctx.get_mut(pod);
                Label::set_text(&mut label, letter);
            }
            for (pod, letter) in this.widget.fields.iter_mut().zip(letters(shown.model)) {
                let mut field = this.ctx.get_mut(pod);
                let mut input = field.ctx.get_mut(&mut field.widget.input);
                TextEdit::set_name(&mut TextBox::text_mut(&mut input), letter);
            }
        }
        if old.kind != shown.kind || old.form != shown.form {
            let name = this.widget.kinds.get(index(&shown)).cloned();
            let name = name.unwrap_or_default();
            if matches!(shown.form, Form::Substrate(_)) {
                Elided::set_text(&mut this.ctx.get_mut(&mut this.widget.name), name);
            } else if let Some(pod) = this.widget.rows.get_mut(2) {
                Label::set_text(&mut this.ctx.get_mut(pod), name);
            }
        }
        if old.kind != shown.kind || old.form != shown.form || old.kinds != shown.kinds {
            let mut list = this.ctx.get_mut(&mut this.widget.list);
            list.widget.rows = list_rows(&shown);
            list.widget.marked = marked(&shown);
            list.widget.size = geometry(&shown).list.size();
            list.ctx.request_layout();
        }
        if old.place != shown.place {
            let place = shown.place.checked_sub(1);
            let place = place.and_then(|at| this.widget.places.get(at)).cloned();
            if let (Some(pod), Some(place)) = (this.widget.rows.get_mut(3), place) {
                Label::set_text(&mut this.ctx.get_mut(pod), place);
            }
            let mut order = this.ctx.get_mut(&mut this.widget.order);
            order.widget.at = shown.place;
            order.ctx.request_accessibility_update();
        }
        if old.listing != shown.listing {
            this.ctx.request_layout();
        }
        let fields = this.widget.fields.iter_mut().zip(&old.fields);
        for ((pod, old), text) in fields.zip(&shown.fields) {
            if old != text {
                let mut field = this.ctx.get_mut(pod);
                PickerField::set_text(&mut field, text);
            }
        }
        this.ctx.request_paint_only();
    }

    /// The text typed in the Opacity row's field and not yet applied, taken: the field shows the
    /// percent in effect again.
    pub(crate) fn take_percent(this: &mut WidgetMut<'_, Self>) -> Option<String> {
        let edit = this.widget.edits[OPACITY].take()?;
        let text = this.widget.shown.entry.as_ref()?.text.clone();
        if let Some(pod) = this.widget.fields.get_mut(OPACITY) {
            PickerField::set_text(&mut this.ctx.get_mut(pod), &text);
        }
        Some(edit)
    }

    /// The first field's text area: it has the focus when the picker opens.
    pub(crate) fn first_field(&self) -> Option<WidgetId> {
        self.areas.first().copied()
    }

    /// The Opacity row's text area.
    #[cfg(test)]
    pub(crate) fn percent_area(&self) -> Option<WidgetId> {
        self.areas.get(OPACITY).copied()
    }

    /// The box's top left in the window, at the last layout.
    #[cfg(test)]
    pub(crate) fn origin(&self) -> Point {
        self.origin
    }

    /// The box's size, as its form makes it.
    #[cfg(test)]
    pub(crate) fn size(&self) -> Size {
        geometry(&self.shown).size
    }

    /// The words over and under the two colors, New and Current.
    #[cfg(test)]
    pub(crate) fn words(&self) -> Vec<WidgetId> {
        self.labels.iter().take(2).map(WidgetPod::id).collect()
    }

    /// The title's text and the substrate's kind name's widget.
    #[cfg(test)]
    pub(crate) fn title_and_name(&self) -> (&str, WidgetId) {
        (&self.title_text, self.name.id())
    }

    /// The box in the window; from the options bar's swatch, at the swatch's lower
    /// left, moved only to stay inside the window of `window`'s size; in a
    /// panel's own window first turned to the swatch's upper side where only there is room.
    fn place(&self, window: Size) -> Point {
        let side = self.side.get();
        let size = geometry(&self.shown).size;
        if let Some([x, y]) = self.shown.corner {
            let inside =
                |from: f64, length: f64, room: f64| from.min(room - MARGIN - length).max(MARGIN);
            let over = self.shown.top - size.height;
            let turned = self.shown.own.is_some()
                && y + size.height > window.height - MARGIN
                && over >= MARGIN;
            let y = if turned { over } else { y };
            return Point::new(
                inside(x, size.width, window.width),
                inside(y, size.height, window.height),
            );
        }
        // At least 4 from the window's left, over the side panel if need be.
        let x = (side.x0 - GAP - size.width).max(MARGIN);
        // A side panel too low for the box: the window bounds it, 8 above its bottom.
        let (least, most) = if side.y0 + size.height + 2.0 * MARGIN <= side.y1 {
            (side.y0 + MARGIN, side.y1 - MARGIN)
        } else {
            (MARGIN, window.height - GAP)
        };
        let y = self.shown.top.min(most - size.height);
        Point::new(x, y.max(least))
    }

    /// The button of the row at `x` of the box.
    #[cfg(test)]
    pub(crate) fn button_at(&self, x: f64) -> WidgetId {
        let mut row = self.buttons.iter().zip(geometry(&self.shown).across);
        let button = row.find(|(_, (x0, x1))| (*x0..*x1).contains(&x));
        button.expect("a button").0.id()
    }

    /// What Tab goes round, from the top down, the controls that show: the color's fields, the switch,
    /// the Kind button, the Opacity row's field, the method button, the
    /// print order, the ready colors and the buttons as they stand.
    fn stops(&self) -> Vec<Stop> {
        let geometry = geometry(&self.shown);
        let mut stops: Vec<Stop> = (0..OPACITY).map(Stop::Field).collect();
        stops.push(Stop::Switch);
        stops.extend(geometry.kinds.then_some(Stop::Kind));
        stops.extend((self.shown.entry.as_ref()).map(|_| Stop::Field(OPACITY)));
        if geometry.order {
            stops.extend([Stop::Method, Stop::Order]);
        }
        stops.extend((!self.ready_ids.is_empty()).then_some(Stop::Ready));
        // Reset is there as the Kind button is.
        let first = if geometry.kinds { 0 } else { 1 };
        stops.extend((first..self.buttons.len()).map(Stop::Button));
        stops
    }

    /// Tab, or with Shift back: the focus to the next stop.
    fn tab(&mut self, ctx: &mut EventCtx<'_>, back: bool) {
        let stops = self.stops();
        let at = self.focused.map(Stop::Field).or(self.stop);
        let at = at.and_then(|at| stops.iter().position(|stop| *stop == at));
        let last = stops.len() - 1;
        let next = match (at, back) {
            (None, false) => 0,
            (None, true) => last,
            (Some(at), false) => (at + 1) % stops.len(),
            (Some(at), true) => (at + last) % stops.len(),
        };
        let next = stops.get(next).copied().unwrap_or(Stop::Field(0));
        if next == Stop::Ready
            && let Form::Mark(pick) = &self.shown.form
        {
            // At the color of the mark, as a choice of colors is.
            let chosen = pick.ready().position(|(_, color)| color == pick.color);
            self.ready_at = chosen.unwrap_or(0);
        }
        let area = match next {
            Stop::Field(at) => self.areas.get(at),
            _ => None,
        };
        match area {
            Some(&area) => {
                self.stop = None;
                ctx.set_focus(area);
            }
            None => {
                self.stop = Some(next);
                self.ringed = true;
                ctx.request_focus();
            }
        }
    }

    /// A key on the control with the focus that is no field; whether it was the control's.
    fn stop_key(&mut self, ctx: &mut EventCtx<'_>, event: &TextEvent, key: &KeyboardEvent) -> bool {
        let Some(stop) = self.stop else {
            return false;
        };
        let space = matches!(&key.key, Key::Character(text) if text == " ");
        if space {
            let down = key.state == KeyState::Down;
            let held = std::mem::replace(&mut self.space, down.then_some(stop));
            if !down && held == Some(stop) {
                self.pressed(ctx, stop);
            }
            return true;
        }
        let along = strip::arrow(event, Axis::Horizontal);
        let updown = strip::arrow(event, Axis::Vertical);
        let input = match (stop, updown, along) {
            (Stop::Kind, Some(later), _) => Some(PickerInput::KindStep(later)),
            (Stop::Method, Some(later), _) => Some(PickerInput::MethodStep(later)),
            // At the order's ends the key is the control's and does nothing.
            (Stop::Order, Some(later), _) => self.order_step(later),
            (Stop::Switch, _, Some(later)) => {
                let model = if later { Model::Lab } else { Model::Rgb };
                (model != self.shown.model).then_some(PickerInput::Switch(model))
            }
            (Stop::Ready, updown, along) if updown.or(along).is_some() => {
                let count = self.ready_ids.len();
                let by = if updown.or(along) == Some(true) {
                    1
                } else {
                    count - 1
                };
                self.ready_at = (self.ready_at + by) % count;
                None
            }
            _ => return false,
        };
        self.ringed = true;
        if let Some(input) = input {
            ctx.submit_action::<PickerInput>(input);
        }
        true
    }

    /// A place later in the print order or earlier; none past its ends.
    fn order_step(&self, later: bool) -> Option<PickerInput> {
        let (place, count) = (self.shown.place, self.shown.count);
        match later {
            true => (place < count).then_some(PickerInput::Later),
            false => (place > 1).then_some(PickerInput::Earlier),
        }
    }

    /// Space let go on a control: as the pointer's press.
    fn pressed(&mut self, ctx: &mut EventCtx<'_>, stop: Stop) {
        let input = match stop {
            _ if self.shown.listing || self.shown.method_listing => PickerInput::CloseList,
            Stop::Field(_) | Stop::Order => return,
            Stop::Switch => PickerInput::Switch(match self.shown.model {
                Model::Rgb => Model::Lab,
                Model::Lab => Model::Rgb,
            }),
            Stop::Kind => PickerInput::KindList,
            Stop::Method => PickerInput::MethodList,
            Stop::Ready => PickerInput::Ready(self.ready_at),
            Stop::Button(at) => self.button(at),
        };
        ctx.submit_action::<PickerInput>(input);
    }

    /// What the button at `at` does.
    fn button(&self, at: usize) -> PickerInput {
        match at {
            0 => PickerInput::Reset,
            at if at == self.ok => PickerInput::Ok,
            _ => PickerInput::Cancel,
        }
    }

    /// The place of a stop that is no field, in the box, and who tells it to a screen reader.
    fn stop_place(&self, stop: Stop) -> Option<(Rect, WidgetId)> {
        let geometry = geometry(&self.shown);
        let label = |labels: &[WidgetPod<Label>], at: usize| labels.get(at).map(WidgetPod::id);
        Some(match stop {
            Stop::Field(_) => return None,
            Stop::Switch => {
                let lab = usize::from(self.shown.model == Model::Lab);
                (SWITCH, label(&self.labels, 2 + lab)?)
            }
            Stop::Kind if self.shown.form == Form::Ink => (geometry.kind, label(&self.rows, 2)?),
            Stop::Kind => (geometry.kind, self.name.id()),
            Stop::Method => (geometry.lowered(METHOD), self.method.id()),
            Stop::Order => (geometry.lowered(EARLIER.union(LATER)), self.order.id()),
            Stop::Ready => {
                let x = geometry.kind.x0 + CHOICE.width * self.ready_at as f64;
                let square = Rect::from_origin_size((x, geometry.kind.y0), CHOICE);
                (square, *self.ready_ids.get(self.ready_at)?)
            }
            Stop::Button(at) => {
                let (x0, x1) = *geometry.across.get(at)?;
                let (top, bottom) = geometry.buttons;
                (Rect::new(x0, top, x1, bottom), self.buttons.get(at)?.id())
            }
        })
    }

    fn press(&mut self, ctx: &mut EventCtx<'_>, at: Point, drag: bool) {
        let q = (at - self.origin).to_point();
        let geometry = geometry(&self.shown);
        if !drag {
            // The open list takes the press: a row picks its kind or method, elsewhere it closes.
            self.closed_list = self.shown.listing || self.shown.method_listing;
            if self.shown.method_listing {
                let list = method_list(self.shown.methods.len(), geometry.lower);
                let input = if list.contains(q) {
                    let row = ((q.y - list.y0) / LIST_ROW) as usize;
                    PickerInput::Method(self.method_first.get() + row)
                } else {
                    PickerInput::CloseList
                };
                ctx.submit_action::<PickerInput>(input);
                return;
            }
            if self.shown.listing {
                let list = geometry.list;
                let input = if list.contains(q) {
                    let row = ((q.y - list.y0) / LIST_ROW) as usize;
                    if matches!(self.shown.form, Form::Substrate(_)) {
                        let kind = SubstrateKind::ALL.get(row).copied();
                        PickerInput::SubstrateKind(kind.unwrap_or(SubstrateKind::Metallized))
                    } else {
                        let kind = self.shown.kinds.get(row).copied();
                        PickerInput::Kind(kind.unwrap_or(ShownKind::Varnish))
                    }
                } else {
                    PickerInput::CloseList
                };
                ctx.submit_action::<PickerInput>(input);
                return;
            }
            let on_kind = geometry.kinds && geometry.kind.contains(q);
            let (place, count) = (self.shown.place, self.shown.count);
            let order = geometry.order;
            let on_method = order && geometry.lowered(METHOD).contains(q);
            self.stop = if on_kind {
                Some(Stop::Kind)
            } else {
                on_method.then_some(Stop::Method)
            };
            self.ringed = false;
            let input = if on_kind {
                Some(PickerInput::KindList)
            } else if on_method {
                Some(PickerInput::MethodList)
            } else if order && geometry.lowered(EARLIER).contains(q) && place > 1 {
                Some(PickerInput::Earlier)
            } else if order && geometry.lowered(LATER).contains(q) && place < count {
                Some(PickerInput::Later)
            } else {
                None
            };
            if let Some(input) = input {
                ctx.submit_action::<PickerInput>(input);
                return;
            }
        }
        let part = match self.drag {
            Some(part) if drag => Some(part),
            _ if drag => None,
            _ if SV.contains(q) => Some(Drag::Field),
            _ if HUE.contains(q) => Some(Drag::Hue),
            _ => None,
        };
        match part {
            Some(Drag::Field) => ctx.submit_action::<PickerInput>(PickerInput::Field {
                x: q.x - SV.x0,
                y: q.y - SV.y0,
            }),
            Some(Drag::Hue) => {
                ctx.submit_action::<PickerInput>(PickerInput::Hue { y: q.y - HUE.y0 })
            }
            None if !drag && SWITCH.contains(q) => {
                let model = if q.x < SWITCH.center().x {
                    Model::Rgb
                } else {
                    Model::Lab
                };
                ctx.submit_action::<PickerInput>(PickerInput::Switch(model));
            }
            None => {}
        }
        if !drag {
            self.drag = part;
            if part.is_some() {
                ctx.capture_pointer();
            }
        }
    }
}

impl Widget for Picker {
    type Action = PickerInput;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(e) => {
                // A field's edit is applied before what the press does (the focus leaves it
                // only after this event).
                for (index, edit) in self.edits.iter_mut().enumerate() {
                    if let Some(text) = edit.take() {
                        ctx.submit_action::<PickerInput>(PickerInput::Text { index, text });
                    }
                }
                // A press on a field leaves it the focus it asked for (the last request wins,
                // and the press reaches this box after the field); anywhere else the box takes
                // the focus, so the field's edit is left.
                if !self.areas.contains(&ctx.target()) {
                    ctx.request_focus();
                }
                if e.button == Some(PointerButton::Primary) {
                    let at = ctx.local_position(e.state.position);
                    self.press(ctx, at, false);
                }
            }
            PointerEvent::Move(e) if self.drag.is_some() => {
                let at = ctx.local_position(e.current.position);
                self.press(ctx, at, true);
            }
            PointerEvent::Up(_) | PointerEvent::Cancel(_) => self.drag = None,
            _ => {}
        }
        ctx.set_handled();
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let TextEvent::Keyboard(key) = event else {
            return;
        };
        let down = key.state == KeyState::Down;
        match &key.key {
            // At the press, on a button too: its release is the application's to keep
            // ([`crate::keys::at_press`]).
            Key::Named(NamedKey::Enter) => {
                if down {
                    let input = match self.stop {
                        Some(Stop::Button(at)) => self.button(at),
                        _ => PickerInput::Ok,
                    };
                    ctx.submit_action::<PickerInput>(input);
                }
            }
            Key::Named(NamedKey::Escape) => {
                if down {
                    // The open list closes; the picker stays.
                    let input = if self.shown.listing || self.shown.method_listing {
                        PickerInput::CloseList
                    } else {
                        PickerInput::Cancel
                    };
                    ctx.submit_action::<PickerInput>(input);
                }
            }
            Key::Named(NamedKey::Tab) => {
                // An open list keeps the focus where it is.
                if down && !self.shown.listing && !self.shown.method_listing {
                    self.tab(ctx, key.modifiers.shift());
                }
            }
            _ if self.stop_key(ctx, event, key) => {}
            _ => return,
        }
        // The ring, and what a screen reader is told of.
        ctx.request_render();
        ctx.set_handled();
    }

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        source: WidgetId,
    ) {
        let input = if let Some(act) = action.downcast_ref::<FieldAct>() {
            let Some(index) = self.fields.iter().position(|field| field.id() == source) else {
                return;
            };
            match act {
                FieldAct::Focused => {
                    self.focused = Some(index);
                    self.in_percent.set(index == OPACITY);
                    self.stop = None;
                    None
                }
                FieldAct::Changed(text) => {
                    if let Some(edit) = self.edits.get_mut(index) {
                        *edit = Some(text.clone());
                    }
                    None
                }
                FieldAct::Left => {
                    if self.focused == Some(index) {
                        self.focused = None;
                    }
                    if index == OPACITY {
                        self.in_percent.set(false);
                    }
                    let edit = self.edits.get_mut(index).and_then(Option::take);
                    edit.map(|text| PickerInput::Text { index, text })
                }
                FieldAct::Entered(text) => {
                    if let Some(edit) = self.edits.get_mut(index) {
                        *edit = None;
                    }
                    Some(PickerInput::Entered {
                        index,
                        text: text.clone(),
                    })
                }
                FieldAct::Escape if self.shown.listing || self.shown.method_listing => {
                    Some(PickerInput::CloseList)
                }
                FieldAct::Escape => Some(PickerInput::Cancel),
            }
        } else if let Some(Shaded(shade, to)) = action.downcast_ref::<Shaded>() {
            Some(shade.pressed(*to, self.shown.hsv))
        } else if let Some(Placed(later)) = action.downcast_ref::<Placed>() {
            self.order_step(*later)
        } else if action.is::<SwatchPressed>() {
            let at = self.ready_ids.iter().position(|square| *square == source);
            at.map(PickerInput::Ready)
        } else if action.is::<ButtonPress>() {
            if self.closed_list {
                ctx.set_handled();
                return;
            }
            match self.buttons.iter().position(|button| button.id() == source) {
                Some(at) => Some(self.button(at)),
                None => return,
            }
        } else {
            return;
        };
        if let Some(input) = input {
            ctx.submit_action::<PickerInput>(input);
        }
        ctx.set_handled();
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.title);
        ctx.register_child(&mut self.field);
        ctx.register_child(&mut self.hue);
        for label in &mut self.labels {
            ctx.register_child(label);
        }
        for field in &mut self.fields {
            ctx.register_child(field);
        }
        for button in &mut self.buttons {
            ctx.register_child(button);
        }
        for row in &mut self.rows {
            ctx.register_child(row);
        }
        if let Some(ready) = &mut self.ready {
            ctx.register_child(ready);
        }
        if let Some(tip) = &mut self.tip {
            ctx.register_child(tip);
        }
        ctx.register_child(&mut self.name);
        for source in &mut self.sources {
            ctx.register_child(source);
        }
        ctx.register_child(&mut self.method);
        ctx.register_child(&mut self.order);
        ctx.register_child(&mut self.list);
        ctx.register_child(&mut self.methods);
    }

    /// The window's size: the root spans the window (the subwindow stack offers its size as
    /// the context).
    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match len_req {
            LenReq::FitContent(space) => space,
            _ => ctx.context_size().length(axis).unwrap_or(Length::ZERO),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        self.origin = self.place(size);
        let o = self.origin.to_vec2();
        let geometry = geometry(&self.shown);
        macro_rules! put {
            ($pod:expr, $rect:expr) => {{
                let rect: Rect = $rect;
                ctx.run_layout(&mut $pod, rect.size());
                ctx.place_child(&mut $pod, rect.origin() + o);
            }};
        }
        let title = geometry.title;
        put!(self.title, Rect { x1: title, ..TITLE });
        put!(self.field, SV);
        put!(self.hue, HUE);
        let right = geometry.size.width - MARGIN;
        let label_rects = [
            Rect::new(NEW.x0, NEW.y0 - WORD, right, NEW.y0),
            Rect::new(OLD.x0, OLD.y1, right, OLD.y1 + WORD),
        ];
        for (label, rect) in self.labels.iter_mut().zip(label_rects) {
            put!(*label, rect);
        }
        // The switch's words in the middle of their halves, both ways.
        let second = SWITCH.center().x;
        let half = Size::new(second - SWITCH.x0, SWITCH.height());
        for (label, x) in self.labels.iter_mut().skip(2).zip([SWITCH.x0, second]) {
            let word = ctx.compute_size(label, SizeDef::fit(half), half.into());
            let at = Rect::from_origin_size((x, SWITCH.y0), half).center();
            put!(*label, Rect::from_center_size(at, word));
        }
        for (letter, x) in self.labels.iter_mut().skip(4).zip(LETTERS) {
            let top = FIELD_ROW.0 + middle(look::size::FIELD, TEXT_LINE) + 1.0;
            put!(*letter, Rect::new(x, top, x + LETTER, FIELD_ROW.1));
        }
        for (field, x) in self.fields.iter_mut().zip(FIELDS) {
            let at = field_at(x);
            ctx.run_layout(field, at.size());
            ctx.place_child(field, at.origin() + o);
        }
        let entered = self.shown.entry.is_some();
        if let Some(field) = self.fields.get_mut(OPACITY) {
            ctx.set_stashed(field, !entered);
            if entered {
                put!(*field, PERCENT);
            }
        }
        let (top, bottom) = geometry.buttons;
        for (at, (button, (x0, x1))) in self.buttons.iter_mut().zip(geometry.across).enumerate() {
            let hidden = at == 0 && !geometry.kinds;
            ctx.set_stashed(button, hidden);
            if hidden {
                continue;
            }
            ctx.run_layout(button, Size::new(x1 - x0, bottom - top));
            ctx.place_child(button, Point::new(x0, top) + o);
        }
        let kind = geometry.kind;
        let name = words_of(kind);
        let named = |row: (f64, f64)| label_in(row, EDGE, VALUE.0 - GAP_SMALL);
        let row_rects = [
            label_in(KIND_ROW, EDGE, kind.x0 - GAP_SMALL),
            geometry.lowered(named(ORDER_ROW)),
            name,
            geometry.lowered(label_in(ORDER_ROW, PLACE.x0, PLACE.x1)),
            geometry.lowered(named(METHOD_ROW)),
            named(OPACITY_ROW),
            // Under the kind's name, or after the field.
            label_in(
                OPACITY_ROW,
                if entered { PERCENT.x1 + AFTER } else { name.x0 },
                name.x1,
            ),
        ];
        // The substrate's picker and a mark's: no rows of an ink's; the substrate's kind's name cut
        // with "…".
        let ink = self.shown.form == Form::Ink;
        let substrate = matches!(self.shown.form, Form::Substrate(_));
        for (at, (row, rect)) in self.rows.iter_mut().zip(row_rects).enumerate() {
            let hidden = !ink && at != 0 || at >= 5 && self.shown.opacity.is_none();
            ctx.set_stashed(row, hidden);
            if !hidden {
                put!(*row, rect);
            }
        }
        // After the "%", not after the row's name: a long name would push it over the field.
        if let Some(tip) = &mut self.tip
            && let Some(percent) = self.rows.get_mut(6)
        {
            let x = PERCENT.x1 + AFTER;
            let row = Size::new(name.x1 - x, ROW);
            let percent = ctx.compute_size(percent, SizeDef::fit(row), row.into());
            let y = OPACITY_ROW.0 + middle(ROW, tip::SIDE);
            let at = Point::new(x + percent.width + AFTER, y);
            put!(
                *tip,
                Rect::from_origin_size(at, Size::new(tip::SIDE, tip::SIDE))
            );
        }
        ctx.set_stashed(&mut self.name, !substrate);
        if substrate {
            put!(self.name, name);
        }
        ctx.set_stashed(&mut self.method, !ink);
        if ink {
            put!(self.method, geometry.lowered(words_of(METHOD)));
        }
        ctx.set_stashed(&mut self.order, !geometry.order);
        if geometry.order {
            put!(self.order, geometry.lowered(PLACE));
        }
        let source = |row: (f64, f64)| label_in(row, SOURCES.0, SOURCES.1);
        let rows = [
            Some(source(KIND_ROW)),
            Some(geometry.lowered(source(ORDER_ROW))),
            Some(geometry.lowered(source(METHOD_ROW))),
            self.shown.opacity.flatten().map(|_| source(OPACITY_ROW)),
        ];
        for (source, rect) in self.sources.iter_mut().zip(rows) {
            let rect = rect.filter(|_| ink);
            ctx.set_stashed(source, rect.is_none());
            if let Some(rect) = rect {
                put!(*source, rect);
            }
        }
        if let Some(ready) = &mut self.ready {
            let size = Size::new(CHOICE.width * self.ready_ids.len() as f64, CHOICE.height);
            put!(*ready, Rect::from_origin_size((kind.x0, kind.y0), size));
        }
        ctx.set_stashed(&mut self.list, !self.shown.listing);
        if self.shown.listing {
            put!(self.list, geometry.list);
        }
        ctx.set_stashed(&mut self.methods, !self.shown.method_listing);
        if self.shown.method_listing {
            put!(
                self.methods,
                method_list(self.shown.methods.len(), geometry.lower)
            );
        }
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let o = self.origin.to_vec2();
        let at = |rect: Rect| rect + o;
        let rgb = |[r, g, b]: [u8; 3]| Color::from_rgb8(r, g, b);
        let geometry = geometry(&self.shown);
        let frame = Rect::from_origin_size(self.origin, geometry.size);
        let frame = frame.to_rounded_rect(CORNERS_BOX);
        painter.fill(frame, BACK).draw();
        painter
            .stroke(
                (frame.rect().inset(-LINE / 2.0)).to_rounded_rect(CORNERS_BOX),
                &Stroke::new(LINE),
                HAIRLINE,
            )
            .draw();
        // The field: the hue at full saturation and value, white from the left, black from
        // below.
        let [h, s, v] = self.shown.hsv;
        let field = at(SV);
        painter.fill(field, rgb(rgb_of([h, 1.0, 1.0]))).draw();
        let white = Gradient::new_linear((field.x0, field.y0), (field.x1, field.y0))
            .with_stops([Color::WHITE, Color::WHITE.with_alpha(0.0)]);
        painter.fill(field, &white).draw();
        let black = Gradient::new_linear((field.x0, field.y0), (field.x0, field.y1))
            .with_stops([Color::TRANSPARENT, Color::BLACK]);
        painter.fill(field, &black).draw();
        let ring = Point::new(field.x0 + s * FIELD.0, field.y0 + (1.0 - v) * FIELD.1);
        painter
            .stroke(Circle::new(ring, 5.0), &Stroke::new(2.5), Color::BLACK)
            .draw();
        painter
            .stroke(Circle::new(ring, 5.0), &Stroke::new(1.5), Color::WHITE)
            .draw();
        // The strip: red at the top through yellow, green, cyan, blue, magenta to red.
        let strip = at(HUE);
        let hues = Gradient::new_linear((strip.x0, strip.y0), (strip.x0, strip.y1)).with_stops(
            [0.0, 60.0, 120.0, 180.0, 240.0, 300.0, 360.0].map(|hue| rgb(rgb_of([hue, 1.0, 1.0]))),
        );
        painter.fill(strip, &hues).draw();
        let y = strip.y0 + h / 360.0 * FIELD.1;
        let mark = Rect::new(strip.x0 - 2.0, y - 2.0, strip.x1 + 2.0, y + 2.0);
        painter.stroke(mark, &Stroke::new(1.5), Color::WHITE).draw();
        // New and current.
        painter.fill(at(NEW), rgb(self.shown.new)).draw();
        if let Some(current) = self.shown.current {
            painter.fill(at(OLD), rgb(current)).draw();
        }
        painter
            .stroke(
                at(NEW.union(OLD)).inset(-LINE / 2.0),
                &Stroke::new(LINE),
                INK,
            )
            .draw();
        // The switch: the model's half filled.
        let switch = at(SWITCH);
        let half = match self.shown.model {
            Model::Rgb => Rect::new(switch.x0, switch.y0, switch.center().x, switch.y1),
            Model::Lab => Rect::new(switch.center().x, switch.y0, switch.x1, switch.y1),
        };
        painter
            .fill(RoundedRect::from_rect(half, CORNERS), CURRENT)
            .draw();
        painter
            .stroke(
                RoundedRect::from_rect(switch.inset(-LINE / 2.0), CORNERS),
                &Stroke::new(LINE),
                HAIRLINE,
            )
            .draw();
        // A wrong field outlined red; OK drawn as the default.
        for (x, invalid) in FIELDS.into_iter().zip(self.shown.invalid) {
            if invalid {
                let rect = at(field_at(x)).inflate(STROKE, STROKE);
                painter.stroke(rect, &Stroke::new(STROKE), WRONG).draw();
            }
        }
        if self.shown.entry.as_ref().is_some_and(|entry| entry.invalid) {
            let rect = at(PERCENT).inflate(STROKE, STROKE);
            painter.stroke(rect, &Stroke::new(STROKE), WRONG).draw();
        }
        // The Kind button: a 1-px border and "▾"; the arrows, dim at the ends.
        let arrow = |rect: Rect, up: bool, half: f64| {
            let c = rect.center();
            let (tip, base) = if up {
                (-half, half * 0.6)
            } else {
                (half, -half * 0.6)
            };
            let mut path = BezPath::new();
            path.move_to((c.x - half, c.y + base));
            path.line_to((c.x + half, c.y + base));
            path.line_to((c.x, c.y + tip));
            path.close_path();
            path
        };
        if geometry.kinds {
            let kind = geometry.kind;
            painter
                .stroke(at(kind).inset(-LINE / 2.0), &Stroke::new(LINE), HAIRLINE)
                .draw();
            let caret = at(caret_of(kind));
            painter.fill(arrow(caret, false, 3.5), INK).draw();
        }
        if geometry.order {
            let method = geometry.lowered(METHOD);
            painter
                .stroke(at(method).inset(-LINE / 2.0), &Stroke::new(LINE), HAIRLINE)
                .draw();
            let caret = at(caret_of(method));
            painter.fill(arrow(caret, false, 3.5), INK).draw();
            let (place, count) = (self.shown.place, self.shown.count);
            let earlier = if place > 1 { INK } else { DISABLED };
            let later = if place < count { INK } else { DISABLED };
            painter
                .fill(arrow(at(geometry.lowered(EARLIER)), true, 4.5), earlier)
                .draw();
            painter
                .fill(arrow(at(geometry.lowered(LATER)), false, 4.5), later)
                .draw();
        }
        let [_, second, third] = geometry.across;
        let (x0, x1) = if self.ok == 1 { second } else { third };
        let (top, bottom) = geometry.buttons;
        let ok = at(Rect::new(x0, top, x1, bottom)).inflate(STROKE, STROKE);
        let ok = RoundedRect::from_rect(ok, CORNERS_BOX);
        painter.stroke(ok, &Stroke::new(STROKE), CURRENT).draw();
    }

    /// The ring of the control with the focus, over the controls.
    fn post_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let listing = self.shown.listing || self.shown.method_listing;
        let stop = self
            .stop
            .filter(|_| ctx.is_focus_target() && self.ringed && !listing);
        if let Some((place, _)) = stop.and_then(|stop| self.stop_place(stop)) {
            ring::draw(painter, place + self.origin.to_vec2());
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Dialog
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        node.set_label(self.title_text.clone());
        if let Some((_, id)) = self.stop.and_then(|stop| self.stop_place(stop)) {
            node.set_active_descendant(id.into());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.push(self.title.id());
        ids.push(self.field.id());
        ids.push(self.hue.id());
        ids.extend(self.labels.iter().map(WidgetPod::id));
        ids.extend(self.fields.iter().map(WidgetPod::id));
        ids.extend(self.buttons.iter().map(WidgetPod::id));
        ids.extend(self.rows.iter().map(WidgetPod::id));
        ids.extend(self.ready.iter().map(WidgetPod::id));
        ids.extend(self.tip.iter().map(WidgetPod::id));
        ids.push(self.name.id());
        ids.extend(self.sources.iter().map(WidgetPod::id));
        ids.push(self.method.id());
        ids.push(self.order.id());
        // Last: the open lists lie over the switch and the fields.
        ids.push(self.list.id());
        ids.push(self.methods.id());
        ids
    }

    fn as_subwindow(&mut self) -> Option<&mut dyn Subwindow> {
        Some(self)
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Picker", id = id.trace())
    }
}

impl Subwindow for Picker {
    /// Nothing: the root spans the window, so every pointer event reaches it as a widget.
    fn capture_pointer_event(
        &mut self,
        _ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        _event: &PointerEvent,
    ) {
    }
}
