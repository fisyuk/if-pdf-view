//! A field with a list, a combo box. The zoom field of the toolbar
//! is one: a text input that
//! shows the window's zoom text and a chevron that opens the list of zoom levels. Enter applies a
//! typed value, and so does the focus leaving where a text was typed since it came; a chord taken
//! from the field applies it first (`ComboBox::take`); Escape, the chevron and the window hiding
//! the field drop it. Each shows the given text again. A click into
//! the field selects its text. The list is a subwindow under the field, drawn as the bar's
//! dropdowns are; it opens with the mark on the checked row and, while it is open, the field
//! holds the focus and takes every key for it. It closes on a pick, Escape, a press outside it, the window losing the
//! focus and a change of the zoom the field shows.
//!
//! The same field serves a tool in its options bar ([`ComboBox::entry`], `Content::Entry`): wider,
//! with a list of its own or with none and then no chevron, its name in gray while it is empty.
//! A tool's list may end in places: a click on
//! one, Left and Right run it and the list stays open, taking its new rows in place
//! ([`ComboBox::set_rows`]); Up and Down pass the places by, and its box is as wide as the widest
//! row of every place. Every list's widget lies over the whole window, which it learns at layout:
//! its box stands whole 4 inside the window's edges, moved left as far as needed, over the field
//! where there is more room than under it, and one that fits neither way scrolls by the wheel.
//! With no text to type it is a choice of one ([`ComboBox::pick`], `Content::Pick`): a click anywhere on
//! it opens the list, Tab comes to it, and Space, Enter, Down or Up opens the list.
//! The focus then stays after a pick and Escape, and Escape on the closed choice gives it up. A list
//! opened by the pointer leaves the keys with the document however it ends, as every button of a
//! panel does. A choice of the Settings window ([`ComboBox::setting`]) keeps the focus always.
//! Split only its chevron does,
//! and a click on its face is said to the frame.
//!
//! The toolbar's page field is one with no list, as wide as the
//! digits of the document's page count ask ([`ComboBox::set_digits`]).
//!
//! Every field with a list opens it by Alt+Down too ([`opens_list`]), and by a screen reader, which
//! hears whether it is open. A field typed into never gets that
//! key: its text area moves the caret by it, so the window takes it first and gives it to the field
//! as a screen reader's [`Action::Expand`]. Opened by anything but the pointer, the list waits until
//! its field is scrolled into view, for nothing moves an open one.
//!

use crate::given::Given;
use crate::look::size::{self, CORNERS, FIELD_PAD, ICON, STROKE, by_text, middle};
use crate::press;
use masonry::TextAlign;
use masonry::accesskit::{Action, Node, Role};
use masonry::core::keyboard::Code;
use masonry::core::{
    AccessCtx, AccessEvent, ActionCtx, ChildrenIds, ErasedAction, EventCtx, KeyboardEvent,
    LayoutCtx, MeasureCtx, Modifiers, MutateCtx, NewWidget, PaintCtx, PointerButton,
    PointerButtonEvent, PointerEvent, PointerScrollEvent, PropertiesMut, PropertiesRef,
    RegisterCtx, Subwindow, SubwindowType, TextEvent, Update, UpdateCtx, Widget, WidgetId,
    WidgetMut, WidgetPod,
};
use masonry::dpi::{LogicalPosition, PhysicalPosition};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Point, Rect, RoundedRect, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::properties::Padding;
use masonry::widgets::TextAction;
use tracing::{Span, trace_span};

use super::amount;
use super::elided::{Elided, TextCtx, widest};
use super::icon::{HOVER, INK, TILE, path_of};
use super::menu_bar::{Column, Row, next};
use super::ring;
use super::text_edit::{self, TextBox, TextEdit};
use super::tip::{self, Side};

/// The zoom field's width, a tool's field's, and the height of both.
pub(crate) const WIDTH: f64 = FIELD_PAD.1 + 2.0 * size::LINE.get() + by_text(52.0) + CHEVRON;
pub(crate) const ENTRY: f64 = BEFORE + by_text(76.0) + CHEVRON;
/// Of a field with a list, beside its text and the chevron.
const BEFORE: f64 = FIELD_PAD.1 + 2.0 * size::LINE.get();
/// A choice's least, wider where one of its values asks for more: a box's name in
/// either language and the chevron.
const PICK: f64 = ROOM + by_text(116.0) + CHEVRON;
/// The width a choice or a wide field gives way to in a narrow panel: a few letters and the chevron.
const LEAST: f64 = ROOM + by_text(28.0) + CHEVRON;
/// A choice's least of the Settings window: "Unlimited" in Russian whole.
const SETTING: f64 = ROOM + by_text(140.0) + CHEVRON;
pub const HEIGHT: f64 = size::FIELD;
/// The room before a choice's words, and before a split one's.
const ROOM: f64 = size::GAP;
const FACE: f64 = 5.0;
/// The top of a split choice's words: the zoom field's, whose text stands so far under its border.
const LINE: f64 = FIELD_PAD.0 + size::LINE.get();
/// The chevron's room at the field's right.
const CHEVRON: f64 = ICON + size::GAP_SMALL;
/// The page field beside its digits: the room at each side, the borders, the caret; the least digits.
const BESIDE: f64 = 2.0 * (FIELD_PAD.1 + size::LINE.get()) + CARET;
const CARET: f64 = 2.0;
const DIGITS: usize = 2;
const CHEVRON_ICON: &str = "M8 10L12 14L16 10";

/// A part of an open list a click runs, by its number: a row as shown, or a place.
#[cfg(any(test, feature = "testing"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Listed {
    Row(usize),
    Place(usize),
}

/// What the field says to the frame.
#[derive(Clone, Debug, PartialEq)]
pub enum ComboAct {
    /// The field took the focus; a choice, by a key or a screen reader.
    Focused,
    /// The focus left it: with the text typed since it took the focus, which the frame takes as
    /// Enter's; `None` where nothing was typed, the text is the given one, Escape or Enter ended
    /// the edit, the chevron took the focus, or the window hid or disabled the field.
    Left(Option<String>),
    /// Enter with the typed text.
    Entered(String),
    Escape,
    /// A row of the list was picked: what it was made with.
    List(Given),
    /// The face of a split choice was pressed and released over it.
    Pressed,
}

/// A typed zoom as a percentage: spaces, a positive number with at most two decimals
/// ([`amount::number`]), an optional `%`, spaces; `None` for anything else.
pub fn parse(text: &str) -> Option<f64> {
    let text = text.trim();
    let text = text.strip_suffix('%').unwrap_or(text);
    amount::number(text, 2).filter(|number| *number > 0.0)
}

/// Whose the text input is: the field's of [`ComboBox::new`] (the zoom field is one), a tool's, the
/// page field's.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    Zoom,
    Tool,
    Page,
}

/// What a split choice has over a plain one: the words its face may show, whose widest makes its
/// width, so that nothing beside it moves when they change, and where the shown one stands: at the
/// arrow, the room left of it; its tooltip, and what that stands clear
/// of, in the field's coordinates.
struct Split {
    faces: Vec<String>,
    before: f64,
    tip: String,
    group: Rect,
}

/// The places that end a tool's list: the name of each,
/// what a click on it runs, its rows; the chosen one.
#[derive(Clone, Debug, PartialEq)]
pub struct Tabs {
    pub names: Vec<String>,
    pub runs: Vec<Given>,
    pub rows: Vec<Vec<Row>>,
    pub chosen: usize,
}

/// Whether a press is of the key that opens a field's list, Alt+Down: the toolkits' and the systems'
/// usual one ([W3C, ARIA Authoring Practices, Combobox](https://www.w3.org/WAI/ARIA/apg/patterns/combobox/)).
fn opens_list(key: &KeyboardEvent) -> bool {
    let held = key.modifiers;
    press::place(key) == Some(Code::ArrowDown) && held.alt() && press::plain(held - Modifiers::ALT)
}

/// The least room before a list's lower edge and the window's, and its right edge and the window's.
const MARGIN: f64 = size::GAP_SMALL;
/// A wheel's line in a list: three rows.
const WHEEL: f64 = 3.0 * size::ROW;

/// The field: its text input, the chevron, the given text and the list's rows.
pub struct ComboBox {
    /// None for a choice, whose `words` say what is chosen.
    input: Option<WidgetPod<TextBox>>,
    words: Option<WidgetPod<Elided>>,
    split: Option<Split>,
    /// The input's text area.
    area: Option<WidgetId>,
    /// None for a field with no list.
    chevron: Option<WidgetPod<Chevron>>,
    /// The width it stands in: a choice's is its place's where that is less than what it wants.
    width: f64,
    /// A note's field: the width it wants, which it stands in where its room holds that.
    full: Option<f64>,
    /// Takes the whole width of its place.
    filling: bool,
    /// Wants the width of the text it shows too: a name is read whole.
    reads: bool,
    /// A choice as wide as its widest value whatever that is.
    tight: bool,
    /// A choice's: the width its widest value asks for, measured once for a list.
    wants: Option<f64>,
    /// The page field's: the digits its width is measured by.
    digits: Option<usize>,
    given: String,
    rows: Vec<Row>,
    tabs: Option<Tabs>,
    name: String,
    /// What a screen reader says of a setting's choice after its name.
    described: Option<String>,
    /// The room above and below the box: the field stands in the toolbar's height.
    top: f64,
    /// The open list and its mark, which the keys move here and the pointer there.
    list: Option<WidgetId>,
    hot: Option<usize>,
    /// The nodes of the open list's rows, by the row, for the marked one is a screen reader's focus.
    options: Vec<Option<WidgetId>>,
    /// The focus: the text area's (an edit), the field's own (the open list has the keys).
    child: bool,
    own: bool,
    editing: bool,
    /// The text typed since the text area took the focus.
    edit: Option<String>,
    /// A choice that takes the focus and the keys while its list is closed too.
    keyed: bool,
    /// A choice of the Settings window, which keeps the focus always.
    setting: bool,
    /// The pointer opened the list: the focus is the choice's for that list alone.
    pointed: bool,
    /// The list opens once the field is in view.
    opening: bool,
}

impl ComboBox {
    /// A field named `name` whose chevron is named `list` (for the zoom field, "Zoom" and "Zoom
    /// Levels"), its box `top` below the widget's top and as far above its bottom.
    pub fn new(name: &str, list: &str, top: f64) -> Self {
        Self::make(name, Some(list), top, Of::Zoom, String::new(), Vec::new())
    }

    /// The page field named `name`, on the zoom field's line, its number in the middle of it.
    pub fn page(name: &str, top: f64) -> Self {
        ComboBox {
            digits: Some(DIGITS),
            ..Self::make(name, None, top, Of::Page, String::new(), Vec::new())
        }
    }

    /// A tool's field named `name`, said in gray while it is empty, showing `given`, with the list
    /// named `list` of `rows`; with no rows, no chevron.
    pub fn entry(name: &str, list: &str, given: String, rows: Vec<Row>) -> Self {
        let list = (!rows.is_empty()).then_some(list);
        Self::make(name, list, 0.0, Of::Tool, given, rows)
    }

    /// The field `width` wide, for a tool's bar: a note's and the field of degrees.
    pub fn wide(mut self, width: f64) -> Self {
        self.width = width;
        self
    }

    /// The field as wide as the place it stands in.
    pub fn filling(mut self) -> Self {
        self.filling = true;
        self
    }

    /// A field that is its own width where its room holds that, and as wide as its room where it
    /// does not: a note's in a narrow side panel.
    pub fn yielding(mut self) -> Self {
        self.full = Some(self.width);
        self
    }

    /// A yielding field that wants room for the whole text it shows, and its own width at the least.
    ///
    pub fn reading(mut self) -> Self {
        self.reads = true;
        self.yielding()
    }

    /// A choice as wide as its widest value asks, under [`PICK`] too: one that stands beside others.
    pub fn tight(mut self) -> Self {
        self.tight = true;
        self
    }

    /// A choice named `name` showing `given`, the one chosen of the list's `rows`.
    pub fn pick(name: &str, given: String, rows: Vec<Row>) -> Self {
        ComboBox {
            keyed: true,
            ..Self::chosen(name, name, given, rows)
        }
    }

    /// The choice of the Settings window: wider, and keeping the focus always.
    pub fn setting(mut self) -> Self {
        self.setting = true;
        self.width = SETTING;
        self
    }

    pub fn described(mut self, said: Option<String>) -> Self {
        self.described = said;
        self
    }

    /// A choice named `name` whose face, the `shown` of `faces`, is a button of its own, and whose
    /// chevron, named `list`, opens the `rows`. The tooltip `tip` stands under the `group`, in the
    /// field's coordinates.
    pub fn split(
        [name, list, tip]: [&str; 3],
        faces: &[String],
        shown: usize,
        rows: Vec<Row>,
        group: Rect,
    ) -> Self {
        let given = faces.get(shown).cloned().unwrap_or_default();
        let chevron = Chevron {
            name: list.to_string(),
            // The one widget under the pointer is asked for the tooltip and is hovered: the field.
            over: false,
        };
        ComboBox {
            chevron: Some(NewWidget::new(chevron).to_pod()),
            split: Some(Split {
                faces: faces.to_vec(),
                before: FACE,
                tip: tip.to_string(),
                group,
            }),
            ..Self::chosen(name, list, given, rows)
        }
    }

    /// The width of a choice that holds whichever of its rows is chosen: that of the widest, never
    /// under [`PICK`] or [`SETTING`], but for a [`ComboBox::tight`] one; none for another field, a split
    /// choice's its faces'.
    fn wanted(&mut self, ctx: &mut impl TextCtx) -> Option<f64> {
        if self.words.is_none() || self.split.is_some() {
            return None;
        }
        if self.wants.is_none() {
            let titles = (self.rows.iter()).filter_map(|row| match row {
                Row::Run { title, .. } | Row::Gray { title, .. } => Some(title),
                _ => None,
            });
            let widest = widest(ctx, titles);
            self.wants = Some((ROOM + widest + CHEVRON).ceil().max(self.least_wide()));
        }
        self.wants
    }

    /// The least width of a choice.
    fn least_wide(&self) -> f64 {
        match (self.setting, self.tight) {
            (true, _) => SETTING,
            (false, true) => 0.0,
            (false, false) => PICK,
        }
    }

    /// The width a field that gives way wants ([`ComboBox::yielding`], [`ComboBox::reading`]).
    fn whole(&self, ctx: &mut impl TextCtx) -> Option<f64> {
        let own = self.full?;
        if !self.reads {
            return Some(own);
        }
        let text = widest(ctx, [&self.given]);
        Some(own.max((BEFORE + text + CARET + CHEVRON).ceil()))
    }

    fn chosen(name: &str, list: &str, given: String, rows: Vec<Row>) -> Self {
        let words = NewWidget::new(Elided::new(given.clone())).to_pod();
        ComboBox {
            input: None,
            words: Some(words),
            area: None,
            width: PICK,
            ..Self::make(name, Some(list), 0.0, Of::Tool, given, rows)
        }
    }

    fn make(
        name: &str,
        list: Option<&str>,
        top: f64,
        of: Of,
        given: String,
        rows: Vec<Row>,
    ) -> Self {
        // What is typed may be longer than the field: one line, moved in it to its caret.
        let area = TextEdit::new(&given).named(name).with_word_wrap(false);
        let area = if of == Of::Page {
            area.with_text_alignment(TextAlign::Center)
        } else {
            area
        };
        let area = NewWidget::new(area);
        let id = area.id();
        let input = TextBox::new(area).with_clip(true);
        // The zoom field and the page field are never empty, so they say nothing in gray.
        let input = if of == Of::Tool {
            input.with_placeholder(name)
        } else {
            input
        };
        let input = input.padded(Padding {
            // The text's baseline as the status line's, the caret inside the border.
            top: FIELD_PAD.0.px(),
            // The input is cut at this inside, so it reaches the border: a line is higher than
            // what an even padding leaves, and the tails of letters, with a gray name's
            // own cut, would lose their last rows.
            bottom: 0.0.px(),
            left: FIELD_PAD.1.px(),
            right: list.map_or(FIELD_PAD.1, |_| CHEVRON).px(),
        });
        ComboBox {
            input: Some(input.to_pod()),
            words: None,
            split: None,
            area: Some(id),
            chevron: list.map(|list| {
                let name = list.to_string();
                NewWidget::new(Chevron { name, over: true }).to_pod()
            }),
            width: if of == Of::Tool { ENTRY } else { WIDTH },
            full: None,
            filling: false,
            reads: false,
            tight: false,
            wants: None,
            digits: None,
            given,
            rows,
            tabs: None,
            name: name.to_string(),
            described: None,
            top,
            list: None,
            hot: None,
            options: Vec::new(),
            child: false,
            own: false,
            editing: false,
            edit: None,
            keyed: false,
            setting: false,
            pointed: false,
            opening: false,
        }
    }

    /// The text area, for the tests' clicks.
    #[cfg(any(test, feature = "testing"))]
    #[allow(clippy::expect_used)]
    pub fn area(&self) -> WidgetId {
        self.area.expect("a text area")
    }

    /// The edit, for a chord taken from the field: the typed text unless it is the
    /// given one, which is shown again.
    pub fn take(this: &mut WidgetMut<'_, Self>) -> Option<String> {
        let edit = this.widget.edit.take();
        let edit = edit.filter(|text| text.trim() != this.widget.given);
        Self::restore(this);
        edit
    }

    /// The text area; none for a choice.
    pub fn text_area(&self) -> Option<WidgetId> {
        self.area
    }

    /// A text is being typed: changed since the focus came, and neither entered nor dropped.
    pub fn typing(&self) -> bool {
        self.edit.is_some()
    }

    /// A choice that keeps the focus it has: not for the list the pointer opened alone.
    pub fn keeps(&self) -> bool {
        self.keyed && (self.setting || !self.pointed)
    }

    /// What the first row of a choice that runs something gives back.
    pub fn first(&self) -> Option<&Given> {
        self.rows.iter().find_map(|row| match row {
            Row::Run { run, .. } => Some(run),
            _ => None,
        })
    }

    /// The parts of its list, open or not, each with what a click on it runs, for the bench.
    #[cfg(any(test, feature = "testing"))]
    pub fn listed(&self) -> Vec<(Listed, Given)> {
        let rows = self.shown().into_iter().enumerate();
        let rows = rows.filter_map(|(at, row)| match row {
            Row::Run { run, .. } => Some((Listed::Row(at), run)),
            _ => None,
        });
        let places = self.tabs.iter().flat_map(|tabs| tabs.runs.iter().cloned());
        let places = places.enumerate().map(|(at, run)| (Listed::Place(at), run));
        rows.chain(places).collect()
    }

    /// Where the arrow that opens the list is pressed, in shares of the field's sides; none for a
    /// field with no list.
    #[cfg(any(test, feature = "testing"))]
    pub fn arrow(&self) -> Option<[f64; 2]> {
        let middle = 1.0 - CHEVRON / 2.0 / self.width;
        self.chevron.as_ref().map(|_| [middle, 0.5])
    }

    /// The open list.
    pub fn list(&self) -> Option<WidgetId> {
        self.list
    }

    /// Replaces the given text and shows it; an edit is dropped.
    pub fn set_text(this: &mut WidgetMut<'_, Self>, text: &str) {
        this.widget.given = text.to_string();
        Self::restore(this);
    }

    /// Replaces the given text and shows it, as [`ComboBox::set_text`] does; but a text being
    /// typed stays, and the given one shows when its edit ends.
    pub fn set_given(this: &mut WidgetMut<'_, Self>, given: &str) {
        this.widget.given = given.to_string();
        if !this.widget.typing() {
            Self::restore(this);
        }
    }

    /// The page field as wide as the digits of `pages` ask.
    pub fn set_digits(this: &mut WidgetMut<'_, Self>, pages: usize) {
        let digits = Some(pages.to_string().len().max(DIGITS));
        if this.widget.digits != digits {
            this.widget.digits = digits;
            this.ctx.request_layout();
        }
    }

    /// A choice brought to its words and its list's rows in place: where it has them
    /// already an open list stays.
    pub fn show_chosen(this: &mut WidgetMut<'_, Self>, given: String, rows: Vec<Row>) {
        if this.widget.given != given || this.widget.rows != rows {
            Self::set_chosen(this, given, rows);
        }
    }

    /// A choice's words and its list's rows set in place: an open list closes, the focus
    /// stays.
    pub fn set_chosen(this: &mut WidgetMut<'_, Self>, given: String, rows: Vec<Row>) {
        if let Some(words) = &mut this.widget.words {
            Elided::set_text(&mut this.ctx.get_mut(words), given.clone());
        }
        this.widget.given = given;
        this.ctx.request_accessibility_update();
        Self::set_list(this, rows);
    }

    /// The field's and its chevron's accessible names set again.
    ///
    pub fn set_names(this: &mut WidgetMut<'_, Self>, name: &str, list: &str) {
        if this.widget.name != name {
            this.widget.name = name.to_string();
            this.ctx.request_accessibility_update();
            if let Some(input) = &mut this.widget.input {
                let mut input = this.ctx.get_mut(input);
                TextEdit::set_name(&mut TextBox::text_mut(&mut input), name);
            }
        }
        let Some(chevron) = &mut this.widget.chevron else {
            return;
        };
        let mut chevron = this.ctx.get_mut(chevron);
        if chevron.widget.name != list {
            chevron.widget.name = list.to_string();
            chevron.ctx.request_accessibility_update();
        }
    }

    /// The places that end the list.
    pub fn with_tabs(mut self, tabs: Option<Tabs>) -> Self {
        self.tabs = tabs;
        self
    }

    /// The list's rows as shown: the field's own, then a line, the places and the chosen one's.
    fn shown(&self) -> Vec<Row> {
        let mut rows = self.rows.clone();
        if let Some(tabs) = &self.tabs {
            rows.push(Row::Separator);
            let (names, chosen) = (tabs.names.clone(), tabs.chosen);
            rows.push(Row::Places { names, chosen });
            rows.extend(tabs.rows.get(tabs.chosen).into_iter().flatten().cloned());
        }
        rows
    }

    /// The widths of the titles and of the notes of every place's rows, so that the box does not
    /// change from one place to another.
    fn least(&self, ctx: &mut impl TextCtx) -> [f64; 2] {
        let Some(tabs) = &self.tabs else {
            return [0.0; 2];
        };
        let rows = || {
            tabs.rows.iter().flatten().filter_map(|row| match row {
                Row::Run { title, chord, .. } => Some((title, chord)),
                _ => None,
            })
        };
        [
            widest(ctx, rows().map(|(title, _)| title)),
            widest(ctx, rows().map(|(_, chord)| chord)),
        ]
    }

    /// A tool's list made anew where its rows or places changed: one
    /// with places stays open, the mark on the row in effect or on none; another closes.
    pub fn set_rows(this: &mut WidgetMut<'_, Self>, rows: Vec<Row>, tabs: Option<Tabs>) {
        this.widget.rows = rows;
        this.widget.tabs = tabs;
        let open = this.widget.list.filter(|_| this.widget.tabs.is_some());
        let Some(list) = open else {
            Self::close_list(this);
            return;
        };
        let shown = this.widget.shown();
        let hot = checked(&shown);
        this.widget.hot = hot;
        let mut column = Column::list(&shown, hot);
        column.least = this.widget.least(&mut this.ctx);
        this.widget.options = options(&column);
        this.ctx.request_accessibility_update();
        this.ctx.mutate_later(list, move |mut list| {
            ComboList::set_column(&mut list.downcast::<ComboList>(), column);
        });
    }

    /// Replaces the list's rows; an open list closes, its marks stale.
    pub fn set_list(this: &mut WidgetMut<'_, Self>, rows: Vec<Row>) {
        this.widget.rows = rows;
        if this.widget.wants.take().is_some() {
            this.ctx.request_layout();
        }
        Self::close_list(this);
    }

    /// Shows the given text again: an edit is dropped.
    pub(crate) fn restore(this: &mut WidgetMut<'_, Self>) {
        this.widget.edit = None;
        let given = this.widget.given.clone();
        let Some(input) = &mut this.widget.input else {
            return;
        };
        let mut input = this.ctx.get_mut(input);
        let mut area = TextBox::text_mut(&mut input);
        TextEdit::reset_text(&mut area, &given);
    }

    fn close_list(this: &mut WidgetMut<'_, Self>) {
        this.widget.list = None;
        this.ctx.request_accessibility_update();
        if let Some(id) = this.ctx.get_attached_subwindow::<ComboList>() {
            this.ctx.remove_subwindow(id);
        }
    }

    /// A row of the list picked: what it was made with goes out and the list closes.
    fn picked(this: &mut WidgetMut<'_, Self>, run: Given) {
        this.ctx.submit_action::<ComboAct>(ComboAct::List(run));
        Self::close_list(this);
    }

    /// A place of the list clicked: what it was made with goes out and the list stays.
    fn tab(this: &mut WidgetMut<'_, Self>, place: usize) {
        let run = this
            .widget
            .tabs
            .as_ref()
            .and_then(|tabs| tabs.runs.get(place));
        if let Some(run) = run.cloned() {
            this.ctx.submit_action::<ComboAct>(ComboAct::List(run));
        }
    }

    /// The pointer marked a row of the list.
    fn hover(this: &mut WidgetMut<'_, Self>, row: usize) {
        this.widget.hot = Some(row);
        this.ctx.request_accessibility_update();
    }

    /// The given text shown again once the event's passes run.
    fn show_given(&self, ctx: &mut impl Later) {
        let (Some(area), given) = (self.area, self.given.clone()) else {
            return;
        };
        ctx.later(area, move |mut area| {
            TextEdit::reset_text(&mut area.downcast::<TextEdit>(), &given);
        });
    }

    /// Where the part a press on which opens the list begins: the chevron, or all of a choice that is
    /// not split.
    fn opens(&self) -> f64 {
        if self.input.is_some() || self.split.is_some() {
            self.width - CHEVRON
        } else {
            0.0
        }
    }

    /// The list opened under the field with the mark on the checked row where it is closed, or closed
    /// where it is open: by its arrow, `pointed`, its key and a screen reader.
    fn toggle_list(&mut self, ctx: &mut EventCtx<'_>, pointed: bool) {
        let open = ctx.get_attached_subwindow::<ComboList>().is_none();
        self.set_open(ctx, open, pointed);
    }

    /// The list open or closed, as [`ComboBox::toggle_list`]; nothing where it is so already, or
    /// where the field has none. The pointer is over the field it opens; anything else may open one
    /// out of view, whose list is made once it is scrolled there ([`Update::RequestPanToChild`]).
    fn set_open(&mut self, ctx: &mut EventCtx<'_>, open: bool, pointed: bool) {
        let shown = ctx.get_attached_subwindow::<ComboList>();
        if open == shown.is_some() || self.chevron.is_none() {
            return;
        }
        ctx.request_accessibility_update();
        if let Some(id) = shown {
            ctx.remove_subwindow(id);
            self.list = None;
            if self.keyed && !self.keeps() {
                ctx.resign_focus();
            }
            return;
        }
        self.pointed = pointed;
        if pointed {
            self.open_list(ctx);
        } else {
            self.opening = true;
            ctx.request_scroll_to_this();
        }
        // The field holds the focus for its list: a new subwindow's widget cannot take it in
        // the pass that adds it. The edit, if any, ends (`focus_moved`).
        self.own = true;
        ctx.request_focus();
    }

    /// The list made under the field where it stands now.
    fn open_list(&mut self, ctx: &mut impl ListCtx) {
        let shown = self.shown();
        let hot = checked(&shown);
        let corner = ctx.window_point(Point::new(self.opens(), self.top));
        let chevron = Rect::from_origin_size(corner, Size::new(self.width - self.opens(), HEIGHT));
        let anchor = ctx.window_point(Point::new(0.0, self.top + HEIGHT));
        let mut column = Column::list(&shown, hot);
        column.least = self.least(ctx);
        self.options = options(&column);
        let list = NewWidget::new(ComboList {
            field: ctx.field(),
            name: self.name.clone(),
            chevron,
            column,
            anchor,
            reveal: true,
            keeps: self.keeps(),
        });
        let id = list.id();
        self.list = Some(id);
        self.hot = hot;
        ctx.attach(list);
    }

    /// The list closed from a key, the focus given up but by a choice that keeps it.
    fn close_from_key(&mut self, ctx: &mut EventCtx<'_>) {
        if let Some(id) = ctx.get_attached_subwindow::<ComboList>() {
            ctx.remove_subwindow(id);
        }
        self.list = None;
        ctx.request_accessibility_update();
        if !self.keeps() {
            ctx.resign_focus();
        }
    }

    /// Says `Focused` when the text area took the focus and `Left` when it lost it, with the edit
    /// but where the chevron took the focus (its list is the other way to set the value, and a
    /// command run from the text would close it) or the window hid or disabled the field. Either
    /// way the edit is forgotten: the given text set back sends no change.
    fn focus_moved(&mut self, ctx: &mut UpdateCtx<'_>) {
        let editing = self.child && !self.own;
        if editing == self.editing {
            return;
        }
        self.editing = editing;
        let edit = self.edit.take();
        if editing {
            if let Some(area) = self.area {
                ctx.mutate_later(area, |mut area| {
                    text_edit::select_all(area.downcast());
                });
            }
            ctx.submit_action::<ComboAct>(ComboAct::Focused);
        } else {
            let ended = self.own || ctx.is_stashed() || ctx.is_disabled();
            let left = edit.filter(|text| !ended && text.trim() != self.given);
            // The given text shown before the command goes out, as at Enter.
            self.show_given(ctx);
            ctx.submit_action::<ComboAct>(ComboAct::Left(left));
        }
    }
}

/// `mutate_later` of the contexts the field shows its given text from.
trait Later {
    fn later(&mut self, id: WidgetId, f: impl FnOnce(WidgetMut<'_, dyn Widget>) + Send + 'static);
}

impl Later for ActionCtx<'_> {
    fn later(&mut self, id: WidgetId, f: impl FnOnce(WidgetMut<'_, dyn Widget>) + Send + 'static) {
        self.mutate_later(id, f);
    }
}

impl Later for UpdateCtx<'_> {
    fn later(&mut self, id: WidgetId, f: impl FnOnce(WidgetMut<'_, dyn Widget>) + Send + 'static) {
        self.mutate_later(id, f);
    }
}

impl Widget for ComboBox {
    type Action = ComboAct;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let (PointerEvent::Down(press) | PointerEvent::Up(press)) = event else {
            return;
        };
        if press.button != Some(PointerButton::Primary) {
            return;
        }
        // The menu of the toolbar, which alone has a split one.
        let down = matches!(event, PointerEvent::Down(_));
        if self.split.is_some() && down && press::right_press(press) {
            return;
        }
        let opens = ctx.local_position(press.state.position).x >= self.opens();
        if down {
            if opens && self.chevron.is_some() {
                self.toggle_list(ctx, true);
                ctx.set_handled();
            } else if self.split.is_some() {
                ctx.capture_pointer();
                ctx.set_handled();
            } else if self.input.is_some() && ctx.target() != ctx.widget_id() {
                // The text's alone, not of a row the field stands in.
                ctx.set_handled();
            }
        } else if self.split.is_some() && ctx.is_active() {
            if ctx.is_hovered() && !opens {
                ctx.submit_action::<ComboAct>(ComboAct::Pressed);
            }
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
        if let Some(action) = action.downcast_ref::<TextAction>() {
            match action {
                TextAction::Changed(text) => self.edit = Some(text.clone()),
                TextAction::Entered(text) => {
                    self.edit = None;
                    // The given text shown before the command goes out: typed text never stays
                    // where the zoom text does not change.
                    self.show_given(ctx);
                    ctx.submit_action::<ComboAct>(ComboAct::Entered(text.clone()));
                    ctx.resign_focus();
                }
                // The text area's Escape (its third action, named in Masonry's spelling).
                _ => {
                    self.edit = None;
                    self.show_given(ctx);
                    ctx.submit_action::<ComboAct>(ComboAct::Escape);
                    ctx.resign_focus();
                }
            }
            ctx.set_handled();
        }
    }

    /// While the list is open the field has the focus and takes every key: Up and Down move
    /// the list's mark, Enter picks, Escape closes; others reach nothing.
    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let Some(list) = self.list else {
            if self.keeps()
                && ctx.is_focus_target()
                && let TextEvent::Keyboard(key) = event
                && !key.repeat
                && let Some(place) = press::place(key)
            {
                let plain = press::plain(key.modifiers);
                let opens = [Code::Space, Code::Enter, Code::ArrowDown, Code::ArrowUp];
                if opens_list(key) || plain && opens.contains(&place) {
                    self.toggle_list(ctx, false);
                    ctx.set_handled();
                } else if plain && place == Code::Escape && !self.setting {
                    ctx.resign_focus();
                    ctx.set_handled();
                }
            }
            return;
        };
        if !ctx.is_focus_target() {
            return;
        }
        match event {
            TextEvent::Keyboard(key) => {
                if let Some(place) = press::place(key) {
                    match place {
                        // Left and Right go to the next place; the list stays.
                        Code::ArrowLeft | Code::ArrowRight if press::plain(key.modifiers) => {
                            if let Some(tabs) = &self.tabs {
                                let count = tabs.runs.len();
                                let by = if place == Code::ArrowRight {
                                    1
                                } else {
                                    // An extension's tabs without places: nothing runs.
                                    count.saturating_sub(1)
                                };
                                let place = (tabs.chosen + by) % count.max(1);
                                if let Some(run) = tabs.runs.get(place) {
                                    ctx.submit_action::<ComboAct>(ComboAct::List(run.clone()));
                                }
                            }
                        }
                        Code::ArrowUp | Code::ArrowDown => {
                            let by = if place == Code::ArrowDown { 1 } else { -1 };
                            if let Some(row) = next(&self.shown(), self.hot, by) {
                                self.hot = Some(row);
                                ctx.request_accessibility_update();
                                ctx.mutate_later(list, move |mut list| {
                                    ComboList::set_hot(&mut list.downcast::<ComboList>(), row);
                                });
                            }
                        }
                        Code::Enter => {
                            // A pick gives the focus up, as a pick by the pointer does.
                            let row = self.hot.and_then(|row| self.shown().get(row).cloned());
                            if let Some(Row::Run { run, .. }) = row {
                                ctx.submit_action::<ComboAct>(ComboAct::List(run));
                                self.close_from_key(ctx);
                            }
                        }
                        Code::Escape => self.close_from_key(ctx),
                        _ => {}
                    }
                }
                ctx.set_handled();
            }
            TextEvent::WindowFocusChange(false) => self.close_from_key(ctx),
            _ => {}
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::ChildFocusChanged(child) => {
                self.child = *child;
                if !self.keyed {
                    self.focus_moved(ctx);
                }
            }
            Update::FocusChanged(own) => {
                self.own = *own;
                if !self.keyed {
                    self.focus_moved(ctx);
                } else {
                    ctx.request_paint_only();
                    if *own && self.list.is_none() {
                        self.pointed = false;
                    }
                    if *own && self.keeps() && !self.pointed {
                        ctx.submit_action::<ComboAct>(ComboAct::Focused);
                    }
                }
            }
            // The scroll asked for is made as the event's passes go on: the list after it.
            Update::RequestPanToChild(_) if std::mem::take(&mut self.opening) => {
                ctx.mutate_self_later(|mut field| {
                    let mut field = field.downcast::<ComboBox>();
                    if field.widget.list.is_none() {
                        field.widget.open_list(&mut field.ctx);
                        field.ctx.request_accessibility_update();
                    }
                });
            }
            // Masonry removes an attached subwindow with its owner, not when the owner is
            // stashed: hiding the toolbar closes the list here.
            Update::StashedChanged(true) => {
                if let Some(id) = ctx.get_attached_subwindow::<ComboList>() {
                    ctx.remove_subwindow(id);
                }
                self.list = None;
                ctx.request_accessibility_update();
            }
            Update::HoveredChanged(_) if self.split.is_some() => ctx.request_paint_only(),
            Update::TooltipRequested(_) => {
                // Over the open list there is none: it would lie on the first rows.
                if let Some(split) = self.split.as_ref().filter(|_| self.list.is_none()) {
                    tip::show_beside(ctx, &split.tip, Side::Under, split.group);
                }
            }
            _ => {}
        }
    }

    fn accepts_focus(&self) -> bool {
        self.keyed
    }

    /// A screen reader opens and closes the list, and presses the field as the pointer presses its
    /// arrow; a split choice's press is its face's, another command.
    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        match event.action {
            Action::Expand => self.set_open(ctx, true, false),
            Action::Collapse => self.set_open(ctx, false, false),
            Action::Click if self.split.is_none() => self.toggle_list(ctx, false),
            _ => {}
        }
    }

    fn accepts_tooltips(&self) -> bool {
        self.split.is_some()
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        if let Some(input) = &mut self.input {
            ctx.register_child(input);
        }
        if let Some(words) = &mut self.words {
            ctx.register_child(words);
        }
        if let Some(chevron) = &mut self.chevron {
            ctx.register_child(chevron);
        }
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        if axis == Axis::Horizontal
            && let Some(wanted) = self.wanted(ctx)
        {
            // A long value, the name of an ink or of a curve, widens no column it stands in.
            return match len_req {
                LenReq::FitContent(space) => wanted.min(space.get()),
                LenReq::MinContent => LEAST.min(wanted),
                LenReq::MaxContent => wanted,
            }
            .px();
        }
        if axis == Axis::Horizontal
            && let Some(full) = self.whole(ctx)
        {
            return match len_req {
                LenReq::FitContent(space) => full.min(space.get()),
                LenReq::MinContent => full.min(LEAST),
                LenReq::MaxContent => full,
            }
            .px();
        }
        if let Some(split) = &mut self.split {
            let all = widest(ctx, &split.faces).ceil();
            split.before = FACE + all - widest(ctx, [&self.given]).ceil();
            self.width = FACE + all + CHEVRON;
        }
        if let Some(digits) = self.digits {
            // The widest digit: a system's font may have a narrow 1.
            let texts = ('0'..='9').map(|digit| digit.to_string().repeat(digits));
            self.width = widest(ctx, texts).ceil() + BESIDE;
        }
        match axis {
            Axis::Horizontal => self.width.px(),
            Axis::Vertical => (HEIGHT + 2.0 * self.top).px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        if let Some(wanted) = self.wanted(ctx) {
            self.width = wanted.min(size.width);
        }
        if let Some(full) = self.whole(ctx) {
            self.width = full.min(size.width);
        }
        if self.filling {
            self.width = size.width;
        }
        if let Some(input) = &mut self.input {
            ctx.run_layout(input, Size::new(self.width, HEIGHT));
            ctx.place_child(input, Point::new(0.0, self.top));
        }
        if let Some(words) = &mut self.words {
            let split = self.split.is_some();
            let before = self.split.as_ref().map_or(ROOM, |split| split.before);
            let room = (self.width - before - CHEVRON).max(0.0).px();
            let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
            let height = ctx.compute_length(words, whole, none, Axis::Vertical, Some(room));
            ctx.run_layout(words, Size::new(room.get(), height.get()));
            let middle = ((HEIGHT - height.get()) / 2.0).round();
            let top = self.top + if split { LINE } else { middle };
            ctx.place_child(words, Point::new(before, top));
        }
        if let Some(chevron) = &mut self.chevron {
            ctx.run_layout(chevron, Size::new(CHEVRON, HEIGHT));
            ctx.place_child(chevron, Point::new(self.width - CHEVRON, self.top));
        }
    }

    /// An input draws its own box; a choice's is a button's, and a split one's is there under the
    /// pointer alone, as an icon button's.
    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let ground = match &self.split {
            Some(_) => ctx.is_hovered().then_some(HOVER),
            None => self.words.is_some().then_some(TILE),
        };
        if let Some(ground) = ground {
            let at = Point::new(0.0, self.top);
            let back = RoundedRect::from_origin_size(at, Size::new(self.width, HEIGHT), CORNERS);
            painter.fill(back, ground).draw();
        }
        if self.keeps() && ctx.is_focus_target() {
            let at = Point::new(0.0, self.top);
            ring::draw(painter, Rect::from_origin_size(at, (self.width, HEIGHT)));
        }
    }

    /// With no list it is the text in it, which has its name, and nothing more.
    fn accessibility_role(&self) -> Role {
        match self.chevron {
            Some(_) => Role::ComboBox,
            None => Role::GenericContainer,
        }
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        if self.chevron.is_none() {
            return;
        }
        node.set_label(self.name.clone());
        if let Some(said) = &self.described {
            node.set_description(said.clone());
        }
        if self.words.is_some() {
            node.set_value(self.given.clone());
        }
        // The open list's keys are this field's, one typed into too, so the focus is here: a reader's
        // stands on the marked row (https://www.w3.org/WAI/ARIA/apg/patterns/combobox/).
        let marked = self.list.and(self.hot);
        if let Some(Some(option)) = marked.and_then(|row| self.options.get(row)) {
            node.set_active_descendant((*option).into());
        }
        node.set_expanded(self.list.is_some());
        node.add_action(match self.list {
            Some(_) => Action::Collapse,
            None => Action::Expand,
        });
        if self.split.is_none() {
            node.add_action(Action::Click);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.extend(self.input.as_ref().map(WidgetPod::id));
        ids.extend(self.words.as_ref().map(WidgetPod::id));
        ids.extend(self.chevron.as_ref().map(WidgetPod::id));
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("ComboBox", id = id.trace())
    }
}

/// The list's button: a small downward chevron; a press on it is the field's. Not `over`, it is
/// nothing to the pointer, which is then the field's all over.
struct Chevron {
    name: String,
    over: bool,
}

impl Widget for Chevron {
    type Action = masonry::core::NoAction;

    fn accepts_pointer_interaction(&self) -> bool {
        self.over
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match axis {
            Axis::Horizontal => CHEVRON.px(),
            Axis::Vertical => HEIGHT.px(),
        }
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let area = ctx.content_box();
        if let Some(path) = path_of(CHEVRON_ICON) {
            // The 24-unit icon, centered in the chevron's room.
            let x = middle(area.width(), ICON);
            let y = middle(area.height(), ICON);
            let at = Affine::translate((x, y)) * Affine::scale(ICON / 24.0);
            painter.stroke(at * path, &Stroke::new(STROKE), INK).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Button
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Chevron", id = id.trace())
    }
}

/// The nodes of a list's rows, by the row.
fn options(column: &Column) -> Vec<Option<WidgetId>> {
    let rows = 0..column.rows.len();
    rows.map(|row| column.option(row)).collect()
}

/// The row in effect: the checked one.
fn checked(rows: &[Row]) -> Option<usize> {
    rows.iter().position(|row| {
        matches!(
            row,
            Row::Run {
                checked: Some(true),
                ..
            }
        )
    })
}

/// A context the field opens its list from: the event of a press, or the edit after its scroll.
trait ListCtx: TextCtx {
    fn field(&self) -> WidgetId;
    fn window_point(&self, point: Point) -> Point;
    /// The list over the whole window.
    fn attach(&mut self, list: NewWidget<ComboList>);
}

impl ListCtx for EventCtx<'_> {
    fn field(&self) -> WidgetId {
        self.widget_id()
    }

    fn window_point(&self, point: Point) -> Point {
        self.to_window(point)
    }

    fn attach(&mut self, list: NewWidget<ComboList>) {
        self.create_attached_subwindow(SubwindowType::Other, list, Point::ZERO);
    }
}

impl ListCtx for MutateCtx<'_> {
    fn field(&self) -> WidgetId {
        self.widget_id()
    }

    fn window_point(&self, point: Point) -> Point {
        self.to_window(point)
    }

    fn attach(&mut self, list: NewWidget<ComboList>) {
        self.create_attached_subwindow(SubwindowType::Other, list, Point::ZERO);
    }
}

/// The open list: one column of the bar's dropdown look under the field, or over it, never wider
/// than the window: a name from the file is of any length.
pub struct ComboList {
    field: WidgetId,
    /// Its field's, for a screen reader.
    name: String,
    /// The chevron's rectangle in the window: a press there is the field's, which closes the
    /// list.
    chevron: Rect,
    column: Column,
    /// The field's lower left corner in the window, from which the box is placed at layout, for the
    /// widget lies over the whole window and learns its size only then.
    anchor: Point,
    /// Whether the marked row is yet to be brought into sight, at the first layout.
    reveal: bool,
    /// Of a choice that keeps the focus: a pick leaves it that.
    keeps: bool,
}

impl ComboList {
    fn pick(&self, ctx: &mut EventCtx<'_>, row: usize) {
        if let Some(Row::Run { run, .. }) = self.column.rows.get(row) {
            let run = run.clone();
            if self.keeps {
                ctx.set_focus(self.field);
            }
            ctx.mutate_later(self.field, move |mut field| {
                ComboBox::picked(&mut field.downcast::<ComboBox>(), run);
            });
        }
    }

    fn close(&self, ctx: &mut EventCtx<'_>) {
        ctx.mutate_later(self.field, |mut field| {
            ComboBox::close_list(&mut field.downcast::<ComboBox>());
        });
    }

    /// The box as shown, in the window.
    #[cfg(any(test, feature = "testing"))]
    pub fn boxed(&self) -> Rect {
        self.column.rect()
    }

    /// A part's box in the list's own coordinates, for the bench.
    #[cfg(any(test, feature = "testing"))]
    pub fn listed(&self, part: Listed) -> Option<Rect> {
        match part {
            Listed::Row(row) => self.column.row_rect(row),
            Listed::Place(place) => self.column.place_rect(place),
        }
    }

    /// The list scrolled so that a part of it is in sight, as the wheel would, for the bench.
    #[cfg(any(test, feature = "testing"))]
    pub fn scroll_to(this: &mut WidgetMut<'_, Self>, part: Listed) {
        let rows = &this.widget.column.rows;
        let row = match part {
            Listed::Row(row) => Some(row),
            Listed::Place(_) => (rows.iter()).position(|row| matches!(row, Row::Places { .. })),
        };
        this.widget.column.reveal(row);
        this.ctx.request_layout();
    }

    /// The mark the field's keys moved, kept in sight.
    fn set_hot(this: &mut WidgetMut<'_, Self>, row: usize) {
        this.widget.column.hot = Some(row);
        this.widget.column.reveal(Some(row));
        this.ctx.request_layout();
    }

    /// The field's new rows in place of the old, scrolled as they were.
    fn set_column(this: &mut WidgetMut<'_, Self>, mut column: Column) {
        let old = std::mem::replace(&mut this.widget.column, column);
        let offset = old.offset();
        old.remove(&mut this.ctx);
        column = std::mem::replace(&mut this.widget.column, Column::new(&[], None));
        column.set_offset(offset);
        this.widget.column = column;
        this.ctx.children_changed();
        this.ctx.request_layout();
    }
}

impl Widget for ComboList {
    type Action = masonry::core::NoAction;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Scroll(PointerScrollEvent { delta, .. }) => {
                let scale = ctx.scale_factor();
                let line = PhysicalPosition::new(WHEEL * scale, WHEEL * scale);
                let view = self.column.rect().height() * scale;
                let page = PhysicalPosition::new(view, view);
                let LogicalPosition { y, .. } =
                    delta.to_pixel_delta(line, page).to_logical::<f64>(scale);
                if self.column.scroll_by(-y) {
                    ctx.request_layout();
                }
                ctx.set_handled();
            }
            // A press on a place leaves the keys with the field, which a press elsewhere than on
            // the focused widget takes from it: the list stays open for Left and Right.
            PointerEvent::Down(PointerButtonEvent { state, .. })
                if (self.column.place_at(ctx.local_position(state.position))).is_some() =>
            {
                ctx.set_focus(self.field);
                ctx.set_handled();
            }
            PointerEvent::Move(update) => {
                let point = ctx.local_position(update.current.position);
                let place = self.column.place_at(point);
                if place != self.column.place_hot {
                    self.column.place_hot = place;
                    ctx.request_paint_only();
                }
                if let Some(row) = self.column.row_at(point)
                    && self.column.hot != Some(row)
                {
                    self.column.hot = Some(row);
                    ctx.request_paint_only();
                    ctx.mutate_later(self.field, move |mut field| {
                        ComboBox::hover(&mut field.downcast::<ComboBox>(), row);
                    });
                }
            }
            PointerEvent::Up(PointerButtonEvent {
                button: None | Some(PointerButton::Primary),
                state,
                ..
            }) => {
                let point = ctx.local_position(state.position);
                if let Some(row) = self.column.row_at(point) {
                    self.pick(ctx, row);
                    ctx.set_handled();
                } else if let Some(place) = self.column.place_at(point) {
                    ctx.mutate_later(self.field, move |mut field| {
                        ComboBox::tab(&mut field.downcast::<ComboBox>(), place);
                    });
                    ctx.set_handled();
                }
            }
            _ => {}
        }
    }

    /// What a screen reader asks of a row's node: a press picks the row, as the pointer's does.
    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        let row = self.column.row_of(ctx.target());
        match event.action {
            Action::Click => {
                if let Some(row) = row {
                    self.pick(ctx, row);
                }
            }
            Action::ScrollIntoView => {
                self.column.reveal(row);
                ctx.request_layout();
            }
            _ => {}
        }
        ctx.set_handled();
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        self.column.register(ctx);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        let window = ctx.context_size().length(axis);
        window.map_or(0.0, |length| length.get()).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        self.column.most = Some((size.width - 2.0 * MARGIN).max(0.0));
        self.column.size(ctx);
        let (width, tall) = (self.column.rect().width(), self.column.tall());
        let x = self.anchor.x.min(size.width - MARGIN - width).max(MARGIN);
        let under = (size.height - MARGIN - self.anchor.y).max(0.0);
        let top = self.anchor.y - HEIGHT;
        let over = top - MARGIN;
        let (y, view) = if tall > under && over > under {
            (top - tall.min(over), over)
        } else {
            (self.anchor.y, under)
        };
        self.column.origin = Point::new(x, y);
        self.column.view = Some(view);
        if std::mem::take(&mut self.reveal) {
            self.column.reveal(self.column.hot);
        }
        self.column.scroll_by(0.0);
        self.column.place(ctx);
        // Over the box alone: what the window has beside it takes the pointer.
        ctx.set_clip_path(self.column.rect());
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        self.column.paint(painter);
    }

    fn accessibility_role(&self) -> Role {
        Role::ListBox
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        let (ids, rows) = self.column.told();
        node.set_label(self.name.clone());
        node.set_size_of_set(rows);
        node.set_children(ids);
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        self.column.ids(&mut ids);
        ids
    }

    fn as_subwindow(&mut self) -> Option<&mut dyn Subwindow> {
        Some(self)
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("ComboList", id = id.trace())
    }
}

impl Subwindow for ComboList {
    /// A press outside the list and the chevron closes it.
    fn capture_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let close = match event {
            PointerEvent::Down(PointerButtonEvent { state, .. }) => {
                let point = ctx.local_position(state.position);
                !self.column.rect().contains(point) && !self.chevron.contains(ctx.to_window(point))
            }
            PointerEvent::Cancel(..) => true,
            _ => false,
        };
        if close {
            self.close(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::properties;
    use masonry::accesskit::{Node, Role};
    use masonry::core::{
        AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, PaintCtx, PropertiesRef,
        RegisterCtx, Widget, WidgetPod,
    };
    use masonry::imaging::Painter;
    use masonry::kurbo::{Axis, Point, Size};
    use masonry::layout::{LenReq, Length};
    use masonry::properties::ContentColor;
    use masonry::theme;
    use masonry::widgets::Label;
    use masonry_testing::{TestHarness, TestHarnessParams};

    use super::{ComboBox, parse};

    /// A label at `at` on the ground of a text input, with no clip: the text as it is drawn.
    struct Bare {
        at: Point,
        label: WidgetPod<Label>,
    }

    impl Widget for Bare {
        type Action = masonry::core::NoAction;

        fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
            ctx.register_child(&mut self.label);
        }

        fn measure(
            &mut self,
            _: &mut MeasureCtx<'_>,
            _: &PropertiesRef<'_>,
            _: Axis,
            _: LenReq,
            _: Option<Length>,
        ) -> Length {
            Length::ZERO
        }

        fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, _: Size) {
            ctx.run_layout(&mut self.label, Size::new(200.0, 30.0));
            ctx.place_child(&mut self.label, self.at);
        }

        fn paint(
            &mut self,
            ctx: &mut PaintCtx<'_>,
            _: &PropertiesRef<'_>,
            painter: &mut Painter<'_>,
        ) {
            painter
                .fill(ctx.content_box(), theme::TEXT_BACKGROUND_COLOR)
                .draw();
        }

        fn accessibility_role(&self) -> Role {
            Role::GenericContainer
        }

        fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

        fn children_ids(&self) -> ChildrenIds {
            ChildrenIds::from_slice(&[self.label.id()])
        }
    }

    /// the letters with tails, typed or said in gray in an empty field, have under the
    /// baseline every row that the same text has in a label with no clip, at scale 1 and 2. Defect:
    /// a row of the tails cut.
    #[test]
    fn a_field_keeps_the_tails_of_letters() {
        const TEXT: &str = "gpqyj рцущд";
        for scale in [1.0, 2.0] {
            for empty in [false, true] {
                let params = || {
                    let mut params = TestHarnessParams::default();
                    params.window_size = (200, 40).into();
                    params.scale_factor = scale;
                    params.root_padding = 0;
                    params
                };
                let given = if empty { "" } else { TEXT };
                let field = ComboBox::entry(TEXT, "", given.to_string(), Vec::new()).wide(150.0);
                let field = NewWidget::new(field);
                let mut field = TestHarness::create_with(properties(), field, params());

                let mut label = NewWidget::new(Label::new(TEXT));
                if empty {
                    label = label.with_props(ContentColor::new(theme::PLACEHOLDER_COLOR));
                }
                // Where the text area of the field stands: inside the border and the padding.
                let bare = Bare {
                    at: Point::new(7.0, 4.0),
                    label: label.to_pod(),
                };
                let bare = NewWidget::new(bare);
                let mut bare = TestHarness::create_with(properties(), bare, params());

                let (field, bare) = (field.render(), bare.render());
                let px = |logical: f64| (logical * scale) as u32;
                let ground = *bare.get_pixel(px(180.0), px(10.0));
                // The border's line stands under the last row.
                let mut tails = 0;
                for y in px(4.0)..px(23.0) {
                    for x in px(7.0)..px(100.0) {
                        let (ours, theirs) = (field.get_pixel(x, y), bare.get_pixel(x, y));
                        assert_eq!(ours, theirs, "scale {scale}, empty {empty}: at {x}, {y}");
                        tails += u32::from(y >= px(19.0) && *theirs != ground);
                    }
                }
                assert!(tails > 0, "scale {scale}: the label has tails");
                let under = (px(23.0)..px(30.0))
                    .any(|y| (px(7.0)..px(100.0)).any(|x| *bare.get_pixel(x, y) != ground));
                assert!(!under, "scale {scale}: the tails end within the box");
            }
        }
    }

    /// typed text to a percentage.
    #[test]
    fn typed_zoom() {
        for (text, percent) in [
            ("150", 150.0),
            (" 150 % ", 150.0),
            ("150%", 150.0),
            ("12.5", 12.5),
            ("12,5", 12.5),
        ] {
            assert_eq!(parse(text), Some(percent), "{text:?} is accepted");
        }
        for text in ["", "0", "-5", "abc", "1.2.3", "1,600", "150 %%", "inf"] {
            assert_eq!(parse(text), None, "{text:?} is refused");
        }
    }
}
