//! A line of a tool's settings: a label, with a note its mark
//! after it, a number field near the right edge, at least as wide as the numbers of its
//! kind need and as wide as its own where the line has the room,
//! and its unit. The field edits as the toolbar's zoom field does: a click into it selects its
//! text; Enter says the typed text, and so does the focus leaving (Tab, a click elsewhere) where a
//! text was typed since it came, unless the window hid or disabled the field;
//! the frame runs either as Enter's. A chord taken from the field takes the typed text first
//! ([`Amount::take`]); Escape alone drops it. Each shows the value in effect again; Enter and Escape
//! give the focus up. In a second form, the number of a row,
//! the field comes first, its words are whatever was typed, and its unit is cut with "…" where the
//! row has no room. A field of a form ([`Typed`], `Content::Field`) looks and edits the same way, and
//! one of several lines (`Content::Lines`) as the description in Report a Problem.

use std::cell::Cell;

use crate::look;
use crate::look::size::{self, FIELD_PAD, by_text};
use masonry::TextAlign;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ActionCtx, ChildrenIds, ErasedAction, EventCtx, LayoutCtx, MeasureCtx, NewWidget,
    PaintCtx, PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, Update,
    UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length, SizeDef};
use masonry::properties::LineBreaking;
use masonry::properties::Padding;
use masonry::widgets::{InsertNewline, TextAction};
use tracing::{Span, trace_span};

use super::elided::{Elided, TextCtx, high, widest};
use super::scroll::Scroll;
use super::text_edit::{self, TextBox, TextEdit, in_view};
use super::tip::{self, Tip};

thread_local! {
    /// The sign between a number's whole part and its fraction, of each thread's own.
    static DECIMAL: Cell<char> = const { Cell::new('.') };
}

/// Sets the decimal sign of the numbers written from now on, that of the interface's language.
pub fn set_decimal(sign: char) {
    DECIMAL.set(sign);
}

/// `text`, one number, with the decimal sign in place of its point.
fn with_decimal(text: &str) -> String {
    text.replace('.', DECIMAL.get().encode_utf8(&mut [0; 4]))
}

/// The line's height.
const HEIGHT: f64 = size::FIELD;
/// Between the label and the field, the field and its unit.
const BEFORE: f64 = size::GAP;
const AFTER: f64 = 6.0;
/// The field's paddings and borders beside its text.
const AROUND: f64 = 2.0 * (FIELD_PAD.1 + size::LINE.get());
/// The least field of a row's number.
const COUNT: f64 = AROUND + by_text(30.0);
/// Between a label and the field under it.
const UNDER: f64 = size::GAP_SMALL;
/// The lines a field of several shows of an empty text, and the most of a long one.
const LINES: [usize; 2] = [3, 8];
/// Between the label and the note's mark.
const TIP: f64 = 6.0;

/// A typed number: spaces, digits, with at most `decimals` more after a `.` or a `,`, spaces;
/// either side of the point may be empty, not both: `.4` and `,4` are 0.4, `4.` is 4.
/// `None` for anything else.
pub fn number(text: &str, decimals: u8) -> Option<f64> {
    let text = text.trim();
    let (whole, fraction) = match text.split_once(['.', ',']) {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (text, None),
    };
    let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    let empty = whole.is_empty() && fraction.is_none_or(str::is_empty);
    if empty
        || !digits(whole)
        || fraction.is_some_and(|part| !digits(part) || part.len() > usize::from(decimals))
    {
        return None;
    }
    let number: f64 = match fraction {
        Some(fraction) => format!("{whole}.{fraction}"),
        None => whole.to_string(),
    }
    .parse()
    .ok()?;
    number.is_finite().then_some(number)
}

/// A typed number with a sign or without: a "-" or "−" before a [`number`], spaces around; "-0"
/// is 0.
pub fn signed(text: &str, decimals: u8) -> Option<f64> {
    match text.trim().strip_prefix(['-', '−']) {
        Some(rest) => number(rest, decimals).map(|number| 0.0 - number),
        None => number(text, decimals),
    }
}

/// The field's least width for numbers of `decimals`: of two, "10.00"; of more, "0.3937".
fn field(decimals: u8) -> f64 {
    match decimals {
        0 | 1 => AROUND + by_text(30.0),
        2 => AROUND + by_text(40.0),
        _ => AROUND + by_text(48.0),
    }
}

/// A value as its field shows it: at most one digit after a point, a whole one without it; of two
/// `decimals` or more all of them, for there the zeros say how fine it is. With the decimal
/// sign of the interface's language, a negative one with "−", never "−0"; [`signed`] reads it back.
pub fn shown(value: f64, decimals: u8) -> String {
    let text = format!("{value:.*}", usize::from(decimals));
    let text = if decimals < 2 && text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    let text = match text.strip_prefix('-') {
        Some(zero) if zero.bytes().all(|b| matches!(b, b'0' | b'.')) => zero.to_string(),
        Some(rest) => format!("−{rest}"),
        None => text.to_string(),
    };
    with_decimal(&text)
}

/// The greatest number a range's field is made wide for: past it a range has no end in practice,
/// and a longer number widens its field by itself.
const LONGEST: f64 = 9_999_999.0;

/// Texts as wide as the widest number of a `range` with all its `decimals`: each end with every
/// digit in the place of its own, for a "1" may be narrower than an "8".
fn longest(range: [f64; 2], decimals: u8) -> Vec<String> {
    let ends = range.map(|end| {
        let end = end.clamp(-LONGEST, LONGEST);
        let text = format!("{end:.*}", usize::from(decimals)).replace('-', "−");
        with_decimal(&text)
    });
    let digits = |digit: char| {
        ends.each_ref()
            .map(|end| end.replace(DIGITS, &digit.to_string()))
    };
    DIGITS.into_iter().flat_map(digits).collect()
}

const DIGITS: [char; 10] = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'];

/// What the field says to the frame.
#[derive(Clone, Debug, PartialEq)]
pub enum AmountAct {
    /// The field took the focus.
    Focused,
    /// The focus left it: with the text typed since it took the focus, which the frame takes as
    /// Enter's; `None` where nothing was typed, the text is the value in effect, Escape or Enter
    /// ended the edit, or the window hid or disabled the field.
    Left(Option<String>),
    /// Enter with the typed text.
    Entered(String),
}

/// Whether `event` is a press of the left button, or of none named, as a touch.
fn presses(event: &PointerEvent) -> bool {
    matches!(event, PointerEvent::Down(e) if matches!(e.button, None | Some(PointerButton::Primary)))
}

/// A text area's action in a field that edits as [`Amount`] does: the edit kept; Enter said with
/// its text and the focus given up; Escape the edit dropped and the focus given up.
fn text_action(edit: &mut Option<String>, ctx: &mut ActionCtx<'_>, action: &ErasedAction) {
    let Some(action) = action.downcast_ref::<TextAction>() else {
        return;
    };
    match action {
        TextAction::Changed(text) => *edit = Some(text.clone()),
        TextAction::Entered(text) => {
            *edit = None;
            ctx.submit_action::<AmountAct>(AmountAct::Entered(text.clone()));
            ctx.resign_focus();
        }
        // The text area's Escape (its third action, named in Masonry's spelling).
        _ => {
            *edit = None;
            ctx.resign_focus();
        }
    }
    ctx.set_handled();
}

/// The focus coming to the field's text area `area` or leaving it: taken, the edit starts anew and
/// the text is selected, but one of `many` lines, where a click goes to a place in it; lost, the value in effect `given` is shown again and the edit, if any, said.
/// Either way the edit is forgotten: the area's text set back sends no change, so an edit kept
/// would be said again by a Tab only passing through.
fn focus_moved(
    (edit, given, known, many): (&mut Option<String>, &str, Option<&str>, bool),
    area: WidgetId,
    ctx: &mut UpdateCtx<'_>,
    event: &Update,
) {
    match event {
        Update::ChildFocusChanged(true) => {
            *edit = None;
            if !many {
                ctx.mutate_later(area, |mut area| {
                    text_edit::select_all(area.downcast());
                });
            }
            ctx.submit_action::<AmountAct>(AmountAct::Focused);
        }
        Update::ChildFocusChanged(false) => {
            // A field the window hides or disables takes nothing: the user did not leave it.
            let ended = ctx.is_stashed() || ctx.is_disabled();
            let left = taken(edit, known, many).filter(|_| !ended);
            let given = given.to_string();
            ctx.mutate_later(area, move |mut area| {
                TextEdit::reset_text(&mut area.downcast::<TextEdit>(), &given);
            });
            ctx.submit_action::<AmountAct>(AmountAct::Left(left));
        }
        _ => {}
    }
}

/// The edit, forgotten, unless it is the text `known`, the value in effect: the blanks at the ends of a text of
/// `many` lines count.
fn taken(edit: &mut Option<String>, known: Option<&str>, many: bool) -> Option<String> {
    let text = |text: &String| {
        let text = if many { text } else { text.trim() };
        known != Some(text)
    };
    edit.take().filter(text)
}

pub struct Amount {
    /// None in a row's number: its name is for a screen reader alone.
    /// The label, or a checkbox of that label.
    label: Option<WidgetPod<dyn Widget>>,
    tip: Option<WidgetPod<Tip>>,
    input: WidgetPod<TextBox>,
    /// The input's text area.
    area: WidgetId,
    unit: WidgetPod<dyn Widget>,
    /// The unit is cut where the line is narrow: a row's number's.
    cut: bool,
    /// Its label, a checkbox's, goes on in more lines where the line is narrow: no widget of the
    /// toolkit's cuts it.
    wraps: bool,
    /// The value in effect, as shown, and the least width of its field.
    given: String,
    field: f64,
    /// The texts the least width is to hold too, until measured ([`Amount::within`]).
    longest: Vec<String>,
    /// The width of the field that holds the value in effect, once measured.
    wants: Option<f64>,
    name: String,
    /// The text typed since the field took the focus.
    edit: Option<String>,
    /// A text typed that is the value in effect is said too ([`Amount::echoing`]).
    echoes: bool,
}

/// A field named `name` with `given` in it at its `side`, and its text area.
fn input(name: &str, given: &str, side: TextAlign) -> (NewWidget<TextBox>, WidgetId) {
    let area = NewWidget::new(
        TextEdit::new(given)
            .named(name)
            .with_word_wrap(false)
            .with_text_alignment(side),
    );
    let id = area.id();
    let input = TextBox::new(area).padded(Padding {
        // The top as the zoom field's; this input is not cut, so the bottom may stay even.
        top: FIELD_PAD.0.px(),
        bottom: FIELD_PAD.0.px(),
        left: FIELD_PAD.1.px(),
        right: FIELD_PAD.1.px(),
    });
    (input, id)
}

impl Amount {
    /// The line `name`, the mark `tip` after it, its field showing `value`, `unit` after it. Not
    /// `enabled`, all is in the secondary color, and the field takes no click and no key.
    pub fn new(
        name: String,
        tip: Option<Tip>,
        (value, decimals): (f64, u8),
        unit: String,
        enabled: bool,
    ) -> Amount {
        Amount::showing(name, tip, (shown(value, decimals), decimals), unit, enabled)
    }

    /// The same showing `given`, which may be no number: a text typed by half that the program keeps.
    ///
    pub fn showing(
        name: String,
        tip: Option<Tip>,
        (given, decimals): (String, u8),
        unit: String,
        enabled: bool,
    ) -> Amount {
        let (input, area) = input(&name, &given, TextAlign::End);
        let label = Elided::told(name.clone());
        let label = NewWidget::new(if enabled {
            label
        } else {
            label.color(look::color::SECONDARY)
        });
        let unit = NewWidget::new(look::label(unit)).disabled(!enabled);
        Amount {
            label: Some(label.erased().to_pod()),
            tip: tip.map(|tip| NewWidget::new(tip).to_pod()),
            input: input.disabled(!enabled).to_pod(),
            area,
            unit: unit.erased().to_pod(),
            cut: false,
            wraps: false,
            given,
            field: field(decimals),
            longest: Vec::new(),
            wants: None,
            name,
            edit: None,
            echoes: false,
        }
    }

    /// The same that says a text typed also where it is the one the field shows: that may be one refused
    /// before, and is refused again.
    pub fn echoing(mut self) -> Amount {
        self.echoes = true;
        self
    }

    /// The same of a field that takes the numbers of `range` alone: where they may be negative, never
    /// narrower than the longest of them.
    pub fn within(mut self, range: [f64; 2], decimals: u8) -> Amount {
        if range[0] < 0.0 {
            self.longest = longest(range, decimals);
        }
        self
    }

    /// The same with its name not shown, still its name for a screen reader: the short form of a
    /// bar's `last`.
    pub fn bare(mut self) -> Amount {
        self.label = None;
        self
    }

    /// A row's number: the field `name` showing `given`, `unit` after it.
    pub fn count(name: String, given: String, unit: String) -> Amount {
        let (input, area) = input(&name, &given, TextAlign::End);
        Amount {
            label: None,
            tip: None,
            input: input.to_pod(),
            area,
            unit: NewWidget::new(Elided::new(unit)).erased().to_pod(),
            cut: true,
            wraps: false,
            given,
            field: COUNT,
            longest: Vec::new(),
            wants: None,
            name,
            edit: None,
            echoes: false,
        }
    }

    /// The label made a checkbox of it, `on` or not, `enabled` or not whatever the field is;
    ///
    /// the checkbox's id, for what a click runs.
    pub fn checked(mut self, on: bool, enabled: bool) -> (Amount, WidgetId) {
        let label = look::wrapping(self.name.clone());
        let label = NewWidget::new(label).with_props(LineBreaking::WordWrap);
        let check = look::checkbox(on, label, enabled);
        let id = check.id();
        self.label = Some(check.erased().to_pod());
        self.wraps = true;
        (self, id)
    }

    /// The note's mark.
    pub fn tip(&self) -> Option<WidgetId> {
        self.tip.as_ref().map(WidgetPod::id)
    }

    /// The room the note's mark takes after the label.
    fn tip_room(&self) -> f64 {
        self.tip.as_ref().map_or(0.0, |_| TIP + tip::SIDE)
    }

    /// The least width of the field, with the longest number of its range in it.
    fn least(&mut self, ctx: &mut impl TextCtx) -> f64 {
        for text in std::mem::take(&mut self.longest) {
            self.field = self.field.max(holds(ctx, &text));
        }
        self.field
    }

    /// The width of the field that holds the value in effect, never under the least one.
    fn wanted(&mut self, ctx: &mut impl TextCtx) -> f64 {
        let least = self.least(ctx);
        let given = &self.given;
        *(self.wants).get_or_insert_with(|| holds(ctx, given).max(least))
    }

    /// The text area.
    pub fn area(&self) -> WidgetId {
        self.area
    }

    /// A text is being typed in the field ([`Typed::typing`]).
    pub fn typing(&self) -> bool {
        self.edit.is_some()
    }

    /// The edit, for a chord taken from the field: the typed text unless it is the
    /// value in effect, which is shown again.
    pub fn take(this: &mut WidgetMut<'_, Self>) -> Option<String> {
        let widget = &mut *this.widget;
        let known = (!widget.echoes).then_some(widget.given.as_str());
        let edit = taken(&mut widget.edit, known, false);
        Self::restore(this);
        edit
    }

    /// Replaces the value in effect, as shown, and shows it, the field as wide as it needs; a text
    /// being typed stays, as in [`Typed::set_given`].
    pub fn set_given(this: &mut WidgetMut<'_, Self>, given: &str) {
        this.widget.given = given.to_string();
        this.widget.wants = None;
        this.ctx.request_layout();
        if !this.widget.typing() {
            Self::restore(this);
        }
    }

    /// Shows the value in effect again: an edit is dropped.
    pub(crate) fn restore(this: &mut WidgetMut<'_, Self>) {
        this.widget.edit = None;
        let given = this.widget.given.clone();
        let mut input = this.ctx.get_mut(&mut this.widget.input);
        let mut area = TextBox::text_mut(&mut input);
        TextEdit::reset_text(&mut area, &given);
    }
}

/// The width of a field that holds `text`.
fn holds(ctx: &mut impl TextCtx, text: &str) -> f64 {
    (widest(ctx, [text]) + AROUND).ceil()
}

/// Of an amount with its label on `$width`, its unit `$unit` wide: the field's width, the label's room,
/// and whether the field stands under the label: where that wraps and does not fit whole beside it.
macro_rules! split {
    ($amount:expr, $ctx:expr, $width:expr, $unit:expr) => {{
        let typed = $amount.edit.as_ref().map_or(0.0, |edit| holds($ctx, edit));
        let (wanted, least) = ($amount.wanted($ctx).max(typed), $amount.least($ctx));
        let (axis, none) = (Axis::Horizontal, LayoutSize::NONE);
        let cut = $amount.label.as_mut().map_or(0.0, |name| {
            let auto = match $amount.wraps {
                true => LenDef::MaxContent,
                false => LenDef::MinContent,
            };
            $ctx.compute_length(name, auto, none, axis, None).get()
        });
        let left = ($width - $unit).max(0.0) - AFTER - BEFORE - $amount.tip_room();
        let wide = wanted.min(left - cut).max(least);
        let room = (left - wide).max(0.0);
        if $amount.wraps && room + 0.01 < cut {
            let field = wanted.min($width - $unit - AFTER).max(least);
            (field, ($width - $amount.tip_room()).max(0.0), true)
        } else {
            (wide, room, false)
        }
    }};
}

impl Widget for Amount {
    type Action = AmountAct;

    /// A press in the field ends there, in a disabled one too: a row it stands in would run its command
    /// by it. One on the label or the unit is the row's.
    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if presses(event) && [self.input.id(), self.area].contains(&ctx.target()) {
            ctx.set_handled();
        }
    }

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        _source: WidgetId,
    ) {
        text_action(&mut self.edit, ctx, action);
    }

    // However the focus left, Enter and Escape too: a typed text never stays where it is not the
    // value in effect.
    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        let known = (!self.echoes).then_some(self.given.as_str());
        let edit = (&mut self.edit, self.given.as_str(), known, false);
        focus_moved(edit, self.area, ctx, event);
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        if let Some(label) = &mut self.label {
            ctx.register_child(label);
        }
        if let Some(tip) = &mut self.tip {
            ctx.register_child(tip);
        }
        ctx.register_child(&mut self.input);
        ctx.register_child(&mut self.unit);
    }

    /// All the width there is: the field stands by the right edge, or the row gives it the rest. The
    /// most is of the value in effect, not of what is typed: by it a tool's bar picks the item's
    /// form and a pair its lines, and a change of either under the typing would take the field away.
    /// The least is of the least field: a long number widens no list the line stands in.
    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        if axis == Axis::Vertical {
            let Some(width) = cross_length.filter(|_| self.wraps) else {
                return HEIGHT.px();
            };
            let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
            let unit = ctx.compute_length(&mut self.unit, whole, none, Axis::Horizontal, None);
            let (_, room, under) = split!(self, ctx, width.get(), unit.get());
            let label = self.label.as_mut().map_or(0.0, |label| {
                let own = Some(room.px());
                ctx.compute_length(label, whole, none, axis, own).get()
            });
            return match under {
                true => label + UNDER + HEIGHT,
                false => HEIGHT.max(label),
            }
            .px();
        }
        if let LenReq::FitContent(space) = len_req {
            return space;
        }
        let auto: LenDef = len_req.into();
        let label = self.label.as_mut().map_or(0.0, |label| {
            let width = ctx.compute_length(label, auto, LayoutSize::NONE, axis, None);
            width.get() + BEFORE
        });
        let unit = ctx.compute_length(
            &mut self.unit,
            LenDef::MaxContent,
            LayoutSize::NONE,
            axis,
            None,
        );
        if self.wraps && len_req == LenReq::MinContent {
            // The field under the label.
            let field = self.least(ctx) + AFTER + unit.get();
            return field.max(label - BEFORE + self.tip_room()).px();
        }
        let field = match len_req {
            LenReq::MinContent => self.least(ctx),
            _ => self.wanted(ctx),
        };
        (label + self.tip_room() + field + AFTER + unit.get()).px()
    }

    /// The field holds the wider of the value in effect and the text typed, in what the line leaves
    /// beside the least of the rest, and is never under its least width.
    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let typed = self.edit.as_ref().map_or(0.0, |edit| holds(ctx, edit));
        let (wanted, least) = (self.wanted(ctx).max(typed), self.least(ctx));
        let (axis, none) = (Axis::Horizontal, LayoutSize::NONE);
        let tip = self.tip_room();
        if self.label.is_none() {
            let unit = if self.cut {
                LenDef::MinContent
            } else {
                LenDef::MaxContent
            };
            let unit = ctx.compute_length(&mut self.unit, unit, none, axis, None);
            let most = size.width - AFTER - unit.get() - tip;
            let field = wanted.min(most).max(least);
            let middle = |height: f64| ((size.height - height) / 2.0).max(0.0);
            ctx.run_layout(&mut self.input, Size::new(field, HEIGHT));
            ctx.place_child(&mut self.input, Point::new(0.0, middle(HEIGHT)));
            let at = field + AFTER;
            let room = Size::new((size.width - at - tip).max(0.0), size.height);
            let unit = ctx.compute_size(&mut self.unit, SizeDef::fit(room), room.into());
            ctx.run_layout(&mut self.unit, unit);
            ctx.place_child(&mut self.unit, Point::new(at, middle(unit.height)));
            if let Some(pod) = &mut self.tip {
                ctx.run_layout(pod, Size::new(tip::SIDE, tip::SIDE));
                ctx.place_child(pod, Point::new(at + unit.width + TIP, middle(tip::SIDE)));
            }
            return;
        }
        let unit = ctx.compute_size(&mut self.unit, SizeDef::fit(size), size.into());
        ctx.run_layout(&mut self.unit, unit);
        let (wide, room, under) = split!(self, ctx, size.width, unit.width);
        // Each of the two stands at the middle of its own line, or both at that of one.
        let lines = match under {
            true => [
                (0.0, size.height - UNDER - HEIGHT),
                (size.height - HEIGHT, HEIGHT),
            ],
            false => [(0.0, size.height); 2],
        };
        let [named, valued] =
            lines.map(|(top, high)| move |own: f64| top + ((high - own) / 2.0).max(0.0));
        let at = (size.width - unit.width).max(0.0);
        ctx.place_child(&mut self.unit, Point::new(at, valued(unit.height)));
        let field = (at - AFTER - wide).max(0.0);
        ctx.run_layout(&mut self.input, Size::new(wide, HEIGHT));
        ctx.place_child(&mut self.input, Point::new(field, valued(HEIGHT)));
        let Some(name) = &mut self.label else {
            return;
        };
        let room = Size::new(room, size.height);
        let label = ctx.compute_size(name, SizeDef::fit(room), room.into());
        ctx.run_layout(name, label);
        ctx.place_child(name, Point::new(0.0, named(label.height)));
        if let Some(pod) = &mut self.tip {
            ctx.run_layout(pod, Size::new(tip::SIDE, tip::SIDE));
            ctx.place_child(pod, Point::new(label.width + TIP, named(tip::SIDE)));
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    /// The text in it has its name, for the focus stands there.
    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.extend(self.label.as_ref().map(WidgetPod::id));
        ids.extend(self.tip());
        ids.extend([self.input.id(), self.unit.id()]);
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Amount", id = id.trace())
    }
}

/// A field of a form: framed and edited as an [`Amount`]'s is, at the left of
/// its place, as wide as its text, no narrower than [`COUNT`] and no wider than the place;
/// and the value in effect. One of several lines is the scrolled text of
/// Report a Problem, as wide as its place and as high as its text within [`LINES`].
pub struct Typed {
    /// The [`TextBox`], of several lines in a [`Scroll`].
    input: WidgetPod<dyn Widget>,
    many: bool,
    /// The input's text area.
    area: WidgetId,
    given: String,
    edit: Option<String>,
    /// The text a command has just taken from the field with the focus, until it is given or something else
    /// happens to the field: the caret and the scroll go back to where they stood in it.
    took: Option<Took>,
}

/// What [`Typed::take`] took, and where the scroll of many lines stood; the text area knows the caret's place.
struct Took {
    text: String,
    offset: f64,
}

impl Typed {
    /// A field named `name` showing `given`.
    pub fn new(name: &str, given: String) -> Typed {
        let (input, area) = input(name, &given, TextAlign::Start);
        Typed {
            input: input.erased().to_pod(),
            many: false,
            area,
            given,
            edit: None,
            took: None,
        }
    }

    /// The same of a text of several lines.
    pub fn lines(name: &str, given: String) -> Typed {
        let area = TextEdit::new(&given)
            .named(name)
            .with_insert_newline(InsertNewline::OnEnter)
            .said_by_chord();
        let area = NewWidget::new(area);
        let id = area.id();
        let input = Scroll::new(TextBox::new(area).boxed()).of_field();
        Typed {
            input: NewWidget::new(input).erased().to_pod(),
            many: true,
            area: id,
            given,
            edit: None,
            took: None,
        }
    }

    /// The text area.
    pub fn area(&self) -> WidgetId {
        self.area
    }

    /// Where the scroll of many lines stands, which goes on to `to`, if anywhere, at the next layout.
    fn scrolled(this: &mut WidgetMut<'_, Self>, to: Option<f64>) -> f64 {
        if !this.widget.many {
            return 0.0;
        }
        let mut input = this.ctx.get_mut(&mut this.widget.input);
        let mut lines = input.downcast::<Scroll<TextBox>>();
        let offset = lines.widget.offset();
        if let Some(to) = to {
            Scroll::moves(&mut lines, to - offset);
        }
        offset
    }

    /// Shows `text`, no edit of the person's.
    fn show(this: &mut WidgetMut<'_, Self>, text: &str) {
        let text = text.to_string();
        this.ctx.mutate_later(this.widget.area, move |mut area| {
            TextEdit::reset_text(&mut area.downcast(), &text);
        });
    }

    /// A text is being typed: changed since the focus came, and neither entered nor dropped.
    pub fn typing(&self) -> bool {
        self.edit.is_some()
    }

    /// Replaces the given text and shows it; a text being typed stays, and the given one shows when
    /// its edit ends. The one it has already changes nothing: the caret stays where the person put it
    /// while something beside the field changes. So it does in the text [`Typed::take`] took, once the
    /// command has given it.
    pub fn set_given(this: &mut WidgetMut<'_, Self>, given: &str) {
        if this.widget.given == given {
            return;
        }
        this.widget.given = given.to_string();
        if this.widget.typing() {
            return;
        }
        let many = this.widget.many;
        let took = this.widget.took.take().filter(|took| match many {
            true => took.text == given,
            false => took.text.trim() == given,
        });
        let Some(took) = took else {
            return Self::show(this, given);
        };
        Self::scrolled(this, Some(took.offset));
        let blanks = match many {
            true => 0,
            false => took.text.len() - took.text.trim_start().len(),
        };
        let text = given.to_string();
        this.ctx.mutate_later(this.widget.area, move |mut area| {
            TextEdit::put_back(&mut area.downcast(), &text, blanks);
        });
    }

    /// The edit, as [`Amount::take`]: the typed text unless it is the given one, which is shown
    /// again until the command gives the other.
    pub fn take(this: &mut WidgetMut<'_, Self>) -> Option<String> {
        let edit = taken(
            &mut this.widget.edit,
            Some(&this.widget.given),
            this.widget.many,
        );
        let given = this.widget.given.clone();
        let Some(text) = edit.clone() else {
            Self::show(this, &given);
            return edit;
        };
        let offset = Self::scrolled(this, None);
        this.widget.took = Some(Took { text, offset });
        this.ctx.mutate_later(this.widget.area, move |mut area| {
            TextEdit::give_up(&mut area.downcast(), &given);
        });
        edit
    }
}

/// The width of the box of a [`Typed`] with its text on one line, never under the least one.
macro_rules! whole {
    ($typed:expr, $ctx:expr) => {{
        let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
        let whole = $ctx.compute_length(&mut $typed.input, whole, none, Axis::Horizontal, None);
        whole.get().ceil().max(COUNT)
    }};
}

impl Widget for Typed {
    type Action = AmountAct;

    /// As an [`Amount`]'s: one beside the box, which may be narrower than its place, is the row's.
    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if presses(event) && ctx.target() != ctx.widget_id() {
            ctx.set_handled();
        }
    }

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        _source: WidgetId,
    ) {
        if !in_view(ctx, action) {
            self.took = None;
            text_action(&mut self.edit, ctx, action);
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if matches!(event, Update::ChildFocusChanged(_)) {
            self.took = None;
        }
        focus_moved(
            (&mut self.edit, &self.given, Some(&self.given), self.many),
            self.area,
            ctx,
            event,
        );
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.input);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Vertical, _) if self.many => {
                let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
                let own = ctx.compute_length(&mut self.input, whole, none, axis, cross_length);
                let around = 2.0 * (text_edit::AROUND.0 + look::size::LINE.get());
                let [least, most] = LINES.map(|lines| high(ctx, lines) + around);
                own.get().clamp(least, most).px()
            }
            (Axis::Vertical, _) => HEIGHT.px(),
            // A long value widens no list the field stands in.
            (Axis::Horizontal, LenReq::MinContent) => COUNT.px(),
            (Axis::Horizontal, LenReq::MaxContent) => whole!(self, ctx).px(),
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let wide = match self.many {
            true => size.width,
            false => whole!(self, ctx).min(size.width),
        };
        ctx.run_layout(&mut self.input, Size::new(wide, size.height));
        ctx.place_child(&mut self.input, Point::ORIGIN);
        ctx.derive_baselines(&self.input);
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
        trace_span!("Typed", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::properties;
    use masonry::core::{NewWidget, WidgetId};
    use masonry_testing::TestHarness;

    use super::{AFTER, Amount, TIP, number, set_decimal, shown, signed, tip};

    /// a point or a comma with digits on one side alone reads as a number,
    /// the digits after it counted as before; a point alone, nothing, a sign or two points do not.
    #[test]
    fn a_number_without_its_zero() {
        for (text, decimals, read) in [
            (".4", 1, 0.4),
            (",4", 2, 0.4),
            (" .5 ", 1, 0.5),
            (" .5 ", 2, 0.5),
            ("4.", 0, 4.0),
            ("4,", 2, 4.0),
        ] {
            assert_eq!(number(text, decimals), Some(read), "{text:?} at {decimals}");
        }
        for (text, decimals) in [
            (".", 2),
            (",", 2),
            ("", 2),
            ("-,4", 2),
            (".4", 0),
            ("4..5", 2),
        ] {
            assert_eq!(number(text, decimals), None, "{text:?} at {decimals}");
        }
    }

    /// a number as its field shows it reads back to itself with both decimal signs, a negative one
    /// with "−", and one that rounds to 0 with no sign.
    #[test]
    fn a_negative_number_shown_reads_back() {
        for sign in [',', '.'] {
            set_decimal(sign);
            for (value, decimals) in [
                (-180.0, 0),
                (-45.5, 1),
                (-45.0, 2),
                (-0.25, 2),
                (-0.0, 0),
                (0.0, 2),
                (12.5, 1),
            ] {
                let text = shown(value, decimals);
                assert_eq!(signed(&text, decimals), Some(value), "{text}, {sign}");
                assert_eq!(text.starts_with('−'), value < 0.0, "{text}");
            }
            for decimals in 0..3 {
                let text = shown(-0.001, decimals);
                assert_eq!(text, shown(0.0, decimals), "{sign}");
            }
        }
        for text in ["-0", "−0"] {
            let zero = signed(text, 0).expect("a number");
            assert!(zero == 0.0 && zero.is_sign_positive(), "{text}");
        }
        for text in ["--4", "4-", "-", "+4"] {
            assert_eq!(signed(text, 0), None, "{text}");
        }
    }

    /// a field without its label has its note's mark after the unit, within the line, at a
    /// width with room for its number and at the least one.
    #[test]
    fn a_bare_field_places_its_tip() {
        // The width of the field, of the unit, and of the line.
        let laid = |width: f64| -> [f64; 2] {
            let note = tip::Tip::new("Note".to_string(), "What it is.".to_string());
            let unit = "mm".to_string();
            let amount = Amount::new("Size".into(), Some(note), (1_234_567.5, 1), unit, true);
            let amount = NewWidget::new(amount.bare());
            let size = (width.ceil() as u32, 40);
            let harness = TestHarness::create_with_size(properties(), amount, size);
            let amount = harness.root_widget();
            let rect = |id: WidgetId| harness.get_widget_with_id(id).ctx().bounding_box();
            let of = [
                amount.input.id(),
                amount.unit.id(),
                amount.tip().expect("a tip"),
            ];
            let [input, unit, mark] = of.map(rect);
            assert!(input.x1 <= unit.x0, "{input} {unit} in {width}");
            assert!(unit.x1 <= mark.x0, "{unit} {mark} in {width}");
            assert!(mark.x1 <= width.ceil(), "{mark} in {width}");
            assert_eq!(mark.size(), (tip::SIDE, tip::SIDE).into());
            [input.width(), unit.width()]
        };
        let [wide, unit] = laid(300.0);
        let least = super::field(1);
        assert!(wide > least, "{wide}");
        let [narrow, _] = laid(least + AFTER + unit + TIP + tip::SIDE);
        assert_eq!(narrow, least);
    }
}
