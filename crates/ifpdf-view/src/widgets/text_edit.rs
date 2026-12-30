//! The one text a person types into, in every window, and its
//! box: the background, the border, the padding, the gray words of an empty field. The toolkit's own
//! pair keeps its editor to itself, so it can neither take a letter back nor bring its caret into
//! view, nor say what is selected in it. Ours stands on the same editor (`parley`) and says the
//! toolkit's [`TextAction`]: changed, entered, canceled.
//!
//! The right button opens the menu of the text: Cut, Copy, Paste, Select All. The menu leaves
//! the focus in the text, which lends it its keys while it is open ([`Borrower`]): a menu that took the
//! focus would have the field run or drop what is typed. The bar of Linux borrows them the same way.
//! Shift+F10 and the context menu key open it too, but on macOS.

use std::mem::take;
use std::ops::Range;

use ifpdf_view_commands::{Invocation, Platform};
use masonry::TextAlign;
use masonry::accesskit::{Action, ActionData, Node, Role};
use masonry::core::keyboard::{Code, Key, KeyState, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ActionCtx, ArcStr, BrushIndex, ChildrenIds, ComposeCtx, CursorIcon,
    ErasedAction, EventCtx, Ime, KeyboardEvent, LayoutCtx, MeasureCtx, NewWidget, NoAction,
    PaintCtx, PlainEditorAccessibility, PointerButton, PointerEvent, PropertiesMut, PropertiesRef,
    QueryCtx, RegisterCtx, StyleProperty, SubwindowType, TextEvent, TimerKey, Update, UpdateCtx,
    Widget, WidgetId, WidgetMut, WidgetPod, paint_background, paint_border, render_text,
    set_accesskit_brush_properties,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Point, Rect, Size, Vec2};
use masonry::layout::{AsUnit, LayoutSize, LenReq, Length};
use masonry::parley::editing::{Cursor, Generation, PlainEditorDriver};
use masonry::parley::{Affinity, Cluster, PlainEditor};
use masonry::peniko::Color;
use masonry::properties::{
    Background, BorderColor, BorderWidth, ContentColor, CornerRadius, LineBreaking, Padding,
};
use masonry::theme;
use masonry::util::{Duration, Instant, bounding_box_to_rect};
use masonry::widgets::{InsertNewline, Label, TextAction};
use tracing::{Span, trace_span};

use crate::widgets::chain::right_press;
use crate::widgets::menu_bar::{MenuBar, Picked, Row};
use crate::widgets::tool_menu::ToolMenu;

/// The caret's half of a blink, and how long it blinks after the last key.
const BLINK: Duration = Duration::from_millis(500);
const BLINKS: Duration = Duration::from_secs(10);
const BLINKER: TimerKey = TimerKey::new(0);
/// The caret's width.
const CARET: f32 = 1.5;

/// The looks of a field, the toolkit's own for its input.
const CORNERS: f64 = 4.0;
pub(crate) const AROUND: (f64, f64) = (6.0, 12.0);

/// The text itself: what takes the focus, the keys and the pointer in a field.
pub(crate) struct TextEdit {
    editor: PlainEditor<BrushIndex>,
    runs: PlainEditorAccessibility,
    /// What a screen reader calls the text: its field's name, for the focus stands here.
    name: String,
    /// The gray words of the box, for a screen reader.
    placeholder: ArcStr,
    /// The editor's state last laid out or painted.
    seen: Generation,
    /// The lines are broken at the width; else the text is one line, moved in its field.
    wraps: bool,
    align: TextAlign,
    /// How far the line is moved to the left in its field, the width of the field, whether the text
    /// is longer than it, and whether the text has the focus ([`TextEdit::place`]).
    moved: f64,
    room: f64,
    long: bool,
    focused: bool,
    /// The place of the caret is to be told ([`Caret`]).
    tells: bool,
    /// The width the editor breaks its lines at now.
    width: Option<f32>,
    newline: InsertNewline,
    /// Enter with the main modifier of the system says the text of many lines, as Enter alone does of
    /// one.
    says: bool,
    history: History,
    /// The caret is in the lit half of its blink, and the end of the blinking.
    lit: bool,
    until: Option<Instant>,
    /// Who has the keys of the text, and the last key pressed while they were lent: until its release
    /// its repeats do nothing here, for the text would take them for its own Enter or Escape.
    lent: Option<Borrower>,
    held: Option<Code>,
    /// Whose keys move the caret and delete: this system's but in a test.
    platform: Platform,
}

/// Who has the keys that a text with the focus has lent, while it is open: the text's own menu, or the
/// bar of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Borrower {
    Menu(WidgetId),
    Bar(WidgetId),
}

/// The right button went down on a text, which has the focus by now, or on the help page, or the menu
/// key on either ([`crate::keys::menu_key`]): its menu is to open at this point of the window. The window makes the lines, for it alone reaches the clipboard and the words
/// ([`crate::menu::of_text`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MenuAsked(pub(crate) Point);

/// Where the caret stands: its line in the window's coordinates, told after a key, a letter, a paste
/// and an undo, and where the text is asked to come into view. A field of one line, and any that is
/// as high as its text, asks to be in view whole ([`in_view`]); a text of `many` lines tells the
/// scroll it stands in, which goes to that line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Caret {
    pub line: Rect,
    pub many: bool,
}

/// A field's answer to an action of its text: whether it was a [`Caret`] of one that is to be in view
/// whole, now asked for.
pub(crate) fn in_view(ctx: &mut ActionCtx<'_>, action: &ErasedAction) -> bool {
    let whole = action
        .downcast_ref::<Caret>()
        .is_some_and(|told| !told.many);
    if whole {
        ctx.request_scroll_to_this();
        ctx.set_handled();
    }
    whole
}

/// How many steps a text takes back.
const STEPS: usize = 200;

/// A text and its selection: the end that stays, then the caret.
#[derive(Clone, Debug, PartialEq)]
struct State {
    text: String,
    at: (usize, usize),
}

/// One step of an undo: the piece at the byte `at` that was `old` and is `new`, and the selection
/// before it and after it.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    at: usize,
    old: String,
    new: String,
    before: (usize, usize),
    after: (usize, usize),
}

/// What made a step: letters typed one after another and a run of deletions go on with the step
/// before them; a cut, a paste and a composed text are each a step of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Made {
    Typed,
    Deleted,
    Whole,
}

/// What a text can take back and bring again. It is the text's own and begins anew where the program
/// puts a text there ([`TextEdit::reset_text`]).
#[derive(Debug, Default)]
struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
    /// What the last step goes on with; none once the caret was moved.
    open: Option<Made>,
    /// The text an input method began to compose over, until what it leaves is noted.
    composed: Option<State>,
}

impl Step {
    /// The piece that differs between two texts.
    fn between(before: &State, after: &State) -> Option<Step> {
        let (old, new) = (before.text.as_str(), after.text.as_str());
        if old == new {
            return None;
        }
        let same = old.chars().zip(new.chars()).take_while(|(a, b)| a == b);
        let at: usize = same.map(|(same, _)| same.len_utf8()).sum();
        let end_of = |text: &str| text.get(at..).unwrap_or_default().to_string();
        let (mut old, mut new) = (end_of(old), end_of(new));
        let same = old.chars().rev().zip(new.chars().rev());
        let same = same.take_while(|(a, b)| a == b);
        let end: usize = same.map(|(same, _)| same.len_utf8()).sum();
        old.truncate(old.len() - end);
        new.truncate(new.len() - end);
        Some(Step {
            at,
            old,
            new,
            before: before.at,
            after: after.at,
        })
    }

    /// This step and the `next` as one; `text`: the text between them.
    fn joined(&self, next: &Step, text: &str) -> Step {
        let own = self.at..self.at + self.new.len();
        let gone = next.at..next.at + next.old.len();
        let all = own.start.min(gone.start)..own.end.max(gone.end);
        let put = |piece: &str, over: Range<usize>| {
            let part = |of: Range<usize>| text.get(of).unwrap_or_default();
            [part(all.start..over.start), piece, part(over.end..all.end)].concat()
        };
        Step {
            at: all.start,
            old: put(&self.old, own),
            new: put(&next.new, gone),
            before: self.before,
            after: next.after,
        }
    }
}

impl History {
    /// Notes what was done to a text, in the open step or as a new one. A word ends with the blanks
    /// after it.
    fn note(&mut self, made: Made, before: &State, after: &State) {
        let Some(step) = Step::between(before, after) else {
            return;
        };
        self.undone.clear();
        let blank = |text: &str, last: bool| {
            let letter = if last {
                text.chars().next_back()
            } else {
                text.chars().next()
            };
            letter.is_some_and(char::is_whitespace)
        };
        let goes_on = self.open == Some(made)
            && match made {
                Made::Typed => (self.done.last())
                    .is_some_and(|last| !blank(&last.new, true) || blank(&step.new, false)),
                Made::Deleted => true,
                Made::Whole => false,
            };
        let last = if goes_on { self.done.pop() } else { None };
        let step = last.map_or_else(|| step.clone(), |last| last.joined(&step, &before.text));
        self.done.push(step);
        if self.done.len() > STEPS {
            self.done.remove(0);
        }
        self.open = Some(made);
    }
}

/// Where a key moves the caret.
#[derive(Clone, Copy, Debug)]
enum Way {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    Start,
    End,
    /// The start and the end of the paragraph, of the one above or below from there: a Mac's.
    ParagraphStart,
    ParagraphEnd,
}

/// What a key does in a text.
#[derive(Clone, Debug)]
enum Does {
    /// Moves the caret, the selection's other end staying where `true`.
    Goes(Way, bool),
    SelectAll,
    SelectNone,
    Copy,
    Cut,
    Undo,
    Redo,
    /// Deletes the selection, else the letter or, by `word`, the word after the caret or before it.
    Delete {
        ahead: bool,
        word: bool,
    },
    /// Deletes the selection, else from the start of the line to the caret.
    DeleteToLineStart,
    Types(String),
    Enter,
    Cancel,
}

/// What the key pressed does; `None` for one that is not the text's. `newline`: what Enter does, and
/// whether it says the text with the main modifier held whatever it does alone.
/// The keys are those of `platform`'s own text fields: macOS goes by a word with Option and
/// to the ends of the line and of the text with Command, the others by a word with Ctrl.
fn asked(
    event: &KeyboardEvent,
    (newline, says): (InsertNewline, bool),
    platform: Platform,
) -> Option<Does> {
    let held = event.modifiers;
    let shift = held.shift();
    let mac = platform == Platform::MacOs;
    let primary = if mac { held.meta() } else { held.ctrl() };
    let word = if mac { held.alt() } else { primary };
    let to_end = mac && primary;
    let named = match &event.key {
        Key::Named(named) => named,
        Key::Character(typed) => {
            let letter = primary.then(|| typed.to_ascii_lowercase());
            return Some(match letter.as_deref() {
                Some("a") if shift => Does::SelectNone,
                Some("a") => Does::SelectAll,
                Some("c") => Does::Copy,
                Some("x") => Does::Cut,
                Some("z") if shift => Does::Redo,
                Some("z") => Does::Undo,
                // Windows' own; on the others the key never comes here (`crate::keys::types_nothing`).
                Some("y") if !shift => Does::Redo,
                Some("y") => return None,
                _ => Does::Types(typed.to_string()),
            });
        }
    };
    let way = match named {
        NamedKey::ArrowLeft if to_end => Way::LineStart,
        NamedKey::ArrowLeft if word => Way::WordLeft,
        NamedKey::ArrowLeft => Way::Left,
        NamedKey::ArrowRight if to_end => Way::LineEnd,
        NamedKey::ArrowRight if word => Way::WordRight,
        NamedKey::ArrowRight => Way::Right,
        NamedKey::ArrowUp if to_end => Way::Start,
        NamedKey::ArrowUp if mac && word => Way::ParagraphStart,
        NamedKey::ArrowUp => Way::Up,
        NamedKey::ArrowDown if to_end => Way::End,
        NamedKey::ArrowDown if mac && word => Way::ParagraphEnd,
        NamedKey::ArrowDown => Way::Down,
        NamedKey::Home if primary => Way::Start,
        NamedKey::Home => Way::LineStart,
        NamedKey::End if primary => Way::End,
        NamedKey::End => Way::LineEnd,
        NamedKey::Backspace if to_end => return Some(Does::DeleteToLineStart),
        NamedKey::Delete | NamedKey::Backspace => {
            return Some(Does::Delete {
                ahead: *named == NamedKey::Delete,
                word,
            });
        }
        NamedKey::Enter => {
            let breaks = match newline {
                _ if says && primary => false,
                InsertNewline::OnEnter => true,
                InsertNewline::OnShiftEnter => shift,
                InsertNewline::Never => false,
            };
            return Some(if breaks {
                Does::Types("\n".to_string())
            } else {
                Does::Enter
            });
        }
        NamedKey::Escape => return Some(Does::Cancel),
        _ => return None,
    };
    Some(Does::Goes(way, shift))
}

/// On a Mac a line break counts as a space for a move by a word: where blanks with a break
/// among them lie between the byte `at` and the word `ahead` of it or before it, the place past them,
/// from which the word is gone to as within a line; else `at`.
fn past_breaks(text: &str, at: usize, ahead: bool) -> usize {
    let to = if ahead {
        let after = text.get(at..).unwrap_or_default();
        text.len() - after.trim_start().len()
    } else {
        text.get(..at).unwrap_or_default().trim_end().len()
    };
    let crossed = text.get(at.min(to)..at.max(to));
    if crossed.is_some_and(|blanks| blanks.contains('\n')) {
        to
    } else {
        at
    }
}

/// The end of the paragraph of the byte `at` where `ahead`, else its start; of the paragraph below or
/// above where `at` is there already. A paragraph is the text between two line breaks.
fn paragraph(text: &str, at: usize, ahead: bool) -> usize {
    let (before, after) = (text.get(..at), text.get(at..));
    let (before, after) = (before.unwrap_or_default(), after.unwrap_or_default());
    if ahead {
        let broken = after
            .strip_prefix("\r\n")
            .or_else(|| after.strip_prefix('\n'));
        let rest = broken.unwrap_or(after);
        let line = match rest.split_once('\n') {
            // The toolkit takes CR LF as one break: no caret stands between the two.
            Some((line, _)) => line.strip_suffix('\r').unwrap_or(line),
            None => rest,
        };
        text.len() - rest.len() + line.len()
    } else {
        let before = before.strip_suffix('\n').unwrap_or(before);
        before.rfind('\n').map_or(0, |found| found + 1)
    }
}

impl TextEdit {
    /// A text of one line, or of many where it is given [`TextEdit::newline`].
    pub(crate) fn new(text: &str) -> TextEdit {
        let mut editor = PlainEditor::new(theme::TEXT_SIZE_NORMAL);
        theme::default_text_styles(editor.edit_styles());
        editor.set_text(text);
        TextEdit {
            editor,
            runs: PlainEditorAccessibility::default(),
            name: String::new(),
            placeholder: "".into(),
            seen: Generation::default(),
            wraps: true,
            align: TextAlign::Start,
            moved: 0.0,
            room: 0.0,
            long: false,
            focused: false,
            tells: false,
            width: None,
            newline: InsertNewline::Never,
            says: false,
            history: History::default(),
            lit: true,
            until: None,
            lent: None,
            held: None,
            platform: Platform::current(),
        }
    }

    /// The keys of `platform` in place of this system's.
    #[cfg(test)]
    fn on(mut self, platform: Platform) -> Self {
        self.platform = platform;
        self
    }

    pub(crate) fn with_style(mut self, style: impl Into<StyleProperty>) -> Self {
        self.editor.edit_styles().insert(style.into());
        self
    }

    /// The text of the field so named.
    pub(crate) fn named(mut self, name: &str) -> Self {
        self.name = name.to_string();
        self
    }

    /// Its field is called `name` now.
    pub(crate) fn set_name(this: &mut WidgetMut<'_, Self>, name: &str) {
        if this.widget.name != name {
            this.widget.name = name.to_string();
            this.ctx.request_accessibility_update();
        }
    }

    /// Whether a line longer than the field is broken.
    pub(crate) fn with_word_wrap(mut self, wraps: bool) -> Self {
        self.wraps = wraps;
        self
    }

    pub(crate) fn with_text_alignment(mut self, align: TextAlign) -> Self {
        self.editor.set_alignment(align);
        self.align = align;
        self
    }

    pub(crate) fn with_insert_newline(mut self, newline: InsertNewline) -> Self {
        self.newline = newline;
        self
    }

    /// Of many lines, it is said by Enter with Command, on the other systems with Ctrl.
    pub(crate) fn said_by_chord(mut self) -> Self {
        self.says = true;
        self
    }

    /// The text without what an input method is composing in it.
    pub(crate) fn text(&self) -> String {
        self.editor.text().to_string()
    }

    /// The text selected; `None` with no selection and while a text is being composed.
    pub(crate) fn selected(&self) -> Option<&str> {
        (self.editor.selected_text()).filter(|text| !text.is_empty())
    }

    /// Whether there is a step to take back, and one to bring again.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn undoes(&self) -> [bool; 2] {
        if self.editor.is_composing() {
            return [false; 2];
        }
        let left = (self.history.composed.as_ref())
            .is_some_and(|before| self.editor.raw_text() != before.text);
        [
            left || !self.history.done.is_empty(),
            !left && !self.history.undone.is_empty(),
        ]
    }

    pub(crate) fn lent(&self) -> Option<Borrower> {
        self.lent
    }

    /// Whether there is any text, and any selected: what the lines of the menu ask.
    pub(crate) fn has(&self) -> [bool; 2] {
        [
            !self.editor.raw_text().is_empty(),
            self.selected().is_some(),
        ]
    }

    /// The right button at the point `at` of the window, on the text or on the padding of its box: on
    /// the selection shown it stays, elsewhere the caret goes to the nearest point of the text; then the
    /// menu is asked for. Called while the focus is where it was before the press.
    fn right_pressed(this: &mut WidgetMut<'_, Self>, at: Point) {
        if this.widget.editor.is_composing() || this.ctx.is_disabled() {
            return;
        }
        let room = this.ctx.content_box();
        let own = this.ctx.to_local(at);
        let own = Point::new(own.x.clamp(room.x0, room.x1), own.y.clamp(room.y0, room.y1));
        let text = &mut *this.widget;
        let own = own + text.by();
        let (fonts, layouts) = this.ctx.text_contexts();
        text.editor.refresh_layout(fonts, layouts);
        let selection = text.editor.selection_geometry();
        let mut parts = selection.into_iter();
        let stays = text.focused && parts.any(|(part, _)| bounding_box_to_rect(part).contains(own));
        if !stays {
            let mut driver = text.editor.driver(fonts, layouts);
            driver.move_to_point(own.x as f32, own.y as f32);
            text.seen = text.editor.generation();
            text.history.open = None;
            text.place();
            this.ctx.request_render();
        }
        this.ctx.submit_untyped_action(Box::new(MenuAsked(at)));
    }

    /// The menu asked for by the key: under the caret, at the text's start without one.
    pub(crate) fn ask_menu(this: &mut WidgetMut<'_, Self>) {
        if this.widget.editor.is_composing() || this.ctx.is_disabled() {
            return;
        }
        let caret = this.widget.caret().map(|caret| caret - this.widget.by());
        let under = caret.map_or(Point::ORIGIN, |caret| Point::new(caret.x0, caret.y1));
        let at = this.ctx.to_window(under);
        this.ctx.submit_untyped_action(Box::new(MenuAsked(at)));
    }

    /// Opens the menu of `rows` at the point `at` of the window; nothing where the text has lost the
    /// focus since it asked.
    pub(crate) fn open_menu(this: &mut WidgetMut<'_, Self>, rows: Vec<Row>, at: Point) {
        if !this.widget.focused {
            return;
        }
        Self::take_back(this);
        let menu = NewWidget::new(
            ToolMenu::of_text(rows, at, this.ctx.widget_id()).named(this.widget.name.clone()),
        );
        this.widget.lent = Some(Borrower::Menu(menu.id()));
        (this.ctx).create_attached_subwindow(SubwindowType::Other, menu, Point::ZERO);
    }

    /// The bar's menu is open and has the keys from now on.
    pub(crate) fn lend(this: &mut WidgetMut<'_, Self>, bar: WidgetId) {
        if this.widget.lent != Some(Borrower::Bar(bar)) {
            Self::take_back(this);
            this.widget.lent = Some(Borrower::Bar(bar));
        }
    }

    /// The bar's menu is closed: the keys are the text's again.
    pub(crate) fn given_back(this: &mut WidgetMut<'_, Self>, bar: WidgetId) {
        let lent = &mut this.widget.lent;
        *lent = lent.filter(|lent| *lent != Borrower::Bar(bar));
    }

    /// The keys are the text's again: the menu that has them is closed.
    pub(crate) fn take_back(this: &mut WidgetMut<'_, Self>) {
        match this.widget.lent.take() {
            Some(Borrower::Menu(_)) => {
                if let Some(id) = this.ctx.get_attached_subwindow::<ToolMenu>() {
                    this.ctx.remove_subwindow(id);
                }
            }
            Some(Borrower::Bar(bar)) => this.ctx.mutate_later(bar, |mut bar| {
                MenuBar::close(&mut bar.downcast());
            }),
            None => {}
        }
    }

    /// The text's menu is over, with the row picked or none.
    pub(crate) fn menu_over(this: &mut WidgetMut<'_, Self>, run: Option<Invocation>) {
        Self::take_back(this);
        if let Some(run) = run {
            this.ctx.submit_untyped_action(Box::new(Picked(run)));
        }
    }

    /// Whether a key is not the text's: one of a text that has lent its keys goes to who has them, and
    /// the repeats of the last of those do nothing until its release.
    fn lends(&mut self, ctx: &mut EventCtx<'_>, key: &KeyboardEvent) -> bool {
        let down = key.state == KeyState::Down;
        if let Some(to) = self.lent {
            if down {
                self.held = Some(key.code);
            } else if self.held == Some(key.code) {
                self.held = None;
            }
            let key = key.clone();
            match to {
                Borrower::Menu(menu) => ctx.mutate_later(menu, move |mut menu| {
                    ToolMenu::lent_key(&mut menu.downcast(), &key);
                }),
                Borrower::Bar(bar) => ctx.mutate_later(bar, move |mut bar| {
                    MenuBar::lent_key(&mut bar.downcast(), &key);
                }),
            }
            ctx.set_handled();
            return true;
        }
        if self.held != Some(key.code) {
            return false;
        }
        if down && key.repeat {
            ctx.set_handled();
            return true;
        }
        self.held = None;
        false
    }

    /// Ends the lending from an event of the text's own.
    fn ends_lending(&self, ctx: &mut EventCtx<'_>) {
        if self.lent.is_some() {
            ctx.mutate_self_later(|mut text| Self::take_back(&mut text.downcast()));
        }
    }

    /// Puts `text` in place of the one there, the caret at its end; nothing before it can be taken
    /// back.
    pub(crate) fn reset_text(this: &mut WidgetMut<'_, Self>, text: &str) {
        let editor = &mut this.widget.editor;
        this.widget.history = History::default();
        editor.set_text(text);
        let (fonts, layouts) = this.ctx.text_contexts();
        editor.driver(fonts, layouts).move_to_text_end();
        this.ctx.request_layout();
    }

    /// Selects from the byte `start`, the caret at the byte `end`.
    pub(crate) fn select_byte_range(this: &mut WidgetMut<'_, Self>, start: usize, end: usize) {
        let (fonts, layouts) = this.ctx.text_contexts();
        let mut driver = this.widget.editor.driver(fonts, layouts);
        driver.select_byte_range(start, end);
        this.widget.history.open = None;
        this.widget.place();
        this.ctx.request_render();
    }

    fn set_placeholder(this: &mut WidgetMut<'_, Self>, words: ArcStr) {
        this.widget.placeholder = words;
        this.ctx.request_accessibility_update();
    }

    /// What an input method is to keep clear of.
    fn composed_at(&self) -> Rect {
        bounding_box_to_rect(self.editor.ime_cursor_area()) - self.by()
    }

    fn by(&self) -> Vec2 {
        Vec2::new(self.moved, 0.0)
    }

    /// The caret in the text's coordinates, as if it were not moved.
    fn caret(&self) -> Option<Rect> {
        self.editor.cursor_geometry(CARET).map(bounding_box_to_rect)
    }

    /// Moves a line no further than its caret needs, with no blank at an end where there is text to
    /// show; a line that fits, and one without the focus, stands as its alignment puts it.
    fn place(&mut self) {
        let Some(layout) = self.editor.try_layout().filter(|_| !self.wraps) else {
            return;
        };
        let free = self.room - f64::from(layout.full_width());
        self.long = free < 0.0;
        if !self.long {
            self.moved = match self.align {
                TextAlign::End | TextAlign::Right => -free,
                TextAlign::Center => -free / 2.0,
                _ => 0.0,
            };
            return;
        }
        let most = f64::from(CARET) - free;
        let caret = self.caret().filter(|_| self.focused);
        self.moved = match (caret, self.align) {
            (Some(caret), _) => {
                let least = caret.x1 - self.room;
                (self.moved.clamp(0.0, most)).max(least).min(caret.x0)
            }
            (None, TextAlign::End | TextAlign::Right) => most,
            (None, _) => 0.0,
        };
    }

    /// Has the place of the caret told, once the text is laid out and stands in its place.
    fn tell(&mut self, ctx: &mut EventCtx<'_>) {
        self.tells = true;
        ctx.request_compose();
    }

    /// Lets `drive` act on the editor.
    fn drive(
        &mut self,
        ctx: &mut EventCtx<'_>,
        drive: impl FnOnce(&mut PlainEditorDriver<'_, BrushIndex>),
    ) {
        let (fonts, layouts) = ctx.text_contexts();
        drive(&mut self.editor.driver(fonts, layouts));
    }

    fn state(&self) -> State {
        let selection = self.editor.raw_selection();
        State {
            text: self.editor.raw_text().to_string(),
            at: (selection.anchor().index(), selection.focus().index()),
        }
    }

    /// Lets `drive` change the text, by a step of the history.
    fn edit(
        &mut self,
        ctx: &mut EventCtx<'_>,
        made: Made,
        drive: impl FnOnce(&mut PlainEditorDriver<'_, BrushIndex>),
    ) {
        self.settle();
        let before = self.state();
        self.drive(ctx, drive);
        self.history.note(made, &before, &self.state());
        self.acted(ctx, true);
    }

    /// A composed text that came to nothing may have taken the selected text with it: that is a step.
    fn settle(&mut self) {
        if let Some(before) = self.history.composed.take() {
            self.history.note(Made::Whole, &before, &self.state());
        }
    }

    /// Takes the last step back, or brings it `again`.
    fn undo(&mut self, ctx: &mut EventCtx<'_>, again: bool) {
        self.settle();
        let history = &mut self.history;
        history.open = None;
        let from = if again {
            &mut history.undone
        } else {
            &mut history.done
        };
        let Some(step) = from.pop() else {
            return;
        };
        let (gone, put, at) = if again {
            (&step.old, &step.new, step.after)
        } else {
            (&step.new, &step.old, step.before)
        };
        // The text whole: a selection of the piece would take the letter its first mark stands on.
        let now = self.editor.raw_text();
        let part = |of: Range<usize>| now.get(of).unwrap_or_default();
        let after = part(step.at + gone.len()..now.len());
        let text = [part(0..step.at), put, after].concat();
        self.editor.set_text(&text);
        self.drive(ctx, |text| text.select_byte_range(at.0, at.1));
        let to = if again {
            &mut self.history.done
        } else {
            &mut self.history.undone
        };
        to.push(step);
        self.acted(ctx, true);
    }

    /// Something acted on the editor: a text that is another now is said and laid out, a caret or
    /// a selection that moved is painted.
    fn acted(&mut self, ctx: &mut EventCtx<'_>, edited: bool) {
        let now = self.editor.generation();
        if now == self.seen {
            return;
        }
        self.seen = now;
        if edited {
            ctx.submit_action::<TextAction>(TextAction::Changed(self.text()));
            ctx.request_layout();
        } else {
            self.history.open = None;
            self.place();
            ctx.request_render();
            ctx.set_ime_area(self.composed_at());
        }
    }

    fn go(&mut self, ctx: &mut EventCtx<'_>, way: Way, extend: bool) {
        let was = self.editor.raw_selection().focus().index();
        let bare = extend || self.selected().is_none();
        if self.platform == Platform::MacOs && matches!(way, Way::WordLeft | Way::WordRight) {
            let ahead = matches!(way, Way::WordRight);
            let to = past_breaks(self.editor.raw_text(), was, ahead);
            if to != was && !self.beside_right_to_left(ctx, was) {
                self.put(ctx, to, extend);
            }
        }
        self.step(ctx, way, extend);
        // Where the field wraps a line, the end of the upper row and the start of the lower one are
        // one place in the text: the first press only changes the row, so the caret goes once more.
        let across = matches!(way, Way::Left | Way::Right | Way::WordLeft | Way::WordRight);
        if across && bare && self.editor.raw_selection().focus().index() == was {
            self.step(ctx, way, extend);
        }
        self.acted(ctx, false);
    }

    /// Whether a word beside the blanks around the byte `at` runs right to left. The toolkit's word
    /// step goes by the screen there, against `past_breaks`, which goes by the text.
    fn beside_right_to_left(&mut self, ctx: &mut EventCtx<'_>, at: usize) -> bool {
        let text = self.editor.raw_text();
        let above = text.get(..at).unwrap_or_default().trim_end();
        let above = above.char_indices().next_back().map(|(byte, _)| byte);
        let below = text.get(at..).unwrap_or_default().trim_start();
        let below = (!below.is_empty()).then(|| text.len() - below.len());
        let (fonts, layouts) = ctx.text_contexts();
        let layout = self.editor.layout(fonts, layouts);
        (above.into_iter().chain(below))
            .any(|byte| Cluster::from_byte_index(layout, byte).is_some_and(|c| c.is_rtl()))
    }

    /// Puts the caret at the byte `at`, the selection's other end staying where `extend`.
    fn put(&mut self, ctx: &mut EventCtx<'_>, at: usize, extend: bool) {
        self.drive(ctx, |text| {
            if extend {
                text.extend_selection_to_byte(at);
            } else {
                text.move_to_byte(at);
            }
        });
    }

    fn step(&mut self, ctx: &mut EventCtx<'_>, way: Way, extend: bool) {
        if let Way::ParagraphStart | Way::ParagraphEnd = way {
            let at = self.editor.raw_selection().focus().index();
            let ahead = matches!(way, Way::ParagraphEnd);
            let to = paragraph(self.editor.raw_text(), at, ahead);
            self.put(ctx, to, extend);
            return;
        }
        self.drive(ctx, |text| match (way, extend) {
            (Way::Left, false) => text.move_left(),
            (Way::Left, true) => text.select_left(),
            (Way::Right, false) => text.move_right(),
            (Way::Right, true) => text.select_right(),
            (Way::WordLeft, false) => text.move_word_left(),
            (Way::WordLeft, true) => text.select_word_left(),
            (Way::WordRight, false) => text.move_word_right(),
            (Way::WordRight, true) => text.select_word_right(),
            (Way::Up, false) => text.move_up(),
            (Way::Up, true) => text.select_up(),
            (Way::Down, false) => text.move_down(),
            (Way::Down, true) => text.select_down(),
            (Way::LineStart, false) => text.move_to_line_start(),
            (Way::LineStart, true) => text.select_to_line_start(),
            (Way::LineEnd, false) => text.move_to_line_end(),
            (Way::LineEnd, true) => text.select_to_line_end(),
            (Way::Start, false) => text.move_to_text_start(),
            (Way::Start, true) => text.select_to_text_start(),
            (Way::End, false) => text.move_to_text_end(),
            (Way::End, true) => text.select_to_text_end(),
            (Way::ParagraphStart | Way::ParagraphEnd, _) => {}
        });
    }

    fn key(&mut self, ctx: &mut EventCtx<'_>, event: &KeyboardEvent) {
        if event.state != KeyState::Down || self.editor.is_composing() {
            return;
        }
        let Some(does) = asked(event, (self.newline, self.says), self.platform) else {
            return;
        };
        ctx.set_handled();
        if !matches!(does, Does::Copy | Does::Enter | Does::Cancel) {
            self.tell(ctx);
        }
        match does {
            Does::Goes(way, extend) => self.go(ctx, way, extend),
            Does::SelectAll => {
                self.drive(ctx, |text| text.select_all());
                self.acted(ctx, false);
            }
            Does::SelectNone => {
                self.drive(ctx, |text| text.collapse_selection());
                self.acted(ctx, false);
            }
            Does::Copy | Does::Cut => {
                let Some(text) = self.selected().map(str::to_string) else {
                    return;
                };
                copy(ctx, text);
                if matches!(does, Does::Cut) {
                    self.edit(ctx, Made::Whole, |text| text.delete_selection());
                }
            }
            Does::Delete {
                ahead: true,
                word: true,
            } if self.platform == Platform::MacOs => self.delete_to_word_end(ctx),
            Does::Delete { ahead, word } => {
                self.edit(ctx, Made::Deleted, |text| match (ahead, word) {
                    (true, true) => text.delete_word(),
                    (true, false) => text.delete(),
                    (false, true) => text.backdelete_word(),
                    (false, false) => text.backdelete(),
                });
            }
            Does::DeleteToLineStart => {
                let selected = self.selected().is_some();
                self.edit(ctx, Made::Deleted, |text| {
                    if !selected {
                        text.select_to_line_start();
                    }
                    text.delete_selection();
                });
                // Where the field wraps a line, the toolkit leaves the caret at the end of the line
                // above, and the next press would delete that one: put it back at this line's start.
                let at = self.state().at.1;
                self.drive(ctx, |text| text.select_byte_range(at, at));
            }
            Does::Types(typed) => {
                self.edit(ctx, Made::Typed, |text| {
                    text.insert_or_replace_selection(&typed);
                });
            }
            Does::Undo => self.undo(ctx, false),
            Does::Redo => self.undo(ctx, true),
            Does::Enter => ctx.submit_action::<TextAction>(TextAction::Entered(self.text())),
            Does::Cancel => ctx.submit_action::<TextAction>(TextAction::Cancelled),
        }
    }

    /// A Mac's Option+Forward Delete: deletes the selection, else to the end of the next word, the
    /// blanks and line breaks before it with it and those after it left.
    fn delete_to_word_end(&mut self, ctx: &mut EventCtx<'_>) {
        if self.selected().is_some() {
            self.edit(ctx, Made::Deleted, |text| text.delete_selection());
            return;
        }
        self.drive(ctx, |text| text.refresh_layout());
        let at = self.editor.raw_selection().focus().index();
        let text = self.editor.raw_text();
        let after = text.get(at..).unwrap_or_default();
        let start = text.len() - after.trim_start().len();
        let Some(layout) = self.editor.try_layout() else {
            return;
        };
        let cursor = Cursor::from_byte_index(layout, start, Affinity::Downstream);
        let next = cursor.next_logical_word(layout).index();
        let word = text.get(start..next).unwrap_or_default();
        let word = word.split('\n').next().unwrap_or_default().trim_end();
        let end = start + word.len();
        if end > at {
            self.edit(ctx, Made::Deleted, |text| {
                text.select_byte_range(at, end);
                text.delete_selection();
                // As for Command+Backspace: at a wrap the caret stays on its row.
                text.select_byte_range(at, at);
            });
        }
    }

    /// An input method composes: its text stands in the field, underlined by the system's window,
    /// until it is committed or dropped.
    fn compose(&mut self, ctx: &mut EventCtx<'_>, event: &Ime) {
        ctx.set_handled();
        match event {
            Ime::Enabled => {}
            Ime::Preedit(text, caret) if !text.is_empty() => {
                self.ends_lending(ctx);
                if self.history.composed.is_none() {
                    self.history.composed = Some(self.state());
                }
                self.drive(ctx, |driver| driver.set_compose(text, *caret));
                self.acted(ctx, true);
                self.tell(ctx);
            }
            Ime::Preedit(..) | Ime::Disabled => {
                self.drive(ctx, |driver| driver.clear_compose());
                if self.editor.generation() != self.seen {
                    self.seen = self.editor.generation();
                    ctx.request_layout();
                }
            }
            Ime::Commit(text) => {
                self.ends_lending(ctx);
                let before = take(&mut self.history.composed).unwrap_or_else(|| self.state());
                self.drive(ctx, |driver| driver.insert_or_replace_selection(text));
                self.history.note(Made::Whole, &before, &self.state());
                self.acted(ctx, true);
                self.tell(ctx);
            }
        }
    }

    /// The caret is lit and blinks for a while from now, where the keys are the text's.
    fn blink(&mut self, now: Instant) {
        self.lit = true;
        self.until = Some(now + BLINKS);
    }

    /// The width the lines are broken at in a field of `space`.
    fn breaks_at(&self, space: f64) -> Option<f32> {
        self.wraps.then_some(space as f32)
    }

    fn set_width(&mut self, width: Option<f32>) {
        if self.width != width {
            self.width = width;
            self.editor.set_width(width);
        }
    }
}

impl Widget for TextEdit {
    type Action = TextAction;

    /// A press sets the caret, with Shift moves the selection's end there; two select a word, three a
    /// line of the text; a drag selects.
    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if self.editor.is_composing() {
            return;
        }
        let moved = self.by();
        let place = |ctx: &EventCtx<'_>, at| {
            let at: Point = ctx.local_position(at) + moved;
            (at.x as f32, at.y as f32)
        };
        match event {
            PointerEvent::Down(down) if right_press(down) => {
                let at = ctx.to_window(ctx.local_position(down.state.position));
                ctx.request_focus();
                ctx.mutate_self_later(move |mut text| {
                    Self::right_pressed(&mut text.downcast(), at);
                });
                ctx.set_handled();
            }
            PointerEvent::Down(down)
                if matches!(down.button, None | Some(PointerButton::Primary)) =>
            {
                let (x, y) = place(ctx, down.state.position);
                let extend = down.state.modifiers.shift();
                self.drive(ctx, |text| match down.state.count {
                    2 => text.select_word_at_point(x, y),
                    3 => text.select_hard_line_at_point(x, y),
                    _ if extend => text.shift_click_extension(x, y),
                    _ => text.move_to_point(x, y),
                });
                self.acted(ctx, false);
                ctx.request_focus();
                ctx.capture_pointer();
            }
            PointerEvent::Move(moved) if ctx.is_active() => {
                let (x, y) = place(ctx, moved.current.position);
                self.drive(ctx, |text| text.extend_selection_to_point(x, y));
                self.acted(ctx, false);
            }
            _ => {}
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let leaves = matches!(event, TextEvent::WindowFocusChange(false));
        if ctx.is_window_focused() && ctx.is_focus_target() && !leaves {
            if !self.lit {
                ctx.request_paint_only();
            }
            self.blink(ctx.now());
            ctx.set_timer(BLINKER, BLINK);
        } else {
            self.until = None;
            ctx.cancel_timer(BLINKER);
        }
        match event {
            TextEvent::Keyboard(key) => {
                if !self.lends(ctx, key) {
                    self.key(ctx, key);
                }
            }
            TextEvent::Ime(ime) => self.compose(ctx, ime),
            // The paste key, which the toolkit turns into this before a key could be lent: with the text's
            // menu open it is not the text's, as any other key.
            TextEvent::ClipboardPaste(_) if self.lent.is_some() => ctx.set_handled(),
            TextEvent::ClipboardPaste(text) => {
                // An empty one deletes the selection: Cut of the window's own under Wayland (`app.rs`).
                self.edit(ctx, Made::Whole, |driver| {
                    driver.insert_or_replace_selection(text);
                });
                self.tell(ctx);
            }
            // The caret and the selection's color.
            TextEvent::WindowFocusChange(_) => {
                if leaves {
                    self.ends_lending(ctx);
                }
                ctx.request_paint_only();
            }
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        // The focus came by Tab, or a screen reader asks: in view is the field, and in it the caret.
        if event.action == Action::ScrollIntoView {
            self.tell(ctx);
            ctx.set_handled();
        }
        if event.action != Action::SetTextSelection || self.editor.is_composing() {
            return;
        }
        let Some(ActionData::SetTextSelection(selection)) = &event.data else {
            return;
        };
        let (fonts, layouts) = ctx.text_contexts();
        let mut driver = self.editor.driver(fonts, layouts);
        self.runs
            .select_from_access_selection(&mut driver, selection);
        self.acted(ctx, false);
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if let Update::FocusChanged(focused) = event {
            self.focused = *focused;
            self.place();
        }
        let gone = matches!(
            event,
            Update::FocusChanged(false)
                | Update::DisabledChanged(true)
                | Update::StashedChanged(true)
        );
        if gone && self.lent.is_some() {
            ctx.mutate_self_later(|mut text| Self::take_back(&mut text.downcast()));
        }
        match event {
            Update::FontsChanged => {
                // Asking for the styles is what has the editor lay the text out anew.
                let _ = self.editor.edit_styles();
                ctx.request_layout();
            }
            Update::FocusChanged(true) => {
                self.lit = true;
                if ctx.is_window_focused() {
                    self.blink(ctx.now());
                    ctx.set_timer(BLINKER, BLINK);
                }
                ctx.request_render();
            }
            Update::FocusChanged(false) | Update::DisabledChanged(_) => {
                self.history.open = None;
                self.until = None;
                ctx.cancel_timer(BLINKER);
                ctx.request_render();
            }
            // The last blink leaves the caret lit.
            Update::TimerFired(BLINKER) if ctx.is_window_focused() && ctx.is_focus_target() => {
                let Some(until) = self.until else { return };
                let left = until.saturating_duration_since(ctx.now());
                let lit = left.is_zero() || !self.lit;
                if self.lit != lit {
                    self.lit = lit;
                    ctx.request_paint_only();
                }
                if left.is_zero() {
                    self.until = None;
                } else {
                    ctx.set_timer(BLINKER, BLINK.min(left));
                }
            }
            _ => {}
        }
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let space = match (axis, len_req) {
            (Axis::Horizontal, LenReq::MinContent) => Some(Length::ZERO),
            (Axis::Horizontal, LenReq::MaxContent) => None,
            (Axis::Horizontal, LenReq::FitContent(space)) => Some(space),
            (Axis::Vertical, LenReq::MinContent) => cross_length.or(Some(Length::ZERO)),
            (Axis::Vertical, _) => cross_length,
        };
        let asked = space.and_then(|space| self.breaks_at(space.get()));
        // Measured at another width, the text goes back to the one it is laid out in.
        let stands = self.width;
        self.set_width(asked);
        let (fonts, layouts) = ctx.text_contexts();
        let layout = self.editor.layout(fonts, layouts);
        let length = match axis {
            Axis::Horizontal => asked.unwrap_or(layout.full_width()),
            Axis::Vertical => layout.height(),
        };
        if stands != asked {
            self.set_width(stands);
            self.editor.refresh_layout(fonts, layouts);
        }
        f64::from(length).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        self.set_width(self.breaks_at(size.width));
        self.seen = self.editor.generation();
        let (fonts, layouts) = ctx.text_contexts();
        let layout = self.editor.layout(fonts, layouts);
        let baseline = |line: usize| {
            let line = layout.get(line)?;
            Some(f64::from(line.metrics().baseline))
        };
        let ends = baseline(0).zip(baseline(layout.len().saturating_sub(1)));
        match ends {
            Some((first, last)) => ctx.set_baselines(first, last),
            None => ctx.clear_baselines(),
        }
        self.room = size.width;
        self.place();
        // What is out of the field at its sides is not drawn over the box; letters may reach out of
        // their line.
        if self.long {
            ctx.set_clip_path(size.to_rect().inflate(0.0, size.height));
        } else {
            ctx.clear_clip_path();
        }
        ctx.set_ime_area(self.composed_at());
    }

    /// By now the text is laid out and its place in the window is known.
    fn compose(&mut self, ctx: &mut ComposeCtx<'_>) {
        if !take(&mut self.tells) {
            return;
        }
        ctx.mutate_self_later(|mut text| {
            let mut text = text.downcast::<TextEdit>();
            let Some(caret) = text.widget.caret() else {
                return;
            };
            let line = (text.ctx.window_transform()).transform_rect_bbox(caret - text.widget.by());
            let many = !matches!(text.widget.newline, InsertNewline::Never);
            text.ctx
                .submit_untyped_action(Box::new(Caret { line, many }));
        });
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        if self.editor.try_layout().is_none() {
            let (fonts, layouts) = ctx.text_contexts();
            self.editor.refresh_layout(fonts, layouts);
        }
        if ctx.is_focus_target() {
            let front = ctx.is_window_focused();
            let ground = if front {
                theme::ACCENT_COLOR
            } else {
                theme::DISABLED_TEXT_COLOR
            };
            for (part, _) in self.editor.selection_geometry() {
                let part = bounding_box_to_rect(part) - self.by();
                painter.fill(part, ground).draw();
            }
            if let Some(caret) = self.caret().filter(|_| self.lit && front) {
                painter.fill(caret - self.by(), theme::TEXT_COLOR).draw();
            }
        }
        let ink = ink(ctx.is_disabled());
        if let Some(layout) = self.editor.try_layout() {
            let at = Affine::translate(-self.by());
            render_text(painter, at, layout, &[ink.into()], true);
        }
    }

    fn get_cursor(&self, _ctx: &QueryCtx<'_>, _pos: Point) -> CursorIcon {
        CursorIcon::Text
    }

    fn accessibility_role(&self) -> Role {
        match self.newline {
            InsertNewline::Never => Role::TextInput,
            _ => Role::MultilineTextInput,
        }
    }

    fn accessibility(
        &mut self,
        ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        if !self.placeholder.is_empty() {
            node.set_placeholder(self.placeholder.to_string());
        }
        if !self.name.is_empty() {
            node.set_label(self.name.clone());
        }
        let ink = ink(ctx.is_disabled());
        let at = ctx.border_box_translation() - self.by();
        // Nothing comes back only where the text is not laid out, and it always is by now.
        let _ = self.runs.build_nodes(
            &self.editor,
            ctx.tree_update(),
            node,
            AccessCtx::next_node_id,
            at.x,
            at.y,
            |node, style| set_accesskit_brush_properties(node, style, &[ink.into()]),
        );
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("TextEdit", id = id.trace())
    }

    fn get_debug_text(&self) -> Option<String> {
        Some(self.editor.text().chars().take(100).collect())
    }
}

/// Puts a text on the clipboard by the toolkit's signal, as [`crate::app`]'s `copy` does. Under Wayland,
/// where that signal is of no use, the key never comes here: the window takes it
/// ([`crate::clipboard::asked`]).
#[allow(clippy::disallowed_methods)]
fn copy(ctx: &mut EventCtx<'_>, text: String) {
    ctx.set_clipboard(text);
}

fn ink(disabled: bool) -> Color {
    if disabled {
        theme::DISABLED_TEXT_COLOR
    } else {
        theme::TEXT_COLOR
    }
}

/// The box of a [`TextEdit`]: its ground and border, white while the text has the focus, and the
/// gray words while it is empty.
pub(crate) struct TextBox {
    text: WidgetPod<TextEdit>,
    words: WidgetPod<Label>,
    said: ArcStr,
    /// Nothing is drawn outside the padding's inner edge.
    clip: bool,
}

/// The gray words of an empty field.
fn words(words: ArcStr) -> WidgetPod<Label> {
    let label = Label::new(words).accessibility_hidden(true).prepare();
    label
        .with_props((
            LineBreaking::Clip,
            ContentColor::new(theme::PLACEHOLDER_COLOR),
        ))
        .to_pod()
}

impl TextBox {
    pub(crate) fn new(text: NewWidget<TextEdit>) -> TextBox {
        TextBox {
            text: text.to_pod(),
            words: words("".into()),
            said: "".into(),
            clip: false,
        }
    }

    /// Shows `said` in gray while the field is empty.
    pub(crate) fn with_placeholder(mut self, said: impl Into<ArcStr>) -> Self {
        let said = said.into();
        self.words = words(said.clone());
        self.said = said;
        self
    }

    pub(crate) fn with_clip(mut self, clip: bool) -> Self {
        self.clip = clip;
        self
    }

    /// The box with the toolkit's padding.
    pub(crate) fn boxed(self) -> NewWidget<TextBox> {
        self.padded(Padding::from_vh(AROUND.0.px(), AROUND.1.px()))
    }

    /// The box with a `padding` of its own.
    pub(crate) fn padded(self, padding: Padding) -> NewWidget<TextBox> {
        NewWidget::new(self).with_props((padding, border()))
    }

    pub(crate) fn text_mut<'t>(this: &'t mut WidgetMut<'_, Self>) -> WidgetMut<'t, TextEdit> {
        this.ctx.get_mut(&mut this.widget.text)
    }

    pub(crate) fn set_placeholder(this: &mut WidgetMut<'_, Self>, said: impl Into<ArcStr>) {
        let said = said.into();
        this.widget.said = said.clone();
        Label::set_text(&mut this.ctx.get_mut(&mut this.widget.words), said.clone());
        TextEdit::set_placeholder(&mut Self::text_mut(this), said);
    }
}

fn border() -> BorderWidth {
    BorderWidth {
        width: theme::BORDER_WIDTH,
    }
}

impl Widget for TextBox {
    type Action = NoAction;

    /// A press on the padding is the text's too.
    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let PointerEvent::Down(down) = event else {
            return;
        };
        if right_press(down) {
            let at = ctx.to_window(ctx.local_position(down.state.position));
            ctx.set_focus(self.text.id());
            ctx.mutate_later(self.text.id(), move |mut text| {
                TextEdit::right_pressed(&mut text.downcast(), at);
            });
            ctx.set_handled();
        } else if matches!(down.button, None | Some(PointerButton::Primary)) {
            ctx.set_focus(self.text.id());
        }
    }

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        _source: WidgetId,
    ) {
        in_view(ctx, action);
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.text);
        ctx.register_child(&mut self.words);
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::WidgetAdded => ctx.mutate_self_later(|mut this| {
                let mut this = this.downcast::<Self>();
                let said = this.widget.said.clone();
                TextEdit::set_placeholder(&mut Self::text_mut(&mut this), said);
            }),
            Update::ChildFocusChanged(_) => ctx.request_pre_paint(),
            _ => {}
        }
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        if let LenReq::FitContent(space) = len_req {
            return space;
        }
        let around = LayoutSize::maybe(axis.cross(), cross_length);
        ctx.compute_length(&mut self.text, len_req.into(), around, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.text, size);
        ctx.place_child(&mut self.text, Point::ORIGIN);
        ctx.derive_baselines(&self.text);
        let empty = (ctx.get_raw(&mut self.text).0.editor.raw_text()).is_empty();
        ctx.set_stashed(&mut self.words, !empty);
        if empty {
            ctx.run_layout(&mut self.words, size);
            ctx.place_child(&mut self.words, Point::ORIGIN);
        }
        if self.clip {
            ctx.set_clip_path(size.to_rect());
        }
    }

    fn pre_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let edge = ctx.border_box();
        let corners = CornerRadius {
            radius: CORNERS.px(),
        };
        let line = if ctx.has_focus_target() {
            theme::FOCUS_COLOR
        } else {
            theme::ZYNC_600
        };
        let ground = Background::Color(theme::TEXT_BACKGROUND_COLOR);
        paint_background(painter, edge, &ground, &border(), &corners);
        paint_border(
            painter,
            edge,
            &BorderColor { color: line },
            &border(),
            &corners,
        );
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.text.id(), self.words.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("TextBox", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_view_commands::Platform;
    use masonry::accesskit::{
        Action, ActionData, ActionRequest, TextPosition, TextSelection, TreeId,
    };
    use masonry::core::keyboard::{Code, Key, KeyState, NamedKey};
    use masonry::core::{
        FromDynWidget, Ime, KeyboardEvent, Modifiers, NewWidget, PointerButton, PointerButtonEvent,
        PointerEvent, PointerInfo, PointerState, PointerType, PointerUpdate, TextEvent, Widget,
        WidgetTag,
    };
    use masonry::dpi::PhysicalPosition;
    use masonry::widgets::{InsertNewline, TextAction, TextArea, TextInput};
    use masonry_testing::{TestHarness, TestHarnessParams};

    use masonry::TextAlign;
    use masonry::kurbo::Point;

    use super::{Borrower, State, TextBox, TextEdit};
    use crate::keys::{Edit, TextMenu};
    use crate::menu::open_on_text;
    use crate::testing::default_property_set;
    use crate::widgets::tool_menu::ToolMenu;

    const PRIMARY: Modifiers = if cfg!(target_os = "macos") {
        Modifiers::META
    } else {
        Modifiers::CONTROL
    };

    /// One thing done to a field.
    #[derive(Clone, Debug)]
    enum Do {
        /// A character typed, a named key, with what is held.
        Key(Key, Modifiers),
        /// A press at a place in the window, of so many clicks, with what is held; a move; a release.
        Press(f64, f64, u8, Modifiers),
        Move(f64, f64),
        Release,
        Compose(Ime),
        Paste(&'static str),
        /// A screen reader selects from one letter to another in the first run.
        Select(usize, usize),
        Window(bool),
    }

    fn pressed(key: Key, held: Modifiers) -> TextEvent {
        // An open menu reads the key's place.
        let code = match key {
            Key::Named(NamedKey::ArrowDown) => Code::ArrowDown,
            Key::Named(NamedKey::Enter) => Code::Enter,
            Key::Named(NamedKey::Escape) => Code::Escape,
            _ => Code::Unidentified,
        };
        TextEvent::Keyboard(KeyboardEvent {
            state: KeyState::Down,
            key,
            code,
            modifiers: held,
            ..KeyboardEvent::default()
        })
    }

    fn mouse(at: (f64, f64), count: u8, held: Modifiers) -> (PointerInfo, PointerState) {
        let pointer = PointerInfo {
            pointer_id: Some(masonry::core::PointerId::PRIMARY),
            persistent_device_id: None,
            pointer_type: PointerType::Mouse,
        };
        let state = PointerState {
            position: PhysicalPosition::new(at.0, at.1),
            count,
            modifiers: held,
            ..PointerState::default()
        };
        (pointer, state)
    }

    /// A field in its bench and what of it is compared.
    struct Bench<W: Widget> {
        harness: TestHarness<W>,
        text: WidgetTag<dyn Widget>,
        at: (f64, f64),
    }

    impl<W: Widget + FromDynWidget> Bench<W> {
        fn of(field: NewWidget<W>) -> Bench<W> {
            let params = TestHarnessParams::size_and_padding((160, 90), 4);
            let mut harness = TestHarness::create_with(default_property_set(), field, params);
            let first = harness.root_widget().children()[0].id();
            let text = harness.make_dyn_tag_for_widget(first);
            harness.focus_on(text);
            Bench {
                harness,
                text,
                at: (0.0, 0.0),
            }
        }

        fn run(&mut self, act: &Do) {
            let button = Some(PointerButton::Primary);
            match act.clone() {
                Do::Key(key, held) => {
                    self.harness.process_text_event(pressed(key, held));
                }
                Do::Press(x, y, count, held) => {
                    self.at = (x, y);
                    let (pointer, state) = mouse(self.at, count, held);
                    let down = PointerButtonEvent {
                        pointer,
                        button,
                        state,
                    };
                    self.harness.process_pointer_event(PointerEvent::Down(down));
                }
                Do::Move(x, y) => {
                    self.at = (x, y);
                    let (pointer, current) = mouse(self.at, 1, Modifiers::empty());
                    let moved = PointerUpdate {
                        pointer,
                        current,
                        coalesced: vec![],
                        predicted: vec![],
                    };
                    self.harness
                        .process_pointer_event(PointerEvent::Move(moved));
                }
                Do::Release => {
                    let (pointer, state) = mouse(self.at, 1, Modifiers::empty());
                    let up = PointerButtonEvent {
                        pointer,
                        button,
                        state,
                    };
                    self.harness.process_pointer_event(PointerEvent::Up(up));
                }
                Do::Compose(ime) => {
                    self.harness.process_text_event(TextEvent::Ime(ime));
                }
                Do::Paste(text) => {
                    let paste = TextEvent::ClipboardPaste(text.to_string());
                    self.harness.process_text_event(paste);
                }
                Do::Select(from, to) => {
                    let node = self
                        .harness
                        .access_node(self.text)
                        .expect("the text's node");
                    let run = node.data().children()[0];
                    let at = |character_index| TextPosition {
                        node: run,
                        character_index,
                    };
                    let selection = TextSelection {
                        anchor: at(from),
                        focus: at(to),
                    };
                    let target_node = self.harness.get_widget(self.text).id().to_raw().into();
                    self.harness.process_access_event(ActionRequest {
                        action: Action::SetTextSelection,
                        target_tree: TreeId::ROOT,
                        target_node,
                        data: Some(ActionData::SetTextSelection(selection)),
                    });
                }
                Do::Window(focused) => {
                    let event = TextEvent::WindowFocusChange(focused);
                    self.harness.process_text_event(event);
                }
            }
        }

        /// The text and the actions said, what Primary+C copies, the text's node with its runs and
        /// where an input method is to stand. The ids of a tree are named by their order in it.
        fn seen(&mut self) -> [String; 4] {
            let mut said = Vec::new();
            // Ours tells where its caret stands besides.
            while let Some((action, _)) = self.harness.pop_action_erased() {
                said.extend(
                    action
                        .downcast_ref::<TextAction>()
                        .map(|act| format!("{act:?}")),
                );
            }
            let _ = self.harness.redraw();
            let node = self
                .harness
                .access_node(self.text)
                .expect("the text's node");
            let own = self.harness.get_widget(self.text).id().to_raw();
            let mut ids = vec![masonry::accesskit::NodeId::from(own)];
            ids.extend(node.data().children());
            let mut whole = format!("{:?}", node.data());
            for child in node.children() {
                whole.push_str(&format!("\n{:?}", child.data()));
            }
            for (at, id) in ids.iter().enumerate() {
                for end in [",", "]", " "] {
                    whole = whole.replace(&format!("{id:?}{end}"), &format!("id {at}{end}"));
                }
            }
            let at = format!("{:?}", self.harness.ime_rect());
            // Copied last: the key itself lights the caret.
            self.run(&Do::Key(Key::Character("c".into()), PRIMARY));
            let copied = self.harness.clipboard_contents();
            [format!("{said:?}"), copied, whole, at]
        }
    }

    /// The same events, given to the toolkit's text and to ours, leave the same text, the same
    /// selection, the same node and the same place for an input method. Each case is a branch of
    /// what a field does; the text is Latin and of two bytes a letter.
    #[test]
    fn our_text_does_what_the_toolkits_did() {
        use NamedKey::{
            ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Backspace, Delete, End, Enter, Escape, Home,
        };
        let none = Modifiers::empty();
        let shift = Modifiers::SHIFT;
        let named = |key: NamedKey, held| Do::Key(Key::Named(key), held);
        let typed = |text: &str, held| Do::Key(Key::Character(text.into()), held);
        let arrows = [ArrowLeft, ArrowRight, ArrowUp, ArrowDown];
        // On a Mac the toolkit's text goes by a word with Command, ours by the system's keys:
        // those cases are compared on the other systems alone.
        let apart = |held: Modifiers| cfg!(target_os = "macos") && held.contains(PRIMARY);
        let mut cases = Vec::new();
        for held in [none, shift, PRIMARY, PRIMARY | shift] {
            let arrows = arrows.into_iter().filter(|_| !apart(held));
            let moves: Vec<_> = arrows.chain([Home, End]).collect();
            // From the text's end and from its middle.
            let moves: Vec<_> = moves.iter().map(|key| named(*key, held)).collect();
            cases.push(moves.clone());
            let middle = [Do::Press(40.0, 14.0, 1, none), Do::Release];
            cases.push([&middle[..], &moves].concat());
        }
        for key in [Backspace, Delete] {
            for held in [none, PRIMARY].into_iter().filter(|held| !apart(*held)) {
                let at = Do::Press(40.0, 14.0, 1, none);
                cases.push(vec![at, named(key, held), named(key, held)]);
                cases.push(vec![
                    typed("a", PRIMARY),
                    named(key, held),
                    named(key, held),
                ]);
            }
        }
        for held in [none, shift] {
            cases.push(vec![named(ArrowLeft, none), named(Enter, held)]);
        }
        cases.push(vec![
            typed("д", none),
            typed(" ", none),
            typed("a", PRIMARY),
            typed("A", PRIMARY | shift),
            typed("A", PRIMARY),
            typed("z", none),
            named(Escape, none),
        ]);
        cases.push(vec![
            named(Home, shift),
            typed("x", PRIMARY),
            typed("x", PRIMARY),
            Do::Paste("вставка"),
            Do::Paste(""),
        ]);
        cases.push(vec![
            Do::Press(40.0, 14.0, 2, none),
            Do::Release,
            Do::Press(40.0, 14.0, 3, none),
            Do::Release,
            Do::Press(20.0, 14.0, 1, none),
            Do::Move(60.0, 14.0),
            Do::Move(10.0, 30.0),
            Do::Release,
            Do::Move(90.0, 14.0),
            Do::Press(70.0, 14.0, 1, shift),
            Do::Release,
            Do::Window(false),
            Do::Window(true),
        ]);
        let preedit = |text: &str, at| Do::Compose(Ime::Preedit(text.to_string(), at));
        cases.push(vec![
            named(ArrowLeft, shift),
            Do::Compose(Ime::Enabled),
            preedit("に", Some((3, 3))),
            // While a text is composed, the keys and the pointer are the input method's.
            named(Backspace, none),
            Do::Press(20.0, 14.0, 1, none),
            Do::Release,
            preedit("にほ", None),
            preedit("", None),
            Do::Compose(Ime::Commit("日本".to_string())),
            preedit("に", Some((0, 3))),
            Do::Compose(Ime::Disabled),
        ]);
        cases.push(vec![Do::Select(1, 3), Do::Select(3, 0)]);

        for newline in [
            InsertNewline::Never,
            InsertNewline::OnShiftEnter,
            InsertNewline::OnEnter,
        ] {
            let text = match newline {
                InsertNewline::Never => "one дваж(2) four",
                _ => "one дваж(2) four five six seven\nnine",
            };
            for case in &cases {
                let area = TextArea::new_editable(text).with_insert_newline(newline);
                let theirs =
                    TextInput::from_text_area(NewWidget::new(area)).with_placeholder("Say");
                let mut theirs = Bench::of(NewWidget::new(theirs));
                let area = TextEdit::new(text).with_insert_newline(newline);
                let ours = TextBox::new(NewWidget::new(area)).with_placeholder("Say");
                let mut ours = Bench::of(ours.boxed());
                assert_eq!(ours.seen(), theirs.seen(), "{newline:?} before {case:?}");
                for (at, act) in case.iter().enumerate() {
                    ours.run(act);
                    theirs.run(act);
                    let done = &case[..=at];
                    assert_eq!(ours.seen(), theirs.seen(), "{newline:?} after {done:?}");
                }
            }
        }
    }

    const KEYS: &str = "one two\nthree four\nfive six";

    /// The text and the selection of a field of `platform` with [`KEYS`], selected `from` one byte to
    /// another, after `keys`.
    fn keyed(platform: Platform, from: (usize, usize), keys: &[(Key, Modifiers)]) -> State {
        keyed_in(KEYS, platform, from, keys)
    }

    /// [`keyed`] with `text` in the field.
    fn keyed_in(
        text: &str,
        platform: Platform,
        from: (usize, usize),
        keys: &[(Key, Modifiers)],
    ) -> State {
        let area = TextEdit::new(text).on(platform);
        let mut bench = Bench::of(TextBox::new(NewWidget::new(area)).boxed());
        bench.harness.edit_root_widget(|mut field| {
            TextEdit::select_byte_range(&mut TextBox::text_mut(&mut field), from.0, from.1);
        });
        for (key, held) in keys {
            bench.run(&Do::Key(key.clone(), *held));
        }
        let text = bench.harness.get_widget(bench.text);
        text.downcast::<TextEdit>().expect("our text").state()
    }

    /// On a Mac a text moves and deletes by the system's keys, from the caret in the word
    /// "four"; the system is a value, so this runs on any.
    #[test]
    fn a_mac_s_keys_move_and_delete_as_the_system_s() {
        use NamedKey::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Backspace, Delete, End, Home};
        use Platform::{MacOs, Windows};
        let (none, shift) = (Modifiers::empty(), Modifiers::SHIFT);
        let (option, command) = (Modifiers::ALT, Modifiers::META);
        let at = (16, 16);
        let one = |platform, key, held| keyed(platform, at, &[(Key::Named(key), held)]).at;
        // Ctrl+Right of the other systems goes by a word too.
        let word_end = one(Windows, ArrowRight, Modifiers::CONTROL).1;
        assert!(word_end >= 18, "{word_end}");
        for held in [none, shift] {
            for (key, with, to) in [
                (ArrowLeft, option, 14),
                (ArrowRight, option, word_end),
                (ArrowLeft, command, 8),
                (ArrowRight, command, 18),
                (ArrowUp, command, 0),
                (ArrowDown, command, KEYS.len()),
                (ArrowUp, option, 8),
                (ArrowDown, option, 18),
                (Home, none, 8),
                (End, none, 18),
                (Home, command, 0),
                (End, command, KEYS.len()),
            ] {
                let from = if held == shift { 16 } else { to };
                let got = one(MacOs, key, with | held);
                assert_eq!(got, (from, to), "{key:?} {:?}", with | held);
            }
        }
        // A deleting key: what is left of the text and where the caret stands.
        let gone = |platform, from: (usize, usize), key, held| {
            let state = keyed(platform, from, &[(Key::Named(key), held)]);
            (state.text, state.at)
        };
        let without = |from: usize, to: usize| {
            let text = [&KEYS[..from], &KEYS[to..]].concat();
            (text, (from, from))
        };
        assert_eq!(gone(MacOs, at, Backspace, option), without(14, 16));
        assert_eq!(gone(MacOs, at, Delete, option), without(16, 18));
        assert_eq!(gone(MacOs, at, Backspace, command), without(8, 16));
        assert_eq!(gone(MacOs, at, Delete, command), without(16, 17));
        for key in [Backspace, Delete] {
            for held in [option, command] {
                let got = gone(MacOs, (9, 11), key, held);
                assert_eq!(got, without(9, 11), "{key:?} {held:?}");
            }
        }
        // A line the field wraps: once at its start, Command+Backspace leaves the line above.
        let long = "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk";
        let back = (Key::Named(Backspace), command);
        let once = keyed_in(long, MacOs, (40, 40), std::slice::from_ref(&back));
        assert!(once.at.1 > 0 && once.at.1 < 40, "{once:?}");
        let twice = keyed_in(long, MacOs, (40, 40), &[back.clone(), back]);
        assert_eq!(twice, once);
    }

    /// Windows and Linux go by a word with Ctrl and to the ends of the text with Ctrl+Home and
    /// Ctrl+End; the Mac's Option and Command change nothing there.
    #[test]
    fn windows_and_linux_go_by_ctrl() {
        use NamedKey::{ArrowLeft, ArrowUp, Backspace, End, Home};
        let ctrl = Modifiers::CONTROL;
        for platform in [Platform::Windows, Platform::Linux] {
            for (key, held, to) in [
                (ArrowLeft, ctrl, 14),
                (ArrowLeft, Modifiers::ALT, 15),
                (ArrowLeft, Modifiers::META, 15),
                (Home, ctrl, 0),
                (End, ctrl, KEYS.len()),
            ] {
                let got = keyed(platform, (16, 16), &[(Key::Named(key), held)]).at;
                assert_eq!(got, (to, to), "{platform:?} {key:?} {held:?}");
            }
            let up = |held| keyed(platform, (16, 16), &[(Key::Named(ArrowUp), held)]).at;
            assert_eq!(up(ctrl), up(Modifiers::empty()), "{platform:?}");
            let got = keyed(platform, (16, 16), &[(Key::Named(Backspace), ctrl)]);
            assert_eq!(got.text, "one two\nthree ur\nfive six", "{platform:?}");
        }
    }

    /// A field of `platform` with `text` in it, the caret at the byte `at`.
    fn field_at(text: &str, platform: Platform, at: usize) -> Bench<TextBox> {
        field_of(TextEdit::new(text).on(platform), (at, at))
    }

    /// The field with `area` in it, selected `from` one byte to another.
    fn field_of(area: TextEdit, from: (usize, usize)) -> Bench<TextBox> {
        let mut bench = Bench::of(TextBox::new(NewWidget::new(area)).boxed());
        bench.harness.edit_root_widget(|mut field| {
            TextEdit::select_byte_range(&mut TextBox::text_mut(&mut field), from.0, from.1);
        });
        bench
    }

    /// The selection's two ends after the key.
    fn after(bench: &mut Bench<TextBox>, key: NamedKey, held: Modifiers) -> (usize, usize) {
        bench.run(&Do::Key(Key::Named(key), held));
        let text = bench.harness.get_widget(bench.text);
        text.downcast::<TextEdit>().expect("our text").state().at
    }

    const SYSTEMS: [Platform; 3] = [Platform::MacOs, Platform::Windows, Platform::Linux];

    /// Two words, two lines, a line the field wraps into several rows, Cyrillic, an emoji of several
    /// code points, and an empty line between two others.
    const TEXTS: [&str; 6] = [
        "one two",
        "one two\nthree",
        "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk",
        "первое второе третье четвёртое пятое шестое седьмое",
        "a \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} b \u{1F1EB}\u{1F1F7}",
        "one two\n\nthree",
    ];

    /// every press of Left, Right or by a word moves the caret in the text, on every system,
    /// also where the field wraps a line; at an end of the text it does nothing.
    #[test]
    fn a_press_moves_the_caret_over_a_wrap() {
        use NamedKey::{ArrowLeft, ArrowRight};
        for platform in SYSTEMS {
            let word = if platform == Platform::MacOs {
                Modifiers::ALT
            } else {
                Modifiers::CONTROL
            };
            for text in TEXTS {
                for held in [
                    Modifiers::empty(),
                    Modifiers::SHIFT,
                    word,
                    word | Modifiers::SHIFT,
                ] {
                    let mut bench = field_at(text, platform, 0);
                    for (key, start, end) in
                        [(ArrowRight, 0, text.len()), (ArrowLeft, text.len(), 0)]
                    {
                        let (_, mut at) = after(&mut bench, NamedKey::Shift, held);
                        assert_eq!(at, start, "{platform:?} {held:?} {text:?}");
                        // No more presses than there are places.
                        for _ in 0..text.len() {
                            let (_, now) = after(&mut bench, key, held);
                            let moved = if end > start { now > at } else { now < at };
                            assert!(
                                moved || (at == end && now == at),
                                "{platform:?} {key:?} {held:?} {text:?}: {at} then {now}"
                            );
                            at = now;
                        }
                        assert_eq!(at, end, "{platform:?} {key:?} {held:?} {text:?}");
                    }
                }
            }
            // A selection collapses to its end, with no step more.
            let mut bench = field_of(TextEdit::new(TEXTS[2]).on(platform), (5, 30));
            let left = after(&mut bench, ArrowLeft, Modifiers::empty());
            assert_eq!(left, (5, 5), "{platform:?}");
        }
    }

    /// on a Mac a line break counts as a space for a move by a word, with Shift too.
    #[test]
    fn a_mac_s_word_goes_over_a_line_break() {
        use NamedKey::{ArrowLeft, ArrowRight};
        let text = "one two  \n\n  три четыре\nfive";
        let find = |word: &str| text.find(word).expect("a word of the text");
        let end_of = |word: &str| find(word) + word.len();
        let line = |word: &str| text[..find(word)].rfind('\n').expect("a line") + 1;
        // From the start of a line, and from among the blanks around the break, Left goes to the
        // start of the last word above; from the end, Right goes to the end of the first one below.
        for (key, from, to) in [
            (ArrowLeft, line("три"), find("two")),
            (ArrowLeft, find("три"), find("two")),
            (ArrowLeft, line("five"), find("четыре")),
            (ArrowRight, end_of("two"), end_of("три")),
            (ArrowRight, end_of("two") + 1, end_of("три")),
            (ArrowRight, end_of("четыре"), end_of("five")),
        ] {
            for held in [Modifiers::ALT, Modifiers::ALT | Modifiers::SHIFT] {
                let mut bench = field_at(text, Platform::MacOs, from);
                let got = after(&mut bench, key, held);
                let anchor = if held.shift() { from } else { to };
                assert_eq!(got, (anchor, to), "{key:?} {held:?} from {from}");
            }
        }
        // Right to left the toolkit's own step stays, the one Ctrl takes on Windows.
        let hebrew = "\u{5D0}\u{5D1} \u{5D2}\u{5D3}\n\u{5D4}\u{5D5} \u{5D6}\u{5D7}\n\u{5D8}\u{5D9} \u{5DA}\u{5DB}";
        let broken = hebrew.find('\n').expect("a break");
        for (key, from) in [(ArrowLeft, broken + 1), (ArrowRight, broken)] {
            let [mac, windows] = [
                (Platform::MacOs, Modifiers::ALT),
                (Platform::Windows, Modifiers::CONTROL),
            ]
            .map(|(platform, held)| after(&mut field_at(hebrew, platform, from), key, held));
            assert_eq!(mac, windows, "{key:?} from {from}");
        }
        // Windows keeps its own: Ctrl+Left stops at the end of the line above.
        let mut bench = field_at(text, Platform::Windows, line("five"));
        let (_, at) = after(&mut bench, ArrowLeft, Modifiers::CONTROL);
        assert!(at >= end_of("четыре"), "{at}");
    }

    /// a Mac's Option+Forward Delete deletes to the end of the word; the blanks and breaks
    /// before it go with it, those after it stay. The others' Ctrl+Delete takes the blanks after.
    #[test]
    fn a_mac_deletes_ahead_to_the_end_of_the_word() {
        // The selection is between the marks `<` and `>`, the caret a `|` with none.
        let deleted = |marked: &str, platform, held| {
            let from = marked.find(['|', '<']).expect("a mark");
            let text = marked.replace(['|', '<', '>'], "");
            let to = marked.find('>').map_or(from, |to| to - 1);
            let mut bench = field_of(TextEdit::new(&text).on(platform), (from, to));
            bench.run(&Do::Key(Key::Named(NamedKey::Delete), held));
            let widget = bench.harness.get_widget(bench.text);
            let state = widget.downcast::<TextEdit>().expect("our text").state();
            let mut now = state.text;
            now.insert(state.at.1, '|');
            now
        };
        for (marked, left) in [
            ("eps|ilon zeta", "eps| zeta"),
            ("epsilon| zeta", "epsilon|"),
            ("one two|\nthree four", "one two| four"),
            ("one|  \n\n  два три", "one| три"),
            ("одно дв|а три", "одно дв| три"),
            ("a| \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} b", "a| b"),
            ("o<ne tw>o three", "o|o three"),
            ("one two|", "one two|"),
        ] {
            let got = deleted(marked, Platform::MacOs, Modifiers::ALT);
            assert_eq!(got, left, "{marked:?}");
        }
        for platform in [Platform::Windows, Platform::Linux] {
            let got = deleted("eps|ilon zeta", platform, Modifiers::CONTROL);
            assert_eq!(got, "eps|zeta", "{platform:?}");
        }
    }

    /// a Mac's Option+Up and Option+Down go by paragraphs, a wrapped row being none. In a
    /// field of one line, as a number's or one with a list, and on the other systems, they do what Up
    /// and Down do.
    #[test]
    fn a_mac_s_option_up_and_down_go_by_paragraphs() {
        use NamedKey::{ArrowDown, ArrowUp};
        let long = "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk";
        let text = format!("one\n\n{long}\nпять");
        let start = text.find(long).expect("the long line");
        let end = start + long.len();
        let option = Modifiers::ALT;
        for held in [option, option | Modifiers::SHIFT] {
            let from = start + 30;
            let mut bench = field_at(&text, Platform::MacOs, from);
            // The paragraph's start, the empty line above, the first; the same way down.
            for (key, to) in [
                (ArrowUp, start),
                (ArrowUp, 4),
                (ArrowUp, 0),
                (ArrowUp, 0),
                (ArrowDown, 3),
                (ArrowDown, 4),
                (ArrowDown, end),
                (ArrowDown, text.len()),
                (ArrowDown, text.len()),
            ] {
                let got = after(&mut bench, key, held);
                let anchor = if held.shift() { from } else { to };
                assert_eq!(got, (anchor, to), "{key:?} {held:?}");
            }
        }
        // A CR LF, as a paste may bring, is one break.
        let pasted = "one\r\ntwo\r\n\r\nfour";
        let mut bench = field_at(pasted, Platform::MacOs, 0);
        for (key, to) in [
            (ArrowDown, 3),
            (ArrowDown, 8),
            (ArrowDown, 10),
            (ArrowDown, pasted.len()),
            (ArrowUp, 12),
            (ArrowUp, 10),
            (ArrowUp, 5),
            (ArrowUp, 0),
        ] {
            assert_eq!(after(&mut bench, key, option), (to, to), "{key:?} {to}");
        }
        // Elsewhere the keys are the plain arrows'.
        let from = start + 30;
        let one_line = || TextEdit::new(long).with_word_wrap(false);
        let wrapped = || TextEdit::new(&text);
        for key in [ArrowUp, ArrowDown] {
            let both = |area: &dyn Fn() -> TextEdit, platform, from| {
                [Modifiers::ALT, Modifiers::empty()].map(|held| {
                    let mut bench = field_of(area().on(platform), (from, from));
                    after(&mut bench, key, held)
                })
            };
            let [with, plain] = both(&one_line, Platform::MacOs, 30);
            assert_eq!(with, plain, "{key:?}");
            for platform in [Platform::Windows, Platform::Linux] {
                let [with, plain] = both(&wrapped, platform, from);
                assert_eq!(with, plain, "{platform:?} {key:?}");
            }
        }
    }

    /// A letter a Mac's layout types with Option is typed.
    #[test]
    fn a_letter_with_option_is_typed() {
        for typed in ["∂", "a"] {
            let key = Key::Character(typed.into());
            let got = keyed(Platform::MacOs, (16, 16), &[(key, Modifiers::ALT)]);
            let text = [&KEYS[..16], typed, &KEYS[16..]].concat();
            assert_eq!(got.text, text);
        }
    }

    /// Option+Backspace and Command+Backspace are one run of deletions, taken back and brought again.
    #[test]
    fn deletions_by_word_and_line_are_undone() {
        let back = || Key::Named(NamedKey::Backspace);
        let z = |typed: &str| Key::Character(typed.into());
        let command = Modifiers::META;
        let end = (KEYS.len(), KEYS.len());
        let mut keys = vec![(back(), Modifiers::ALT), (back(), command)];
        let after = |keys: &[_]| keyed(Platform::MacOs, end, keys).text;
        assert_eq!(after(&keys[..1]), "one two\nthree four\nfive ");
        assert_eq!(after(&keys), "one two\nthree four\n");
        keys.push((z("z"), command));
        assert_eq!(after(&keys), KEYS);
        keys.push((z("Z"), command | Modifiers::SHIFT));
        assert_eq!(after(&keys), "one two\nthree four\n");
    }

    /// A letter typed at `text`'s field.
    fn letter(typed: &str) -> Do {
        Do::Key(Key::Character(typed.into()), Modifiers::empty())
    }

    /// What is done to a text is taken back step by step, each time to the text and the selection as
    /// they were before the step, and brought again. Every case names the texts between its steps.
    #[test]
    fn a_text_is_undone_by_steps() {
        use NamedKey::{ArrowLeft, Backspace, Delete, End, Home};
        let none = Modifiers::empty();
        let shift = Modifiers::SHIFT;
        let named = |key: NamedKey, held| Do::Key(Key::Named(key), held);
        let typed =
            |text: &str| -> Vec<Do> { text.chars().map(|one| letter(&one.to_string())).collect() };
        let chord = |text: &str, held| Do::Key(Key::Character(text.into()), PRIMARY | held);
        let preedit = |text: &str| Do::Compose(Ime::Preedit(text.to_string(), None));
        let commit = |text: &str| Do::Compose(Ime::Commit(text.to_string()));
        let all = |selected: &[Do], after: &[Do]| [selected, after].concat();
        let last = named(ArrowLeft, shift);
        // What was done to "ab дом", and the texts from the first to the last.
        let cases: Vec<(Vec<Do>, &[&str])> = vec![
            // By words, the blanks with the word before them.
            (
                typed("s на  2"),
                &["ab дом", "ab домs ", "ab домs на  ", "ab домs на  2"],
            ),
            // The caret moved in the middle of a word ends the step, also where it comes back.
            (
                all(
                    &typed("xy"),
                    &all(&[named(ArrowLeft, none), named(End, none)], &typed("z")),
                ),
                &["ab дом", "ab домxy", "ab домxyz"],
            ),
            // Runs of deletions, back and ahead, and a letter after them.
            (
                vec![
                    named(Backspace, none),
                    named(Backspace, none),
                    named(Home, none),
                    named(Delete, none),
                    named(Delete, none),
                    letter("q"),
                ],
                &["ab дом", "ab д", " д", "q д"],
            ),
            // A letter over a selection; a cut; a paste, two in a row; the window's cut.
            (vec![last.clone(), letter("я")], &["ab дом", "ab доя"]),
            (
                vec![
                    last.clone(),
                    chord("x", none),
                    Do::Paste("дно"),
                    Do::Paste("дно"),
                    last.clone(),
                    Do::Paste(""),
                ],
                &["ab дом", "ab до", "ab додно", "ab доднодно", "ab доднодн"],
            ),
            // A composed text over a selection, as winit tells it: emptied, then committed.
            (
                vec![
                    last.clone(),
                    preedit("に"),
                    preedit("にほ"),
                    preedit(""),
                    commit("日本"),
                ],
                &["ab дом", "ab до日本"],
            ),
            // One given up, the selected letter gone with it; then a word.
            (
                vec![last.clone(), preedit("に"), preedit(""), letter("n")],
                &["ab дом", "ab до", "ab доn"],
            ),
            // A step that ends or begins inside a letter: a stress mark typed by itself, and a
            // deletion that takes the mark alone from a letter of two characters.
            (
                all(
                    &typed("а"),
                    &[named(ArrowLeft, none), named(End, none), letter("\u{301}")],
                ),
                &["ab дом", "ab дома", "ab дома\u{301}"],
            ),
            (
                vec![Do::Paste("и\u{306}"), named(Backspace, none)],
                &["ab дом", "ab доми\u{306}", "ab доми"],
            ),
        ];
        for (case, texts) in cases {
            let field = || TextBox::new(NewWidget::new(TextEdit::new("ab дом")));
            let mut bench = Bench::of(field().boxed());
            let now = |bench: &Bench<TextBox>| {
                let text = bench.harness.get_widget(bench.text);
                let text = text.downcast::<TextEdit>().expect("our text");
                (text.state(), text.undoes())
            };
            bench.run(&named(End, none));
            let mut states = vec![now(&bench).0];
            for act in &case {
                bench.run(act);
                let state = now(&bench).0;
                // The state before a step: the last with the text that the step begins with.
                if states.last().is_some_and(|last| last.text == state.text) {
                    states.pop();
                }
                states.push(state);
            }
            let before: Vec<_> = (texts.iter())
                .map(|text| states.iter().rfind(|state| state.text == *text))
                .map(|state| state.expect("a text of the case").clone())
                .collect();
            let (undo, redo) = (chord("z", none), chord("Z", shift));
            assert_eq!(now(&bench).1, [true, false], "{case:?}");
            for state in before.iter().rev().skip(1) {
                bench.run(&undo);
                let (text, [_, again]) = now(&bench);
                assert_eq!((&text, again), (state, true), "{case:?}");
            }
            assert_eq!(now(&bench).1, [false, true], "{case:?}");
            let _ = bench.seen();
            // Nothing is left to take back: no word of a change.
            bench.run(&undo);
            assert_eq!(bench.seen()[0], "[]", "{case:?}");
            assert_eq!(&now(&bench).0, &before[0], "{case:?}");
            for text in &texts[1..] {
                bench.run(&redo);
                assert_eq!(now(&bench).0.text, *text, "{case:?}");
                let said = TextAction::Changed(text.to_string());
                let said = format!("{:?}", [format!("{said:?}")]);
                assert_eq!(bench.seen()[0], said, "{case:?}");
            }
            // A letter after an undo drops what could be brought again.
            bench.run(&undo);
            bench.run(&letter("w"));
            assert_eq!(now(&bench).1, [true, false], "{case:?}");
            // A text the program puts there begins anew.
            bench.harness.edit_root_widget(|mut field| {
                TextEdit::reset_text(&mut TextBox::text_mut(&mut field), "new");
            });
            assert_eq!(now(&bench).1, [false, false], "{case:?}");
        }
    }

    /// The menu of the right button in a box: the press on the selection keeps it, elsewhere it
    /// moves the caret, on the padding too; whatever closes the menu, the text, its selection and the focus
    /// stand, and the menu is gone. What an input method tells of a focus just given closes nothing.
    #[test]
    fn the_menu_of_a_text_in_a_box() {
        use NamedKey::{ArrowDown, Enter};
        type Lines = Vec<(String, bool)>;
        let none = Modifiers::empty();
        let named = |key: NamedKey| Do::Key(Key::Named(key), none);
        let (shell, _) = crate::menu::tests::shell();
        let field = TextBox::new(NewWidget::new(TextEdit::new("ab дом"))).boxed();
        // Room for a press outside the menu.
        let params = TestHarnessParams::size_and_padding((400, 300), 4);
        let mut harness = TestHarness::create_with(default_property_set(), field, params);
        let id = harness.root_widget().children()[0].id();
        let text = harness.make_dyn_tag_for_widget(id);
        let mut bench = Bench {
            harness,
            text,
            at: (0.0, 0.0),
        };
        let open = |bench: &Bench<TextBox>| -> Option<Lines> {
            let text = bench.harness.get_widget(bench.text);
            let lent = text.downcast::<TextEdit>().expect("our text").lent()?;
            let Borrower::Menu(menu) = lent else {
                panic!("{lent:?}");
            };
            let menu = bench.harness.get_widget_with_id(menu);
            let menu = menu.downcast::<ToolMenu>().expect("the menu");
            let lines = menu.inner().lines().into_iter();
            Some(lines.map(|(title, on)| (title.to_string(), on)).collect())
        };
        // The right button at a point, and what the window does of it.
        let right = |bench: &mut Bench<TextBox>, at: Point| {
            let button = Some(PointerButton::Secondary);
            let (pointer, state) = mouse((at.x, at.y), 1, none);
            let event = PointerButtonEvent {
                pointer,
                button,
                state,
            };
            let harness = &mut bench.harness;
            harness.process_pointer_event(PointerEvent::Down(event.clone()));
            harness.process_pointer_event(PointerEvent::Up(event));
            while let Some((action, widget)) = harness.pop_action_erased() {
                if let Some(TextMenu::Asked(at)) = TextMenu::of(&action) {
                    let root = harness.render_root();
                    open_on_text(root, (widget, at), true, &shell, Platform::Linux);
                }
            }
            // The harness hears what the root asks for: the subwindow, below a copy.
            harness.edit_root_widget(|_| {});
        };
        let now = |bench: &Bench<TextBox>| {
            let text = bench.harness.get_widget(bench.text);
            let text = text.downcast::<TextEdit>().expect("our text");
            let focused = bench.harness.focused_widget_id() == Some(text.id());
            (text.state(), focused)
        };
        let lines = |lit: [bool; 4]| -> Option<Lines> {
            let titles = ["Cut", "Copy", "Paste", "Select All"].map(str::to_string);
            Some(titles.into_iter().zip(lit).collect())
        };
        let box_id = bench.harness.root_id();
        let whole = crate::testing::rect_in(&bench.harness, box_id);
        let word = Point::new(40.0, 14.0);

        // On the padding, the field without the focus: the caret at the nearest point of the text.
        let padding = Point::new(whole.x0 + 1.0, whole.y0 + 1.0);
        assert!(!crate::testing::rect_in(&bench.harness, id).contains(padding));
        right(&mut bench, padding);
        assert_eq!(open(&bench), lines([false, false, true, true]));
        assert!(now(&bench).1, "the focus in the text");
        assert_eq!(now(&bench).0.at, (0, 0));
        bench.run(&named(NamedKey::Escape));
        assert_eq!(open(&bench), None);

        // On the selection.
        bench.run(&Do::Press(word.x, word.y, 2, none));
        bench.run(&Do::Release);
        let selected = now(&bench);
        assert_eq!(selected.0.at, (3, 9), "the word");
        while bench.harness.pop_action_erased().is_some() {}
        for close in ["pick", "Escape", "outside", "window"] {
            right(&mut bench, word);
            assert_eq!(open(&bench), lines([true; 4]), "{close}");
            bench.run(&Do::Compose(Ime::Disabled));
            bench.run(&Do::Compose(Ime::Enabled));
            assert!(open(&bench).is_some(), "{close}: an input method");
            // The paste key, and as it comes under Wayland, where the toolkit has no clipboard.
            for text in ["x", ""] {
                let paste = TextEvent::ClipboardPaste(text.to_string());
                bench.harness.process_text_event(paste);
                assert!(open(&bench).is_some(), "{close}: the paste key {text:?}");
                assert_eq!(now(&bench), selected, "{close}: the paste key {text:?}");
            }
            match close {
                "pick" => {
                    for key in [ArrowDown, ArrowDown, Enter] {
                        bench.run(&named(key));
                    }
                    let (action, _) = bench.harness.pop_action_erased().expect("a pick");
                    let Some(TextMenu::Picked(edit)) = TextMenu::of(&action) else {
                        panic!("{action:?}");
                    };
                    assert_eq!(edit, Edit::Copy);
                    let root = bench.harness.render_root();
                    assert!(crate::keys::edit(root, edit, || None));
                    bench.harness.edit_root_widget(|_| {});
                    assert_eq!(bench.harness.clipboard_contents(), "дом");
                }
                "Escape" => bench.run(&named(NamedKey::Escape)),
                "outside" => {
                    bench.run(&Do::Press(390.0, 290.0, 1, none));
                    bench.run(&Do::Release);
                }
                _ => bench.run(&Do::Window(false)),
            }
            assert_eq!(open(&bench), None, "{close}");
            assert_eq!(now(&bench), selected, "{close}");
            bench.run(&Do::Window(true));
            let left = bench.harness.pop_action_erased();
            assert!(left.is_none(), "{close}: {left:?}");
        }

        // Beside it, on the first letters.
        right(&mut bench, Point::new(whole.x0 + 8.0, word.y));
        assert_eq!(open(&bench), lines([false, false, true, true]));
        let (state, focused) = now(&bench);
        assert!(
            focused && state.at.0 == state.at.1 && state.at.0 <= 2,
            "{state:?}"
        );
    }

    /// A line longer than its field stays one line and is moved no further than its caret asks: the
    /// caret is in the field, no blank stands where there is text, and a click lands on the letter it
    /// is over. Without the focus the line stands as its alignment puts it.
    #[test]
    fn the_caret_is_in_view() {
        use NamedKey::{ArrowLeft, Backspace, End, Home};
        let none = Modifiers::empty();
        let named = |key: NamedKey| Do::Key(Key::Named(key), none);
        let digits = ["1234567890"; 6].join(" ");
        for align in [TextAlign::Start, TextAlign::Center, TextAlign::End] {
            let area = TextEdit::new("")
                .with_word_wrap(false)
                .with_text_alignment(align);
            let mut bench = Bench::of(TextBox::new(NewWidget::new(area)).boxed());
            // The caret and the text's two ends in the field, and the field's width.
            let stands = |bench: &Bench<TextBox>| {
                let text = bench.harness.get_widget(bench.text);
                let text = text.downcast::<TextEdit>().expect("our text");
                let text = text.inner();
                let caret = text.caret().expect("a caret") - text.by();
                let layout = text.editor.try_layout().expect("laid out");
                assert_eq!(layout.len(), 1, "one line");
                let end = f64::from(layout.full_width()) - text.moved;
                (caret, [-text.moved, end], text.room)
            };
            let shows = |bench: &Bench<TextBox>, act: &str| {
                let (caret, [start, end], room) = stands(bench);
                let inside = -0.01 <= caret.x0 && caret.x1 <= room + 0.01;
                assert!(inside, "{align:?} {act}: {caret:?} in {room}");
                assert!(
                    end - start < room || (start <= 0.0 && end >= room - 2.0),
                    "{align:?} {act}: a gap"
                );
            };
            bench.run(&Do::Paste(Box::leak(digits.clone().into_boxed_str())));
            shows(&bench, "pasted");
            let (_, [start, end], room) = stands(&bench);
            assert!(end - start > 2.0 * room, "longer than its field");
            // Back into the text, no further than the caret asks: it comes to the field's start.
            for _ in 0..digits.len() {
                bench.run(&named(ArrowLeft));
                shows(&bench, "to the left");
            }
            assert_eq!(stands(&bench).1[0], 0.0);
            bench.run(&letter("7"));
            shows(&bench, "typed at the start");
            // Deleted at the end, the text follows the caret and leaves no gap.
            bench.run(&named(End));
            for _ in 0..30 {
                bench.run(&named(Backspace));
                shows(&bench, "deleted");
            }
            bench.run(&Do::Key(Key::Character("z".into()), PRIMARY));
            shows(&bench, "undone");
            // A click where the caret stands leaves it there, in a text that was moved.
            bench.run(&named(End));
            for _ in 0..4 {
                bench.run(&named(ArrowLeft));
            }
            let (caret, [start, _], _) = stands(&bench);
            assert!(start < -100.0, "moved");
            let of = bench
                .harness
                .get_widget(bench.text)
                .ctx()
                .window_transform();
            let at = of * caret.center();
            let at_index = |bench: &Bench<TextBox>| {
                let text = bench.harness.get_widget(bench.text);
                text.downcast::<TextEdit>().expect("our text").state().at.1
            };
            let before = at_index(&bench);
            bench.run(&Do::Press(at.x, at.y, 1, none));
            bench.run(&Do::Release);
            assert_eq!(at_index(&bench), before, "{align:?}: the click");
            bench.run(&named(Home));
            // Without the focus the alignment alone tells.
            assert!(bench.harness.render_root().focus_on(None));
            let _ = bench.harness.redraw();
            let (_, [start, end], room) = stands(&bench);
            match align {
                TextAlign::End => assert!((end - room).abs() <= 2.0, "{end} of {room}"),
                _ => assert_eq!(start, 0.0),
            }
        }
    }
}
