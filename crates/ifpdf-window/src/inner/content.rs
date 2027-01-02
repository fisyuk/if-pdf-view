//! A panel's declarative [`Content`] to widgets: `Label` a
//! label; `Value` a row of label and value; `Button` a button; `Toggle` a checkbox; `Field` a
//! text field that runs on Enter, and when its focus leaves with a typed text, with the new
//! value at `key`; `List` a column (a row at the top
//! of the options bar); `Tree` a column indented by level; `Swatch` a square of a color and a
//! label; `Group` a line like a section's header, bound to what it runs, and, unfolded, its
//! content indented. Every widget that acts is bound by its id
//! to what it runs. A label, a value, a swatch's label and a group's title end in "…" when the
//! panel is narrower than their text: the panel keeps its width.
//! `Row` a row of 24 bound to its left and right
//! clicks; `Eye` a framed cell, our eye in it while on; `Swatch` with no color an empty
//! square; `Swatches` the square in quadrants; `Meter` a value of the ink meter's area; `Note`
//! a wrapping secondary line.
//! `KindMark` an ink kind's mark; `Sortable` rows reordered by dragging, bound to what a drop
//! runs. `SubstrateRow` an ink row with no eye, its swatch bound to what it runs,
//! a hairline under it. `Row` with `tree` a tree item
//! for a screen reader; `Eye` not enabled dimmed and inert; `Fold` the indent and the fold's
//! triangle bound to what it runs; `Mark` our 16 × 16 icon with its accessible name.
//! `Palette` icon buttons that wrap, each bound to what it
//! runs; `Amount` a label, a number field and its unit, the field bound as `Bound::Amount`.
//! `Colors` a square of each color, the chosen one ringed,
//! each bound to what it runs; a mark's color one swatch of it, none ringed, opening the mark's
//! picker. `Line` two contents on a
//! line; an amount's tip a small (i), set in place.
//! `Graph` a line over two axes with marks to drag, each bound to what it runs, set in place.
//! `Pick` a choice of one from a list that a click opens;
//! `Colors` with a control before the squares. a
//! `Toggle`'s short form in a bar, the checkbox alone ([`Bare`]). a `Button` with a tooltip in
//! the same wrapper. `Places` the buttons under an open row that leads to places, each bound to
//! what it runs. the kinds that are View's own, `Meter`, `Ruler`, `Braille`, `KindMark`,
//! `SubstrateRow` and `Places` among them, come as `Own`, and [`Kinds`] makes them.

use std::cell::RefCell;
use std::mem::Discriminant;
use std::sync::Arc;

use ifpdf_program::content::{
    Content, Control, EntryRow, EntryTabs, Fact, Graph, GraphLine, GraphMark, Lead, LengthField,
    NOTE_FIELD, NumberShown, Own, PickOption, SettingNote, Stands, Takes, Text, TreeItem, TreeNode,
};
use ifpdf_program::rows::PanelRows;
use ifpdf_program::texts::{Language, TextKey, Texts};
use ifpdf_program::{Error, Icon, Invocation, LanguageChoice, Units};
use ifpdf_ui::given::Given;
use ifpdf_ui::look;
use ifpdf_ui::look::size::{
    BAR_BUTTON, BUTTON, BUTTON_PAD, CELL, DEFAULT_GAP, FIELD_PAD, GAP, GAP_LARGE, GAP_SMALL, ICON,
    ICON_BAR, INDENT, LINE, PANEL_MARGIN, RING, ROW, TEXT_LINE, by_text, middle,
};
use ifpdf_view_extension::Level;
use masonry::TextAlign;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx,
    PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, StyleSet, Update,
    UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod, WidgetRef,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length, SizeDef};
use masonry::properties::types::CrossAxisAlignment;
use masonry::properties::{Background, BorderColor, ContentColor, Gap, LineBreaking, Padding};
use masonry::widgets::{Align, Button, ButtonPress, CheckboxToggled, Flex, Label, SizedBox};
use tracing::{Span, trace_span};

use crate::inner::picture::PictureView;
use crate::inner::shown::Shows;
use ifpdf_ui::amount::{self, Amount, Typed, number, shown, signed};
use ifpdf_ui::choice::{Choice, EDGE, Fill};
use ifpdf_ui::combo_box::{ComboBox, Tabs};
use ifpdf_ui::detail::{Detail, Lines};
use ifpdf_ui::elided::{Elided, Hint, TextCtx, lay_text};
use ifpdf_ui::explain::{Explain, Explained};
use ifpdf_ui::facts::{Cells, FactRow, Facts};
use ifpdf_ui::graph::{Drawing, GraphView, Mark, NamedLine};
use ifpdf_ui::icon::{INK, IconButton, Keys};
use ifpdf_ui::line::Line;
use ifpdf_ui::link::Link;
use ifpdf_ui::list_row::{ListRow, RowClick, Rule, Step, UnderRow};
use ifpdf_ui::listing::{Item, Kind, Lay, Listing};
use ifpdf_ui::main_button::{MainButton, Says};
use ifpdf_ui::menu_bar::Row;
use ifpdf_ui::pair::Pair;
use ifpdf_ui::palette::{self, Palette};
use ifpdf_ui::root::Tree;
use ifpdf_ui::rows::{Long, Made, Rows};
use ifpdf_ui::section::{FOLDED, UNFOLDED};
use ifpdf_ui::slider::Slider;
use ifpdf_ui::sortable::Sortable;
use ifpdf_ui::strip::{self, Strip};
use ifpdf_ui::swatch::Swatch;
use ifpdf_ui::tip::{self, Side, Tip};
use ifpdf_ui::tree::IconMark;
use ifpdf_ui::two_lines::{self, TwoLines};

/// A slider's width in a line.
const RAIL: f64 = by_text(88.0);
/// The room of the percent after a slider: "6400 %".
pub const PERCENT: f64 = by_text(52.0);
/// The slot at the right end of a cut label, holding its control.
const SLOT: f64 = ROW;

/// Between a sign or a color and its words, which stand nearer than two things of a row.
const SIGN_APART: f64 = 6.0;
/// The room beside the words of a low button ([`low`]), and of the two at a slider's ends.
const LOW_PAD: f64 = BUTTON_PAD.1 / 2.0;
const ENDS_PAD: f64 = 5.0;

/// What a widget of a panel runs.
// A `Sortable`'s `run` compared by address: at worst its bindings are rebuilt once.
#[allow(unpredictable_function_pointer_comparisons)]
#[derive(Clone, Debug, PartialEq)]
pub enum Bound {
    /// Run this invocation.
    Run(Invocation),
    /// A picture in a row: nothing of it acts.
    Still,
    /// The main button of a panel: run this; what it says is set in place.
    Main(Invocation),
    /// The tool menu of this opening: its [`Closed`](ifpdf_ui::tool_menu::Closed).
    ToolMenu(u64),
    /// A button of the toolbar: run `run`, at the second click of a double one `twice`.
    Twice { run: Invocation, twice: Invocation },
    /// Run this invocation with the field's text at `key`; one of several lines, `many`, has its value
    /// set in place.
    Field {
        run: Invocation,
        key: String,
        many: bool,
    },
    /// Keep the width of the drawer (`"drawer"`) or the side panel (`"side"`) shown at the end of a
    /// drag; until then the frame alone has it.
    Width(&'static str),
    /// Run the item picked from the in-window menu bar.
    Menu,
    /// A row: a left click on its free area runs `run`, a right click (on macOS a Control-click
    /// too) `context`.
    Row {
        run: Option<Invocation>,
        context: Option<Invocation>,
        /// What the row runs as the pointer comes onto it and goes off it.
        hover: Option<ifpdf_program::content::Hover>,
        /// Of a tree's row, what its keys go by.
        tree: Option<Branch>,
        /// Of a flat row, its eye where that is on.
        eye: Option<Invocation>,
        /// Of a flat row that runs nothing itself, what its triangle runs.
        fold: Option<Invocation>,
        /// The text under a row: a press on it is one on that row, which has the keys.
        under: bool,
    },
    /// A clickable swatch: its run, or for `ink.picker` the Window's color picker.
    Swatch(Invocation),
    /// A sortable list: a drop runs `run(key, to)`.
    Sortable(fn(&str, usize) -> Invocation),
    /// A row's values in columns, set in place; runs nothing.
    Cells,
    /// A line of secondary text, set in place; runs nothing.
    Note,
    /// The mark of an amount's note, the note set in place; runs nothing.
    Tip,
    /// The icon of what a setting does; runs nothing.
    Explain,
    /// A widget of the program's own kind: `of` is what its maker reads of it, by `name` it is told from
    /// another, and the rest answers for it here.
    Own {
        of: Given,
        name: &'static str,
        /// What a press on it runs, with the key its own number goes in at.
        runs: Option<(Invocation, &'static str)>,
        /// Its texts are set in place.
        in_place: bool,
        /// A press on it does something.
        acts: bool,
        /// What is told to it where the blanks of the list it stands in are closed.
        blank: Option<Close>,
    },
    /// A slider of [`Content::Rail`], set in place: the knob's place runs the command
    /// with the number between the two at the key.
    Rail(Invocation, String, [f64; 2]),
    /// An extension's picture, by its panel and its own name.
    Picture { panel: String, id: String },
    /// A long list, its number of rows and their height set in place: it tells the rows it
    /// has places for; runs nothing.
    Rows,
    /// A slider of [`Content::Slider`], set in place: the knob's place
    /// times the last runs `run` with it at `key`.
    Slide(Invocation, String, f64),
    /// A number field of a tool's settings: Enter runs `run` with the typed number, at
    /// most `decimals` after its point, at `key`; a `length` as [`Bound::Entry`]'s. A number
    /// outside a `range` runs nothing, and one with a least below 0 takes a sign; none of a `length`.
    Amount {
        run: Invocation,
        key: String,
        decimals: u8,
        length: Option<(LengthField, [String; 3])>,
        range: Option<[f64; 2]>,
    },
    /// A number among controls side by side: Enter, and the focus leaving, run `run` with the
    /// number typed at `key`, or with the text where the field `takes` no such number ([`number_run`]).
    Number {
        run: Invocation,
        key: String,
        takes: NumberField,
        shown: NumberShown,
    },
    /// The value in effect and the steps of the [`Bound::Amount`] bound before it to the same field, a
    /// field of [`Content::Stepped`]: Up and Down step the number typed, else
    /// that value, by the first, with Shift by the second, and run that field's command; runs nothing
    /// itself.
    Stepped(f64, [f64; 2]),
    /// The number of a row: Enter runs `run` with the typed words at `key`, unless they are
    /// empty or `given`, what the field showed.
    Count {
        run: Invocation,
        key: String,
        given: String,
    },
    /// A graph, set in place: a mark dragged runs its invocation, by its index, with
    /// the percent at its key.
    Graph(Vec<(Invocation, String)>),
    /// A tool's field: Enter runs `run` with what was typed at `key`, unless it is
    /// `given`, what the field showed: a `length` in the unit shown or typed ([`typed`]), with the
    /// interface's words for the units; with `angle`, degrees ([`degrees`]), the text emptied
    /// running that by Enter alone; else the words. A row of its list runs its own.
    Entry {
        run: Invocation,
        key: String,
        length: Option<(LengthField, [String; 3])>,
        angle: Option<Invocation>,
        given: String,
        /// The key Enter says itself at ([`Content::Entry`]).
        entered: Option<String>,
    },
    /// A choice from a list, its words and rows set in place: a row of the list
    /// runs its own.
    Pick,
    /// The same with a face that is a button: a press on it runs this.
    Split(Invocation),
    /// A choice, its chosen option set in place; its segments are bound to their
    /// options' invocations.
    Choice,
}

/// What a [`Bound::Number`] takes; the `range` of no length, and the unit beside the field.
#[derive(Clone, Debug, PartialEq)]
pub struct NumberField {
    pub decimals: u8,
    pub range: Option<[f64; 2]>,
    pub length: Option<(LengthField, [String; 3])>,
    pub unit: String,
}

/// A row of a tree as its keys need it.
#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    level: u32,
    /// Whether it is open; none of a leaf.
    open: Option<bool>,
    /// The index of its parent in a long list, where it is given.
    parent: Option<u32>,
    /// What its triangle runs, and its eye where that is on.
    fold: Option<Invocation>,
    eye: Option<Invocation>,
}

impl Branch {
    /// The row's parent stands at another index now.
    pub fn move_parent(&mut self, to: Option<u32>) {
        self.parent = to;
    }

    /// Whether the row opens and closes.
    #[cfg(test)]
    pub fn opens(&self) -> bool {
        self.fold.is_some()
    }

    /// Of the row of `items` that is `tree`.
    fn of(tree: TreeItem, items: &[Content]) -> Branch {
        Branch {
            level: tree.level,
            open: tree.expanded,
            parent: tree.parent,
            fold: fold_of(items),
            eye: eye_of(items),
        }
    }
}

/// What the eye of a row of `items` runs, where it is on.
fn eye_of(items: &[Content]) -> Option<Invocation> {
    items.iter().find_map(Content::eye).cloned()
}

/// What the triangle of a row of `items` runs.
fn fold_of(items: &[Content]) -> Option<Invocation> {
    items.iter().find_map(|item| match item {
        Content::Fold { run, .. } => run.clone(),
        _ => None,
    })
}

/// What stands at an index of a list.
pub enum Beside<'a> {
    Branch(&'a Branch),
    /// A late row of a long list.
    Late,
    /// A row of no tree that takes the keys.
    Flat,
    /// Any other.
    Other,
}

impl<'a> Beside<'a> {
    pub fn of(row: &'a Bound) -> Beside<'a> {
        match row {
            Bound::Row {
                tree: Some(tree), ..
            } => Beside::Branch(tree),
            row if RowKey::of(row).is_some() => Beside::Flat,
            _ => Beside::Other,
        }
    }
}

/// Where an arrow leads, or what it runs.
#[derive(Debug, PartialEq)]
pub enum Stepped {
    /// To the row at this index.
    To(u32),
    /// A triangle's: the row opens or closes.
    Fold(Invocation),
}

/// What an arrow at the row `at` does, `rows` telling what stands at an index of
/// its list, none past its ends. In a `long` list a row's own parent goes before one looked for.
pub fn step<'a>(
    step: Step,
    at: u32,
    long: bool,
    rows: impl Fn(u32) -> Option<Beside<'a>>,
) -> Option<Stepped> {
    let goes = |to: u32| {
        let there = !matches!(rows(to)?, Beside::Other | Beside::Flat);
        there.then_some(Stepped::To(to))
    };
    let own = match (step, rows(at)?) {
        // From a flat row over those that take no keys and over a whole tree.
        (Step::Down | Step::Up, Beside::Flat) => {
            let mut to = at;
            loop {
                to = match step {
                    Step::Down => to.checked_add(1)?,
                    _ => to.checked_sub(1)?,
                };
                if matches!(rows(to)?, Beside::Flat | Beside::Late) {
                    return Some(Stepped::To(to));
                }
            }
        }
        (Step::Down | Step::Up, Beside::Late) => {
            let to = match step {
                Step::Down => at.checked_add(1)?,
                _ => at.checked_sub(1)?,
            };
            return (!matches!(rows(to)?, Beside::Other)).then_some(Stepped::To(to));
        }
        (Step::Down, _) => return goes(at.checked_add(1)?),
        (Step::Up, _) => return goes(at.checked_sub(1)?),
        (_, Beside::Branch(own)) => own,
        _ => return None,
    };
    let fold = |open: bool| own.fold.clone().filter(|_| own.open == Some(open));
    if step == Step::Right {
        if let Some(run) = fold(false) {
            return Some(Stepped::Fold(run));
        }
        let child = at.checked_add(1).filter(|_| own.open == Some(true))?;
        let below = match rows(child)? {
            Beside::Branch(row) => row.level > own.level,
            Beside::Late => true,
            Beside::Flat | Beside::Other => false,
        };
        return below.then_some(Stepped::To(child));
    }
    if let Some(run) = fold(true) {
        return Some(Stepped::Fold(run));
    }
    if let Some(parent) = own.parent.filter(|parent| long && *parent < at) {
        return Some(Stepped::To(parent));
    }
    let above = (0..at).rev().map_while(|index| match rows(index) {
        Some(Beside::Branch(row)) => Some((index, row)),
        _ => None,
    });
    let mut parents = above.filter(|(_, row)| row.level < own.level);
    parents.next().map(|(index, _)| Stepped::To(index))
}

/// The same in a list whose rows are all among `bound`, in its order: the row to go to by its widget.
pub fn step_among(
    bound: &[(WidgetId, &Bound)],
    at: WidgetId,
    act: Step,
) -> Option<Result<WidgetId, Invocation>> {
    let rows = bound
        .iter()
        .filter(|(_, bound)| matches!(bound, Bound::Row { .. }));
    let rows: Vec<&(WidgetId, &Bound)> = rows.collect();
    let own = rows.iter().position(|(id, _)| *id == at)?;
    let beside = |index: u32| rows.get(index as usize).map(|(_, row)| Beside::of(row));
    match step(act, u32::try_from(own).ok()?, false, beside)? {
        Stepped::To(index) => rows.get(index as usize).map(|(id, _)| Ok(*id)),
        Stepped::Fold(run) => Some(Err(run)),
    }
}

/// What a widget is told as a blank is closed ([`Bound::Own`]). Any two are equal: of what kind a widget
/// is its name says, and the address of a function is no sign of it.
#[derive(Clone, Copy, Debug)]
pub struct Close(pub fn(WidgetMut<'_, dyn Widget>));

impl PartialEq for Close {
    fn eq(&self, _: &Close) -> bool {
        true
    }
}

/// What makes the widget of a kind of the program's own ([`Kinds`]).
type BuildOwn = fn(&Texts, &Own, &mut Vec<(WidgetId, Bound)>) -> NewWidget<dyn Widget>;

/// What the program makes of the kinds of its own ([`Content::Own`]); the builder hands it down to all it
/// builds, and none of them is known here by name.
pub struct Kinds {
    /// The widget of one, each widget of it that acts bound by its id to what it runs.
    pub build: BuildOwn,
    /// What one shows that is set in place, in the order its widgets are made.
    pub shows: fn(&Texts, &Own, &mut Vec<Shows>),
    /// Sets that in place ([`Shows::Own`]).
    pub show: fn(WidgetMut<'_, dyn Widget>, &Given),
    /// One with what is set in place blanked.
    pub blank: fn(&Own) -> Own,
    /// What a control that opens a window of the program's own is called.
    pub said: fn(&Texts, &Invocation) -> Option<String>,
}

/// What a click on a row, or a key there, comes to ([`clicked`]).
pub enum Clicked {
    Run(Invocation),
    /// The second press of a double click on a row that runs the invocation; `fold`, a tree row's
    /// triangle, `even`, each second one of them.
    Again {
        run: Invocation,
        fold: Option<Invocation>,
        even: bool,
    },
}

/// What a left click on a row, or Enter or Space there, asks. In a tree's row
/// with a command and an eye Enter runs the command, Space and a screen reader's press the eye, which no
/// other key reaches. A key
/// on a row with no command presses the first of its own controls that is on, a flat row's `eye`, and a
/// double click opens or closes a tree's row with a triangle. In a row with no command a click on its
/// title opens or closes it, a flat one by `fold`, and the second press of a double click nothing more; a
/// click on a control in it is the control's alone.
pub fn clicked(
    click: RowClick,
    run: Option<Invocation>,
    tree: Option<Branch>,
    (eye, fold): (Option<Invocation>, Option<Invocation>),
) -> Option<Clicked> {
    let branch = tree.is_some();
    let (eye, fold) = tree.map_or((eye, fold), |tree| (tree.eye, tree.fold));
    if click.key {
        let own = match branch && !click.enter {
            true => eye.or(run),
            false => run.or(eye),
        };
        return own.or(fold).map(Clicked::Run);
    }
    let Some(run) = run else {
        let second = click.again && click.even;
        let folds = click.title && !second && !click.secondary;
        return fold.filter(|_| folds).map(Clicked::Run);
    };
    Some(match click.again {
        false => Clicked::Run(run),
        true => Clicked::Again {
            run,
            fold,
            even: click.even,
        },
    })
}

/// What a row that takes the keys is known by as its list is made anew: its command,
/// its right click's, and whether it is of a tree. Not its triangle's, which changes with the fold.
#[derive(Clone, Debug, PartialEq)]
pub struct RowKey {
    pub run: Option<Invocation>,
    pub context: Option<Invocation>,
    tree: bool,
}

impl RowKey {
    pub fn of(bound: &Bound) -> Option<RowKey> {
        let Bound::Row {
            run,
            context,
            tree,
            eye,
            under: false,
            ..
        } = bound
        else {
            return None;
        };
        let tree = tree.is_some();
        (tree || run.is_some() || eye.is_some()).then(|| RowKey {
            run: run.clone(),
            context: context.clone(),
            tree,
        })
    }

    /// The same where it tells the row from its neighbors: of a tree's, by a command or a right click's.
    fn telling(bound: &Bound) -> Option<RowKey> {
        RowKey::of(bound).filter(|key| key.tree || !key.bare())
    }

    /// Whether it has neither a command nor a right click's.
    pub fn bare(&self) -> bool {
        self.run.is_none() && self.context.is_none()
    }
}

/// The rows of `content`, those at hand of a long list among them, each told to `f`; a sortable list
/// tells itself first.
fn each_row<'a>(content: &'a Content, f: &mut impl FnMut(&'a Content)) {
    match content {
        Content::List(items) => items.iter().for_each(|item| each_row(item, f)),
        Content::Parts {
            head, items, foot, ..
        } => {
            let all = head.iter().chain(items).chain(foot);
            all.for_each(|item| each_row(item, f));
        }
        Content::Group { content, .. } => each_row(content, f),
        Content::Sortable { rows, .. } => {
            f(content);
            rows.iter().for_each(|row| each_row(row, f));
        }
        Content::Rows(rows) => {
            let at_hand = rows.rows.iter().filter_map(|(_, row)| row.as_ref());
            at_hand.for_each(|row| each_row(row, f));
        }
        Content::Row { .. } => f(content),
        _ => {}
    }
}

/// Whether `row` is a row whose right click runs `context`.
fn answers(row: &Content, context: &Invocation) -> bool {
    matches!(row, Content::Row { context: Some(own), .. } if own == context)
}

/// Whether a row of `content` has the right click `context`.
pub fn holds_row(content: &Content, context: &Invocation) -> bool {
    let mut found = false;
    each_row(content, &mut |row| found |= answers(row, context));
    found
}

/// What moves the row with the right click `context` a place up and down in its list; none at the
/// list's end, and where the rows of the list have no order of the person's.
pub fn moves_of(content: &Content, context: &Invocation) -> [Option<Invocation>; 2] {
    let mut found = [None, None];
    each_row(content, &mut |list| {
        if let Content::Sortable { rows, keys, run } = list
            && let Some(at) = rows.iter().position(|row| answers(row, context))
            && let Some(key) = keys.get(at)
        {
            // The places are counted from 1.
            found = [
                (at > 0).then(|| run(key, at)),
                (at + 1 < rows.len()).then(|| run(key, at + 2)),
            ];
        }
    });
    found
}

/// The row that the move `run` has brought to its place in a sortable list of `content`: its key, that
/// place and how many rows there are; none while the list shows it elsewhere.
pub fn moved_by(content: &Content, run: &Invocation) -> Option<(String, usize, usize)> {
    let mut found = None;
    each_row(content, &mut |list| {
        if let Content::Sortable { keys, run: to, .. } = list {
            let at = (1..).zip(keys).find(|(at, key)| to(key, *at) == *run);
            found = found
                .take()
                .or(at.map(|(at, key)| (key.clone(), at, keys.len())));
        }
    });
    found
}

/// The place of a control among the controls of its part, by which it is found again as they are made
/// anew.
#[derive(Clone, Debug, PartialEq)]
pub struct Stood {
    bound: Bound,
    /// Of a row known by a command or its tree: that, and how many equal ones stand before it.
    row: Option<(RowKey, usize)>,
    /// It is a choice, told by its first segment, `bound`, which stands right after it: the choice itself
    /// says nothing of what it chooses.
    choice: bool,
    /// How many that run the same stand before it, and how many there are; none in a long list, whose
    /// rows out of view cannot be counted.
    among: Option<(usize, usize)>,
}

impl Stood {
    /// Of the control `id` among `bound`, in a `long` list's rows or not; of the text under a row
    /// that row's, of a choice its first segment's.
    pub fn of(bound: &[(WidgetId, Bound)], id: WidgetId, long: bool) -> Option<Stood> {
        let mut at = bound.iter().position(|(own, _)| *own == id)?;
        if let Bound::Row {
            run, under: true, ..
        } = &bound.get(at)?.1
        {
            let row = |(_, of): &(WidgetId, Bound)| matches!(of, Bound::Row { run: own, under: false, .. } if own == run);
            at = bound.get(..at)?.iter().rposition(row).unwrap_or(at);
        }
        let choice = bound.get(at)?.1 == Bound::Choice && at + 1 < bound.len();
        at += usize::from(choice);
        let own = &bound.get(at)?.1;
        let before = bound.iter().take(at);
        let row = RowKey::telling(own).map(|key| {
            let equal = |(_, other): &&(WidgetId, Bound)| RowKey::of(other).as_ref() == Some(&key);
            let before = before.clone().filter(equal).count();
            (key, before)
        });
        let alike = |(_, other): &&(WidgetId, Bound)| other.stands_as(own);
        let all = bound.iter().filter(alike).count();
        let among = (!long).then(|| (before.filter(alike).count(), all));
        let bound = own.clone();
        Some(Stood {
            bound,
            row,
            choice,
            among,
        })
    }

    /// Whether it is a row's.
    pub fn of_row(&self) -> bool {
        matches!(self.bound, Bound::Row { .. })
    }

    /// The control that stands there among `bound` now; `gone`: its own press may have taken it away,
    /// and the next one then stands for it, or the last.
    pub fn find(&self, bound: &[(WidgetId, Bound)], gone: bool) -> Option<WidgetId> {
        let found = self.found(bound, gone)?;
        if !self.choice {
            return Some(found);
        }
        let at = bound.iter().position(|(id, _)| *id == found)?;
        let (choice, of) = bound.get(at.checked_sub(1)?)?;
        (*of == Bound::Choice).then_some(*choice)
    }

    fn found(&self, bound: &[(WidgetId, Bound)], gone: bool) -> Option<WidgetId> {
        if let Some((key, before)) = &self.row {
            let mut equal = (bound.iter()).filter(|(_, of)| RowKey::of(of).as_ref() == Some(key));
            if let Some((id, _)) = equal.nth(*before) {
                return Some(*id);
            }
        }
        let (before, all) = self.among?;
        let mut equal = bound.iter().filter(|(_, of)| *of == self.bound);
        if let (Some((id, _)), None) = (equal.next(), equal.next()) {
            return Some(*id);
        }
        let alike = bound.iter().filter(|(_, of)| of.stands_as(&self.bound));
        let alike: Vec<WidgetId> = alike.map(|(id, _)| *id).collect();
        if alike.len() == all {
            alike.get(before).copied()
        } else if gone && alike.len() + 1 == all {
            alike.get(before).or(alike.last()).copied()
        } else {
            None
        }
    }
}

/// The controls around one whose own press may take it away with none of its kind in its place,
/// the nearest first: by how many stand between in the order of the panel's controls, of two equally near the
/// one after it.
pub struct Around(Vec<(WidgetId, Option<Stood>)>);

impl Around {
    /// Of the control `id` among `bound`; none where it is not there.
    pub fn of(bound: &[(WidgetId, Bound)], id: WidgetId) -> Option<Around> {
        let all = bound.iter().filter(|(_, bound)| bound.acts());
        let all: Vec<WidgetId> = all.map(|(id, _)| *id).collect();
        let at = all.iter().position(|own| *own == id)?;
        let near = (1..all.len()).flat_map(|far| [at.checked_add(far), at.checked_sub(far)]);
        let near = near.flatten().filter_map(|at| all.get(at));
        let stood = |id: &WidgetId| (*id, Stood::of(bound, *id, false));
        Some(Around(near.map(stood).collect()))
    }

    /// The nearest of them that stays among `bound` and takes the focus: `takes` gives it that, where it is
    /// on and can have it. One stays where its widget does, or where its own place finds it again.
    pub fn nearest(
        &self,
        bound: &[(WidgetId, Bound)],
        mut takes: impl FnMut(&(WidgetId, Bound)) -> bool,
    ) -> Option<WidgetId> {
        self.0.iter().find_map(|(id, stood)| {
            let own = |id: WidgetId| bound.iter().find(|(own, _)| *own == id);
            let found = || own(stood.as_ref()?.find(bound, false)?);
            let now = own(*id).or_else(found)?;
            takes(now).then_some(now.0)
        })
    }
}

impl Bound {
    /// Whether it is a control, and not a text or a picture beside one, nor the text under a row, which the
    /// row speaks for.
    fn acts(&self) -> bool {
        !matches!(
            self,
            Bound::Row { under: true, .. }
                | Bound::Cells
                | Bound::Note
                | Bound::Tip
                | Bound::Rows
                | Bound::Picture { .. }
                | Bound::Still
        )
    }

    /// Whether it runs as `other`, a button of the toolbar with a second click and without one too: a
    /// tool's gets it as the tool is chosen.
    fn stands_as(&self, other: &Bound) -> bool {
        match (self, other) {
            (Bound::Run(run), Bound::Twice { run: other, .. })
            | (Bound::Twice { run, .. }, Bound::Run(other)) => run.id == other.id,
            _ => self.runs_as(other),
        }
    }

    /// What a widget runs by its own click, typing or drag, each with the key what is typed or
    /// dragged goes in at.
    pub fn runs(&self) -> Vec<(&Invocation, Option<&str>)> {
        match self {
            Bound::Run(run)
            | Bound::Main(run)
            | Bound::Twice { run, .. }
            | Bound::Swatch(run)
            | Bound::Split(run)
            | Bound::Row { run: Some(run), .. }
            | Bound::Row {
                run: None,
                fold: Some(run),
                ..
            } => vec![(run, None)],
            Bound::Field { run, key, .. }
            | Bound::Amount { run, key, .. }
            | Bound::Number { run, key, .. }
            | Bound::Count { run, key, .. }
            | Bound::Entry { run, key, .. }
            | Bound::Slide(run, key, _)
            | Bound::Rail(run, key, _) => vec![(run, Some(key))],
            Bound::Own { runs, .. } => {
                let runs = runs.iter().map(|(run, key)| (run, Some(*key)));
                runs.collect()
            }
            Bound::Graph(marks) => marks.iter().map(|(run, key)| (run, Some(&**key))).collect(),
            Bound::Row { run: None, .. }
            | Bound::ToolMenu(_)
            | Bound::Width(_)
            | Bound::Menu
            | Bound::Sortable(_)
            | Bound::Cells
            | Bound::Note
            | Bound::Tip
            | Bound::Explain
            | Bound::Rows
            | Bound::Picture { .. }
            | Bound::Still
            | Bound::Stepped(..)
            | Bound::Pick
            | Bound::Choice => Vec::new(),
        }
    }

    /// Its texts are set in place.
    pub fn in_place(&self) -> bool {
        matches!(
            self,
            Bound::Main(_)
                | Bound::Still
                | Bound::Field { many: true, .. }
                | Bound::Own { in_place: true, .. }
                | Bound::Cells
                | Bound::Note
                | Bound::Tip
                | Bound::Explain
                | Bound::Rail(..)
                | Bound::Picture { .. }
                | Bound::Rows
                | Bound::Slide(..)
                | Bound::Graph(_)
                | Bound::Pick
        )
    }

    /// Whether a press on it keeps its part of a window as shown until the release: a
    /// control set in place outlives its part's changes, but for a choice and for a main button, which
    /// goes with a line made anew as the button beside it changes.
    pub fn holds(&self) -> bool {
        !self.in_place() || matches!(self, Bound::Pick | Bound::Main(_))
    }

    /// What it is, whatever it runs: of the program's own kinds, which are one variant, by the name.
    pub fn kind(&self) -> (Discriminant<Bound>, &'static str) {
        let name = match self {
            Bound::Own { name, .. } => *name,
            _ => "",
        };
        (std::mem::discriminant(self), name)
    }

    /// Whether it is of `other`'s kind and runs its commands, their settings aside: one
    /// control before a change of its panel and after it.
    pub fn runs_as(&self, other: &Bound) -> bool {
        let under = |bound: &Bound| matches!(bound, Bound::Row { under: true, .. });
        self.kind() == other.kind()
            && self.commands() == other.commands()
            && under(self) == under(other)
    }

    /// The ids of the commands it runs, in the order of its parts; `None` for a part with none.
    fn commands(&self) -> Vec<Option<&str>> {
        fn id(run: &Invocation) -> Option<&str> {
            Some(&run.id)
        }
        match self {
            Bound::Run(run)
            | Bound::Main(run)
            | Bound::Field { run, .. }
            | Bound::Swatch(run)
            | Bound::Slide(run, ..)
            | Bound::Rail(run, ..)
            | Bound::Amount { run, .. }
            | Bound::Number { run, .. }
            | Bound::Count { run, .. }
            | Bound::Entry { run, .. }
            | Bound::Split(run) => vec![id(run)],
            Bound::Twice { run, twice } => vec![id(run), id(twice)],
            Bound::Row {
                run, context, fold, ..
            } => {
                let own = run.as_ref().or(fold.as_ref());
                vec![own.and_then(id), context.as_ref().and_then(id)]
            }
            Bound::Graph(runs) => runs.iter().map(|(run, _)| id(run)).collect(),
            Bound::Own { runs, .. } => runs.iter().map(|(run, _)| id(run)).collect(),
            Bound::ToolMenu(_)
            | Bound::Width(_)
            | Bound::Menu
            | Bound::Sortable(_)
            | Bound::Cells
            | Bound::Note
            | Bound::Tip
            | Bound::Explain
            | Bound::Rows
            | Bound::Picture { .. }
            | Bound::Still
            | Bound::Stepped(..)
            | Bound::Pick
            | Bound::Choice => Vec::new(),
        }
    }
}

/// What a text typed into a field comes to: the command it runs; nothing, where nothing is asked, the
/// text empty or the one shown; or why the field does not take it.
pub type Read<T = Invocation> = Result<Option<T>, Error>;

/// What a typed text runs, and the word of one that reached the command though the field does not take it
/// as a number: it is told after the command, unless that was itself refused.
#[derive(Clone, Debug, PartialEq)]
pub struct Ran {
    pub run: Invocation,
    pub told: Option<Error>,
}

impl From<Invocation> for Ran {
    fn from(run: Invocation) -> Ran {
        Ran { run, told: None }
    }
}

/// What a field of a number takes, for the word of a text it does not.
#[derive(Clone, Copy, Debug, Default)]
pub struct Numbers<'a> {
    pub decimals: u8,
    pub range: Option<[f64; 2]>,
    /// The least number of a field with no `range`; none where the command alone knows it.
    pub least: Option<f64>,
    /// The unit's sign the field shows and lets be typed.
    pub sign: Option<char>,
    /// The words of the unit beside a field that lets them be typed.
    pub unit: &'a str,
    pub length: Option<&'a (LengthField, [String; 3])>,
}

/// Any number of digits after the point.
const ANY: u8 = u8::MAX;
/// The letters of a typed text its refusal tells.
const TOLD: usize = 40;

/// Why a field that `takes` does not take `text`, the first reason that fits: the text is read once
/// more, with its unit off, a sign and any number of digits, for the message alone.
pub fn refused(text: &str, takes: Numbers<'_>) -> Error {
    let text = text.trim();
    let error = |code| {
        let mut told: String = text.chars().take(TOLD).collect();
        if told.len() < text.len() {
            told.push('…');
        }
        Error::new(code).arg("text", told)
    };
    let (rest, unit) = match takes.length {
        Some((field, words)) => {
            let (rest, unit) = unit_of(text, field, words);
            (rest, Some((field, unit)))
        }
        None => (
            takes.sign.map_or_else(
                || without_unit(text, takes.unit),
                |sign| text.strip_suffix(sign).unwrap_or(text),
            ),
            None,
        ),
    };
    let decimals = unit.map_or(takes.decimals, |(field, unit)| decimals_of(field, unit));
    let number = signed(rest, ANY);
    if let (Some(number), Some([least, most])) = (number, takes.range)
        && !(least..=most).contains(&number)
    {
        let [least, most] = [least, most].map(|end| shown(end, decimals));
        return error("number.range").arg("least", least).arg("most", most);
    }
    if let (Some(number), Some(least), None) = (number, takes.least, takes.range)
        && number < least
    {
        let decimals = if least == 0.0 { 0 } else { decimals };
        return error("number.least").arg("least", shown(least, decimals));
    }
    match takes.length {
        None if decimals == 0 => error("number.whole"),
        _ if number.is_some() => error("number.digits").arg("decimals", decimals),
        Some((_, words)) => error("number.length").arg("units", words.join(", ")),
        None => error("number.read"),
    }
}

/// A form's field's invocation with its `text` at `key`, entered or left in it: a
/// number where the invocation holds one there,
/// a whole one where that is whole, else the text.
pub fn left(mut run: Invocation, key: String, text: &str) -> Read {
    let held = run.settings.get(&key).filter(|held| held.is_number());
    let Some(held) = held else {
        if let Some(settings) = run.settings.as_object_mut() {
            settings.insert(key, text.into());
        }
        return Ok(Some(run));
    };
    if text.trim().is_empty() {
        return Ok(None);
    }
    let decimals = if held.is_f64() { ANY } else { 0 };
    let takes = Numbers {
        decimals,
        ..Numbers::default()
    };
    let number = signed(text, decimals).ok_or_else(|| refused(text, takes))?;
    Ok(with_number(run, key, number))
}

/// The number a field of an amount reads in `text`, whatever its `range`, and the unit of a `length`
/// ([`typed`]): of at most `decimals` after its point, with a sign where the `range` has a least below
/// 0. `None` for anything else.
pub fn number_in(
    text: &str,
    (decimals, length): (u8, Option<&(LengthField, [String; 3])>),
    range: Option<[f64; 2]>,
) -> Option<(f64, Option<Units>)> {
    if let Some((field, words)) = length {
        return typed(text, field, words).map(|(number, unit)| (number, Some(unit)));
    }
    let negative = range.is_some_and(|[least, _]| least < 0.0);
    let number = signed(text, decimals).filter(|number| negative || *number >= 0.0);
    number.map(|number| (number, None))
}

/// An amount's invocation with its typed `text` at `key` (`Bound::Amount`): the number
/// [`number_in`] reads, inside the `range`.
pub fn amount(
    run: Invocation,
    key: String,
    (decimals, length): (u8, Option<(LengthField, [String; 3])>),
    range: Option<[f64; 2]>,
    text: &str,
) -> Read {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let length = length.as_ref();
    let within = |number: &f64| range.is_none_or(|[least, most]| (least..=most).contains(number));
    let read = number_in(text, (decimals, length), range).filter(|(number, _)| within(number));
    let takes = Numbers {
        decimals,
        range,
        least: Some(0.0),
        length,
        ..Numbers::default()
    };
    let (number, unit) = read.ok_or_else(|| refused(text, takes))?;
    Ok(with_length(run, key, number, length.zip(unit)))
}

/// `text` without the `unit` after it, the blanks between them too.
fn without_unit<'a>(text: &'a str, unit: &str) -> &'a str {
    let rest = Some(unit).filter(|unit| !unit.is_empty());
    let rest = rest.and_then(|unit| text.trim_end().strip_suffix(unit));
    rest.map_or(text, str::trim_end)
}

/// The invocation of a number among controls (`Bound::Number`) with its typed `text` at `key`: the number,
/// with the field's own unit after it or without; else the text, and the word why it is no number there,
/// an emptied field without one. The number `shown` already runs nothing. A text kept and typed again runs and
/// is told again; one the field now reads as a number runs by Enter, not `left`.
pub fn number_run(
    run: Invocation,
    key: String,
    takes: &NumberField,
    shown: &NumberShown,
    (text, left): (&str, bool),
) -> Read<Ran> {
    let text = text.trim();
    let length = takes.length.as_ref();
    let range = takes.range.filter(|_| length.is_none());
    let within = |number: f64| range.is_none_or(|[least, most]| (least..=most).contains(&number));
    let bare = without_unit(text, if length.is_some() { "" } else { &takes.unit });
    let read = number_in(bare, (takes.decimals, length), range);
    let read = read.filter(|(number, _)| within(*number));
    if text == number_text(shown, takes.decimals).trim() {
        let kept = matches!(shown, NumberShown::Text(_)) && !text.is_empty();
        if !kept || read.is_some() && left {
            return Ok(None);
        }
    }
    if let Some((number, unit)) = read {
        return Ok(with_length(run, key, number, length.zip(unit)).map(Ran::from));
    }
    let mut run = run;
    put(&mut run, key, text.into());
    let told = (!text.is_empty()).then(|| {
        let takes = Numbers {
            decimals: takes.decimals,
            range,
            least: Some(0.0),
            unit: &takes.unit,
            length,
            ..Numbers::default()
        };
        refused(text, takes)
    });
    Ok(Some(Ran { run, told }))
}

/// What the field of a number shows.
fn number_text(value: &NumberShown, decimals: u8) -> String {
    match value {
        NumberShown::Number(number) => shown(*number, decimals),
        NumberShown::Text(text) => text.clone(),
    }
}

/// An invocation with `number` at `key` and, of a length, its unit at the field's own key.
pub fn with_length(
    run: Invocation,
    key: String,
    number: f64,
    unit: Option<(&(LengthField, [String; 3]), Units)>,
) -> Option<Invocation> {
    let mut run = with_number(run, key, number)?;
    if let Some(((field, _), unit)) = unit {
        (run.settings.as_object_mut()?).insert(field.key.clone(), serde_json::json!(unit));
    }
    Some(run)
}

/// A row's number's invocation with its typed `text` at `key` (`Bound::Count`); nothing where nothing
/// was typed, or what the field showed. Its words are the command's to read.
pub fn count(run: Invocation, key: String, given: &str, text: &str) -> Read {
    if text.trim().is_empty() {
        return Ok(None);
    }
    entry(run, key, (None, None), given, (text, false), None)
}

/// An invocation with `number` at `key`: a whole one goes out as an integer.
pub fn with_number(mut run: Invocation, key: String, number: f64) -> Option<Invocation> {
    let value = if number.fract() == 0.0 {
        serde_json::json!(number as i64)
    } else {
        serde_json::json!(number)
    };
    run.settings.as_object_mut()?.insert(key, value);
    Some(run)
}

/// The run of a slider between two numbers (`Bound::Rail`): even steps of the knob are even ratios
/// of the number, a whole one.
pub fn railed(
    run: Invocation,
    key: String,
    [least, most]: [f64; 2],
    at: f64,
) -> Option<Invocation> {
    with_number(run, key, (least * (most / least).powf(at)).round())
}

/// A tool's field's invocation with its typed `text` at `key` (`Bound::Entry`); nothing where the
/// text is what the field showed. A field of an angle emptied runs `empty`
/// by Enter, nothing when it is `left`. With a key at `entered`, Enter
/// puts `true` there, and runs with the text shown too; `left` does neither.
pub fn entry(
    mut run: Invocation,
    key: String,
    (length, angle): (Option<(LengthField, [String; 3])>, Option<Invocation>),
    given: &str,
    (text, left): (&str, bool),
    entered: Option<String>,
) -> Read {
    let text = text.trim();
    let entered = entered.filter(|_| !left);
    if text == given && entered.is_none() {
        return Ok(None);
    }
    let run = match (angle, length) {
        (Some(empty), _) if text.is_empty() => (!left).then_some(empty),
        (Some(_), _) => {
            let takes = Numbers {
                decimals: ANGLE_DECIMALS,
                range: Some(ANGLES),
                sign: Some('°'),
                ..Numbers::default()
            };
            let angle = degrees(text).ok_or_else(|| refused(text, takes))?;
            put(&mut run, key, angle.into());
            Some(run)
        }
        (None, Some(length)) => amount(run, key, (0, Some(length)), None, text)?,
        (None, None) => {
            put(&mut run, key, text.into());
            Some(run)
        }
    };
    Ok(run.map(|mut run| {
        if let Some(entered) = entered {
            put(&mut run, entered, true.into());
        }
        run
    }))
}

/// Puts `value` at `key` of the settings.
fn put(run: &mut Invocation, key: String, value: serde_json::Value) {
    if let Some(settings) = run.settings.as_object_mut() {
        settings.insert(key, value);
    }
}

/// The binding of a [`Content::Entry`]; none of any other content.
pub fn entry_bound(texts: &Texts, content: &Content) -> Option<Bound> {
    let Content::Entry {
        value,
        takes,
        run,
        key,
        entered,
        ..
    } = content
    else {
        return None;
    };
    let (length, angle) = match takes {
        // The gauge's digits: three after the point in inches, two else.
        Takes::Length { unit } => {
            let field = LengthField {
                shown: *unit,
                decimals: Units::ALL.map(|one| if one == Units::Inches { 3 } else { 2 }),
                key: "unit".to_string(),
            };
            (Some((field, unit_words(texts))), None)
        }
        Takes::Angle { empty } => (None, Some(empty.clone())),
        Takes::Words => (None, None),
    };
    Some(Bound::Entry {
        run: run.clone(),
        key: key.clone(),
        length,
        angle,
        given: text(texts, value),
        entered: entered.clone(),
    })
}

/// A typed angle: a [`signed`] number with at most two digits after
/// the point, a "°" after it; −180 to 180. `None` for anything else.
pub fn degrees(text: &str) -> Option<f64> {
    let angle = signed(text.strip_suffix('°').unwrap_or(text), ANGLE_DECIMALS)?;
    let [least, most] = ANGLES;
    (least..=most).contains(&angle).then_some(angle)
}

const ANGLES: [f64; 2] = [-180.0, 180.0];
const ANGLE_DECIMALS: u8 = 2;

/// A checkbox alone, `name` its name for a screen reader, `says` its tooltip.
fn bare_check(
    name: &str,
    says: String,
    (on, enabled): (bool, bool),
    run: &Invocation,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    // The name in a label laid in no width: the checkbox's name, as the whole one's is.
    let label = NewWidget::new(look::label(name)).with_props(LineBreaking::Clip);
    let check = look::checkbox(on, label, enabled);
    bound.push((check.id(), Bound::Run(run.clone())));
    let bare = Bare {
        inner: check.erased().to_pod(),
        says,
        cut: None,
        own: true,
        side: Side::Under,
        on,
        click: |on| CheckboxToggled(!on),
        square: true,
        enabled,
        look: Look::default(),
        drawn: (false, false),
    };
    let bare = NewWidget::new(bare);
    bound.push((bare.id(), Bound::Run(run.clone())));
    bare.erased()
}

/// The short form of a bar's item: a `Line` of colors and an amount
/// with the amount's name not shown, still its name for a screen reader; a `Toggle` bare, the
/// checkbox alone, its name for a screen reader ([`Bare`], the whole name its tooltip). Bound as
/// the whole one. `None` for any other content.
pub fn short(
    texts: &Texts,
    kinds: &Kinds,
    content: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> Option<NewWidget<dyn Widget>> {
    if let Content::Toggle {
        label,
        on,
        run,
        enabled,
        ..
    } = content
    {
        let name = text(texts, label);
        return Some(bare_check(&name, name.clone(), (*on, *enabled), run, bound));
    }
    let Content::Line(first, second) = content else {
        return None;
    };
    if !matches!(**second, Content::Amount { .. }) {
        return None;
    }
    let first = build(texts, kinds, first, false, bound);
    let second = amount_line(texts, second, true, bound)?;
    Some(NewWidget::new(Pair::new(first, second)).erased())
}

/// An amount's line, with its name not shown where `bare`; `None` for any other content.
fn amount_line(
    texts: &Texts,
    content: &Content,
    bare: bool,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> Option<NewWidget<dyn Widget>> {
    let Content::Amount {
        label,
        value,
        decimals,
        unit,
        tip,
        enabled,
        range,
        length,
        check,
        ..
    } = content
    else {
        return None;
    };
    let name = text(texts, &Text::Key(TextKey::message("check-note")));
    let tip = tip.as_ref().map(|tip| Tip::new(name, text(texts, tip)));
    let line = Amount::new(
        text(texts, label),
        tip,
        (*value, *decimals),
        text(texts, unit),
        *enabled,
    );
    let line = match range {
        Some(range) if length.is_none() => line.within(*range, *decimals),
        _ => line,
    };
    let line = match check {
        Some((on, run)) => {
            let (line, check) = line.checked(*on, run.is_some());
            bound.extend(run.iter().map(|run| (check, Bound::Run(run.clone()))));
            line
        }
        None => line,
    };
    let line = if bare { line.bare() } else { line };
    bound.extend(line.tip().map(|id| (id, Bound::Tip)));
    let line = NewWidget::new(line);
    bound.extend(amount_bound(texts, content).map(|bind| (line.id(), bind)));
    Some(line.erased())
}

/// The binding of a [`Content::Amount`]'s field; none of any other content.
pub fn amount_bound(texts: &Texts, content: &Content) -> Option<Bound> {
    let Content::Amount {
        decimals,
        run,
        key,
        length,
        range,
        ..
    } = content
    else {
        return None;
    };
    Some(Bound::Amount {
        run: run.clone(),
        key: key.clone(),
        decimals: *decimals,
        length: (length.clone()).map(|field| (field, unit_words(texts))),
        range: range.filter(|_| length.is_none()),
    })
}

/// The line of a [`Content::Stepped`]'s `amount`, as [`amount_line`], its field bound to its steps
/// too.
fn stepped_line(
    texts: &Texts,
    kinds: &Kinds,
    amount: &Content,
    step: [f64; 2],
    bare: bool,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let line = amount_line(texts, amount, bare, bound);
    let line = line.unwrap_or_else(|| build(texts, kinds, amount, false, bound));
    let mut fields = bound.iter().rev();
    let field = fields.find(|(_, bind)| matches!(bind, Bound::Amount { .. }));
    if let (Content::Amount { value, .. }, Some((field, _))) = (amount, field) {
        bound.push((*field, Bound::Stepped(*value, step)));
    }
    line
}

/// The interface's words for the units, in the order of [`Units::ALL`].
pub fn unit_words(texts: &Texts) -> [String; 3] {
    Units::ALL.map(|unit| {
        let word = TextKey::message(format!("gauge-unit-{}", unit.short()));
        text(texts, &Text::Key(word))
    })
}

/// A length's text with its unit off, and the unit: the one typed, else the field's `shown`.
fn unit_of<'a>(text: &'a str, field: &LengthField, words: &[String; 3]) -> (&'a str, Units) {
    let text = text.trim();
    let named = Units::ALL.iter().zip(words).find_map(|(&unit, word)| {
        let sign = (unit == Units::Inches).then_some("\"");
        [word.as_str(), unit.short()]
            .into_iter()
            .chain(sign)
            .find_map(|word| text.strip_suffix(word))
            .map(|rest| (rest, unit))
    });
    named.unwrap_or((text, field.shown))
}

/// How many digits after the point the field takes in `unit`.
fn decimals_of(field: &LengthField, unit: Units) -> u8 {
    let mut decimals = Units::ALL.iter().zip(field.decimals);
    let own = decimals.find_map(|(&one, decimals)| (one == unit).then_some(decimals));
    own.unwrap_or_default()
}

/// A typed length and its unit: the one typed after the number, by the interface's
/// `words` in the order of [`Units::ALL`], by `mm`, `in`, `pt` or by `"` for inches; with none, the
/// field's `shown`. The digits are [`number`]'s, as many after the point as the field's `decimals`
/// of the unit. In inches a fraction too, `1/16`, `1 1/2`, `1-1/2`. `None` for anything else.
fn typed(text: &str, field: &LengthField, words: &[String; 3]) -> Option<(f64, Units)> {
    let (rest, unit) = unit_of(text, field, words);
    let inches = unit == Units::Inches;
    let Some((over, under)) = rest.split_once('/') else {
        let number = signed(rest, decimals_of(field, unit)).filter(|number| *number >= 0.0);
        return number.map(|number| (number, unit));
    };
    let over = over.trim();
    // The whole before a space or a hyphen; a hyphen with nothing before it is no whole.
    let apart = |c: char| c.is_whitespace() || c == '-';
    let (whole, over) = over.rsplit_once(apart).unwrap_or(("0", over));
    let [whole, over, under] = [whole, over, under].map(|part| number(part, 0));
    let length = whole? + over? / under.filter(|under| *under > 0.0)?;
    (inches && length.is_finite()).then_some((length, unit))
}

/// The field of degrees of a tool's bar: "−180.00°" in it.
pub const DEGREES: f64 = 2.0 * (FIELD_PAD.1 + LINE.get()) + by_text(54.0);
/// A setting's label and its note.
const SETTING_LABEL: masonry::peniko::Color = look::color::CAPTION;
pub const SETTING_NOTE: masonry::peniko::Color = look::color::NOTE;
/// Between the rows of a tab of the Settings window.
pub const ROW_GAP: f64 = 14.0;
/// The width of a setting's label column.
const SETTING_COLUMN: f64 = by_text(190.0);
/// Between a setting's label column and its values, beside the toolkit's gap on each side.
const SETTING_APART: f64 = GAP_LARGE;
/// The least of a name's column and of its control side by side, in a drawer narrower than both; with
/// no room for that the control goes under the name.
const SETTING_LEAST: f64 = by_text(64.0);
/// Where the column of the values starts.
pub const SETTING_VALUES: f64 = SETTING_COLUMN + SETTING_APART + 2.0 * DEFAULT_GAP.get();

/// The column of the names beside their values: "Pharmacode" is 85 wide. That of the
/// lines under an open row or of a hint is wider where a name of theirs is ([`Lines`]).
pub const NAME: f64 = by_text(86.0);
/// A value that is wrong, on the panel's ground.
pub const WRONG: masonry::peniko::Color = look::color::WRONG;
/// A warned name or value of a block of facts:
/// `#f0c04a`, the picture's.
pub const WARNING: masonry::peniko::Color = look::color::WARNING;

/// The color of a mark of `level` in a panel.
pub const fn level_color(level: Level) -> masonry::peniko::Color {
    match level {
        Level::Error => WRONG,
        Level::Warning => WARNING,
        Level::Note => INK,
    }
}

/// The secondary text's color.
pub const SECONDARY: masonry::peniko::Color = look::color::SECONDARY;

thread_local! {
    /// The interface's language, kept per thread: the
    /// language is the application's, one for every window, and content is built only on the
    /// interface's thread (a test's harness has its own). Set from the stored setting by the
    /// driver at each round, before its refreshes, and before it makes a window; by the refresh of
    /// each window from the stored setting, so a refresh without a round (a test's) builds in the
    /// stored language too.
    static LANGUAGE: std::cell::RefCell<Language> =
        std::cell::RefCell::new(Language::new(LanguageChoice::default().tag()));
}

/// Sets the interface's language for the widgets built from now on.
pub fn set_language(language: Language) {
    // The numbers of the fields take it from here: they ask the rule of no language.
    if let Some(sign) = language.numbers("0.5").chars().nth(1) {
        amount::set_decimal(sign);
    }
    LANGUAGE.with(|current| *current.borrow_mut() = language);
}

/// The interface's language.
pub fn language() -> Language {
    LANGUAGE.with(|current| current.borrow().clone())
}

thread_local! {
    static TITLE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// While it stands, what is built is of the panel, the tab or the tool so titled: a screen reader hears
/// its lists by that name.
pub struct Titled(String);

pub fn titled(title: &str) -> Titled {
    Titled(TITLE.replace(title.to_string()))
}

impl Drop for Titled {
    fn drop(&mut self) {
        TITLE.set(std::mem::take(&mut self.0));
    }
}

/// The title [`titled`] says.
pub fn title() -> String {
    TITLE.with_borrow(String::clone)
}

/// The text of a panel's text in the interface's language.
pub fn text(texts: &Texts, text: &Text) -> String {
    text_in(texts, &language(), text)
}

/// The text of a panel's text in `language`.
pub fn text_in(texts: &Texts, language: &Language, text: &Text) -> String {
    text.words(Some(texts), language)
}

/// The widgets of `content`; `row` lays a top-level list out as a row. Acting widgets are added
/// to `bound`.
/// A [`Content::Entry`]'s list as the field shows it: its groups with a line between two, and
/// its places with the rows of each.
pub fn entry_list(
    texts: &Texts,
    rows: &[Vec<EntryRow>],
    tabs: Option<&EntryTabs>,
) -> (Vec<Row>, Option<Tabs>) {
    let row = |row: &EntryRow| Row::Run {
        title: text(texts, &row.label),
        chord: row
            .note
            .as_ref()
            .map_or_else(String::new, |n| text(texts, n)),
        checked: row.chosen.then_some(true),
        run: given(row.run.clone()),
        swatch: None,
    };
    let groups = rows
        .iter()
        .map(|group| group.iter().map(row).collect::<Vec<_>>());
    let rows = groups.collect::<Vec<_>>().join(&Row::Separator);
    let tabs = tabs.map(|tabs| Tabs {
        names: tabs
            .tabs
            .iter()
            .map(|tab| text(texts, &tab.label))
            .collect(),
        runs: (tabs.tabs.iter())
            .map(|tab| given(tab.run.clone()))
            .collect(),
        rows: (tabs.tabs.iter())
            .map(|tab| tab.rows.iter().map(row).collect())
            .collect(),
        chosen: tabs.chosen,
    });
    (rows, tabs)
}

/// An item of a tool's bar, built as in a row: its `Press` takes the focus as masonry's `Button`
/// does. Elsewhere a press leaves the keys with the document, and Tab or an
/// arrow leads to it.
pub fn bar_item(
    texts: &Texts,
    kinds: &Kinds,
    item: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    icon_press(texts, item, Keys::Press, bound)
        .unwrap_or_else(|| build(texts, kinds, item, true, bound))
}

/// An item at the end of the status line: as in a bar, a button low enough for the line.
pub fn status_item(
    texts: &Texts,
    kinds: &Kinds,
    item: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let Content::Button {
        label,
        run,
        enabled,
        tip,
    } = item
    else {
        return bar_item(texts, kinds, item, bound);
    };
    let press = Press::new(texts, label, run, *enabled, tip.as_ref());
    let hint = Hint::new(press.shown.clone());
    let button = low_face(&hint, press.said(None), *enabled);
    let button = tipped(button, press, Some(hint), Side::Above, bound);
    let height = (look::size::STATUS - 2.0).px();
    NewWidget::new(SizedBox::new(button).height(height)).erased()
}

/// A `Press` as a 24 × 24 icon button: on as the current tool and dimmed
/// where not `enabled`; `keys`: how it takes the focus. Any other content: none.
fn icon_press(
    texts: &Texts,
    content: &Content,
    keys: Keys,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> Option<NewWidget<dyn Widget>> {
    let Content::Press {
        icon,
        label,
        run,
        on,
        enabled,
    } = content
    else {
        return None;
    };
    let button = IconButton::new(*icon, &text(texts, label), *on, BUTTON, ICON);
    let button = if *enabled { button } else { button.disabled() };
    let button = NewWidget::new(button.keys(keys));
    bound.push((button.id(), Bound::Run(run.clone())));
    Some(button.erased())
}

/// What a row of a menu or of a list is made with for it to run `run`: the widgets give it back
/// unread ([`run_of`]). Nobody else makes one of an invocation, so that every reader finds one.
pub fn given(run: Invocation) -> Given {
    Given::new(run)
}

/// What a row picked runs ([`given`]).
pub fn run_of(picked: &Given) -> Option<&Invocation> {
    picked.of()
}

/// What a [`Content::Pick`] shows: the words of its `chosen` option and its list's rows.
pub fn picked(texts: &Texts, options: &[PickOption], chosen: usize) -> (String, Vec<Row>) {
    let row = |(index, one): (usize, &PickOption)| {
        let [title, note] = [&one.name, &one.note].map(|of| text(texts, of));
        if !one.enabled {
            return Row::Gray { title, note };
        }
        Row::Run {
            title,
            chord: note,
            checked: Some(index == chosen),
            run: given(one.run.clone()),
            swatch: None,
        }
    };
    let rows = options.iter().enumerate().map(row).collect();
    let given = options.get(chosen).map(|one| text(texts, &one.name));
    (given.unwrap_or_default(), rows)
}

/// The value of a [`Content::Detail`] with a no-break space between a number and its unit, so that no
/// line ends between them.
fn unparted(value: &str) -> String {
    const UNITS: [&str; 7] = ["%", "mm", "in", "pt", "мм", "пт", "дюйм"];
    let mut shown = String::with_capacity(value.len());
    let mut rest = value;
    while let Some((before, after)) = rest.split_once(' ') {
        let unit = UNITS.iter().any(|unit| {
            (after.strip_prefix(unit))
                .is_some_and(|next| !next.starts_with(|c: char| c.is_alphanumeric()))
        });
        shown.push_str(before);
        shown.push(if unit && before.ends_with(|c: char| c.is_ascii_digit()) {
            '\u{a0}'
        } else {
            ' '
        });
        rest = after;
    }
    shown + rest
}

/// The [`Content::Detail`]s of a list, whose names share one column.
pub fn details(texts: &Texts, items: &[Content]) -> Arc<Lines> {
    let lines = items.iter().filter_map(|item| match item {
        Content::Detail { name, value, .. } => {
            Some([text(texts, name), unparted(&text(texts, value))])
        }
        _ => None,
    });
    Lines::new(lines.collect(), NAME)
}

/// A long list as its widget is told of it.
pub fn long_list(shown: &PanelRows) -> Long {
    Long {
        of: (shown.panel.clone(), shown.id.clone()),
        count: shown.count,
        height: shown.height,
        apart: shown.apart,
    }
}

/// What a row of a long list is made from ([`long_row`]).
pub fn made(row: Option<Content>, stop: bool, steps: bool) -> Made {
    Made {
        tree: matches!(row, Some(Content::Row { tree: Some(_), .. })),
        row: row.map(Given::new),
        stop,
        steps,
    }
}

/// The content of a row of a long list, none of a late one ([`made`]).
pub fn row_of(made: &Made) -> Option<&Content> {
    made.row.as_ref()?.of()
}

/// The row `index` of a long list, made from `made`: a late one is empty and runs nothing.
pub fn long_row(
    texts: &Texts,
    kinds: &Kinds,
    index: u32,
    made: &Made,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let mut row = match row_of(made) {
        Some(row) => {
            let mut row = row.clone();
            if let Content::Row { stop, .. } = &mut row {
                *stop = Some(made.stop);
            }
            build(texts, kinds, &row, false, bound)
        }
        None => {
            let row = NewWidget::new(ListRow::late(made.steps));
            let nothing = Bound::Row {
                run: None,
                context: None,
                hover: None,
                tree: None,
                eye: None,
                fold: None,
                under: false,
            };
            bound.push((row.id(), nothing));
            row.erased()
        }
    };
    stand(&mut row, index);
    row
}

/// The widget of an item of a list with these `details`.
pub fn build_listed(
    texts: &Texts,
    kinds: &Kinds,
    item: &Content,
    details: &Arc<Lines>,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let Content::Detail { name, value, wrong } = item else {
        return build(texts, kinds, item, false, bound);
    };
    let color = if *wrong { WRONG } else { look::color::LABEL };
    let name = wrapped(texts, name, SECONDARY);
    let value = wrapped(texts, &Text::Plain(unparted(&text(texts, value))), color);
    NewWidget::new(Detail::new(name, value, Arc::clone(details))).erased()
}

pub fn build(
    texts: &Texts,
    kinds: &Kinds,
    content: &Content,
    row: bool,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    match content {
        Content::Label(label) => NewWidget::new(Elided::told(text(texts, label))).erased(),
        // The spacers are the gaps (the toolkit's default gap is not added), so the Pages
        // drawer's rows fit its 240 pixels.
        Content::Value { label, value } => value_line(texts, label, value, row).0,
        Content::Button {
            label,
            run,
            enabled,
            tip,
        } => {
            let side = if row { Side::Under } else { Side::Above };
            let press = Press::new(texts, label, run, *enabled, tip.as_ref());
            cut_button(press, side, bound)
        }
        Content::Controls(controls) => beside(texts, controls, bound),
        // An item of a row, which builds it.
        Content::TwoLines { name, .. } => NewWidget::new(Elided::told(text(texts, name))).erased(),
        Content::MainButton {
            label,
            run,
            enabled,
            tip,
        } => {
            let says = main_says(texts, label, tip.as_ref(), *enabled);
            let button = NewWidget::new(MainButton::new(says));
            bound.push((button.id(), Bound::Main(run.clone())));
            button.erased()
        }
        Content::Toggle {
            label,
            on,
            run,
            enabled,
            hint,
        } => {
            let label = text(texts, label);
            let state = (*on, *enabled);
            let Some(hint) = hint else {
                // On a bar's one line it stays whole: there it has a short form of its own.
                let breaking = match row {
                    true => LineBreaking::Overflow,
                    false => LineBreaking::WordWrap,
                };
                return toggle(&label, state, run, breaking, bound);
            };
            let name = text(texts, &Text::Key(TextKey::message("check-note")));
            let mark = NewWidget::new(Tip::new(name, text(texts, hint)));
            let toggle = toggle(&label, state, run, LineBreaking::WordWrap, bound);
            let line = Flex::row()
                .with(toggle, 1.0)
                .with_fixed_spacer(GAP_SMALL.px())
                .with_fixed(mark);
            // The spacer is the gap: the toolkit's own on both its sides is too much for a drawer at
            // its least width.
            NewWidget::new(line).with_props(Gap::ZERO).erased()
        }
        Content::Choice {
            label,
            options,
            chosen,
        } => choice(texts, label, (options, *chosen), (Fill::Text, None), bound),
        Content::Setting {
            label,
            control,
            note,
        } => setting_row(texts, kinds, label, control, note.as_ref(), None, bound),
        Content::Explained { text: line, about } => {
            let line = wrapped(texts, line, SECONDARY);
            bound.push((line.id(), Bound::Note));
            let icon = explain(texts, about);
            bound.push((icon.id(), Bound::Explain));
            NewWidget::new(Explained::new(line.erased(), icon, None)).erased()
        }
        Content::Field {
            label,
            value,
            run,
            key,
        } => {
            let shown = match value {
                serde_json::Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            // The text area under a parent that keeps its edit and the value in effect.
            let label = text(texts, label);
            let field = NewWidget::new(Typed::new(&label, shown));
            let mut line = Line::new();
            // Named by what stands before it, as a setting is, it begins where that one's control does.
            if !label.is_empty() {
                line = line
                    .own(NewWidget::new(Elided::told(label).open()))
                    .space(GAP);
            }
            bound.push((
                field.id(),
                Bound::Field {
                    run: run.clone(),
                    key: key.clone(),
                    many: false,
                },
            ));
            NewWidget::new(line.rest(field)).erased()
        }
        // Under its label: beside it a narrow drawer would leave it no width.
        Content::Lines {
            label,
            value,
            run,
            key,
            focus: _,
        } => {
            let label = text(texts, label);
            let field = NewWidget::new(Typed::lines(&label, value.clone()));
            let (run, key) = (run.clone(), key.clone());
            let many = true;
            bound.push((field.id(), Bound::Field { run, key, many }));
            let mut column = Flex::column().cross_axis_alignment(CrossAxisAlignment::Stretch);
            if !label.is_empty() {
                let label = NewWidget::new(look::wrapping(label));
                column = column.with_fixed(label.with_props(LineBreaking::WordWrap));
            }
            let gap = Gap::new(GAP_SMALL.px());
            NewWidget::new(column.with_fixed(field))
                .with_props(gap)
                .erased()
        }
        Content::Palette(groups) => {
            let tools: Vec<_> = groups.iter().flat_map(|group| &group.items).collect();
            let current = tools.iter().position(|tool| tool.on);
            let enabled: Vec<_> = tools.iter().map(|tool| tool.enabled).collect();
            let mut keys = strip::keys(&enabled, current).into_iter();
            let mut palette = Vec::new();
            for group in groups {
                let buttons = group.items.iter().map(|tool| {
                    let name = text(texts, &tool.label);
                    let (side, icon) = (palette::SIDE, palette::ICON);
                    let button = IconButton::new(tool.icon, &name, tool.on, side, icon);
                    let note = tool.note.as_ref().map(|note| text(texts, note));
                    let button = button.in_palette(text(texts, &group.label), note);
                    let button = button.keys(keys.next().unwrap_or_default());
                    let button = match tool.enabled {
                        true => button,
                        false => button.disabled(),
                    };
                    let button = NewWidget::new(button);
                    bound.push((button.id(), Bound::Run(tool.run.clone())));
                    button
                });
                palette.push((buttons.collect(), group.joined));
            }
            NewWidget::new(Palette::new(palette, title())).erased()
        }
        Content::Picture(shown) => {
            let picture = NewWidget::new(PictureView::new(shown, text(texts, &shown.name)));
            let (panel, id) = (shown.panel.clone(), shown.id.clone());
            bound.push((picture.id(), Bound::Picture { panel, id }));
            picture.erased()
        }
        // Its rows come into their places later (`long_row`).
        Content::Rows(shown) => {
            let rows = NewWidget::new(Rows::new(&long_list(shown), title()));
            bound.push((rows.id(), Bound::Rows));
            rows.erased()
        }
        // The zoom row's form: the ends' text buttons in the places of
        // its minus and plus.
        Content::Slider {
            label,
            at,
            text: shown,
            ends,
            run,
            key,
            max,
        } => {
            // Compact, as high as the zoom row's icon buttons, so the knob keeps its rail at the
            // section's narrowest in either language.
            let [first, last] = ends.each_ref().map(|(name, run)| {
                low_padded(
                    (text(texts, name), run),
                    ENDS_PAD,
                    |hint| Elided::says(hint).open(),
                    bound,
                )
            });
            let percent = text(texts, shown);
            let slider = Slider::new(*at, text(texts, label), percent.clone());
            let slider = NewWidget::new(slider.with_keys());
            bound.push((slider.id(), Bound::Slide(run.clone(), key.clone(), *max)));
            let label = NewWidget::new(Elided::told(percent).open().ended());
            bound.push((label.id(), Bound::Note));
            let row = Line::new().gap(GAP_SMALL).own(first).rest(slider).own(last);
            NewWidget::new(row.column(label, PERCENT)).erased()
        }
        Content::Rail {
            label,
            text: shown,
            at,
            run,
            key,
            range,
        } => {
            let slider = Slider::new(*at, text(texts, label), text(texts, shown));
            let slider = NewWidget::new(slider.with_keys());
            bound.push((slider.id(), Bound::Rail(run.clone(), key.clone(), *range)));
            NewWidget::new(SizedBox::new(slider).width(RAIL.px())).erased()
        }
        Content::Stepped { amount, step } => {
            stepped_line(texts, kinds, amount, *step, false, bound)
        }
        Content::Link { label, tip, run } => {
            let link = NewWidget::new(Link::new(text(texts, label), text(texts, tip)));
            bound.push((link.id(), Bound::Run(run.clone())));
            link.erased()
        }
        // Out of a tool's bar, which lays it out in rows: its items in a row.
        Content::Bar {
            needed,
            last,
            under,
        } => {
            let all = needed.iter().chain(last.as_deref()).chain(under);
            build(
                texts,
                kinds,
                &Content::List(all.cloned().collect()),
                true,
                bound,
            )
        }
        // A tool's button in a panel: the icon as the toolbar draws a tool's,
        // pressed while it is the window's tool, its tip under it; its label beside it.
        Content::Tool {
            icon,
            label,
            tip,
            on,
            run,
        } => {
            let button = IconButton::new(*icon, &text(texts, tip), *on, BAR_BUTTON, ICON_BAR);
            let button = NewWidget::new(button.tip(Side::Under).keys(Keys::Stop));
            bound.push((button.id(), Bound::Run(run.clone())));
            let label = NewWidget::new(Elided::told(text(texts, label)).open());
            let line = Line::new()
                .close()
                .rigid(button)
                .space(GAP_SMALL)
                .own(label);
            NewWidget::new(line).erased()
        }
        Content::Line(first, second) => {
            let button = matches!(**first, Content::Button { .. });
            // Two buttons stand side by side, whichever of them is the panel's main one.
            let close = button || matches!(**first, Content::MainButton { .. });
            // A choice after a swatch of its own name: the name is said once, the field keeps it
            // for a screen reader.
            let named = match (&**first, &**second) {
                (
                    Content::Swatch { label: said, .. },
                    Content::Pick {
                        label,
                        options,
                        chosen,
                    },
                ) if said == label => Some((text(texts, label), picked(texts, options, *chosen))),
                _ => None,
            };
            let first = build(texts, kinds, first, row && button, bound);
            let second = match named {
                Some((name, shown)) => pick_field(&name, shown, bound),
                None => build(
                    texts,
                    kinds,
                    second,
                    row && matches!(**second, Content::Button { .. }),
                    bound,
                ),
            };
            let pair = Pair::new(first, second);
            NewWidget::new(if close { pair.close() } else { pair }).erased()
        }
        Content::Entry {
            label,
            list,
            value,
            takes,
            rows,
            tabs,
            wide,
            ..
        } => {
            let given = text(texts, value);
            let (rows, tabs) = entry_list(texts, rows, tabs.as_ref());
            let (name, list) = (text(texts, label), text(texts, list));
            let field = ComboBox::entry(&name, &list, given, rows).with_tabs(tabs);
            let field = match takes {
                Takes::Angle { .. } => field.wide(DEGREES),
                _ if *wide => field.wide(NOTE_FIELD).yielding(),
                _ => field,
            };
            let field = NewWidget::new(field);
            bound.extend(entry_bound(texts, content).map(|bind| (field.id(), bind)));
            field.erased()
        }
        // `amount` gives one for every amount; the empty label is never made.
        Content::Amount { .. } => amount_line(texts, content, false, bound)
            .unwrap_or_else(|| NewWidget::new(Elided::new(String::new())).erased()),
        Content::Count { .. } => count_field(texts, content, bound).map_or_else(
            || NewWidget::new(Elided::new(String::new())).erased(),
            |(count, _)| count,
        ),
        // `icon_press` gives one for all, so the empty label is never made.
        Content::Press { .. } => icon_press(texts, content, Keys::Stop, bound)
            .unwrap_or_else(|| NewWidget::new(Elided::new(String::new())).erased()),
        Content::Graph(graph) => {
            let axes = graph.axes.each_ref().map(|axis| text(texts, axis));
            let name = text(texts, &graph.label);
            let names = graph.lines.iter().map(|line| text(texts, &line.name));
            let names = names.collect();
            let marks = graph.marks.iter();
            let runs = marks.map(|mark| (mark.run.clone(), mark.key.clone()));
            let bind = Bound::Graph(runs.collect());
            let graph = NewWidget::new(GraphView::new(drawing(graph), name, axes, names));
            bound.push((graph.id(), bind));
            graph.erased()
        }
        Content::Pick {
            label,
            options,
            chosen,
        } => {
            let name = text(texts, label);
            let field = pick_field(&name, picked(texts, options, *chosen), bound);
            let label = NewWidget::new(Elided::told(name).open()).erased();
            NewWidget::new(Pair::new(label, field)).erased()
        }
        Content::Colors {
            label,
            before,
            options,
            chosen,
        } => {
            let label = text(texts, label);
            // One color alone that opens the picker is no choice.
            let opens = match options.as_slice() {
                [(_, _, run)] => (kinds.said)(texts, run),
                _ => None,
            };
            let alone = opens.is_some();
            let mut line = Flex::row().cross_axis_alignment(CrossAxisAlignment::Center);
            let mut keys = strip::keys(&vec![true; options.len()], Some(*chosen)).into_iter();
            let mut stops = Vec::new();
            for (index, (name, color, run)) in options.iter().enumerate() {
                let name = format!("{label}: {}", text(texts, name));
                let square = Swatch::choice(*color, name, index == *chosen).opening(opens.clone());
                let square = NewWidget::new(square.keys(keys.next().unwrap_or_default()));
                stops.push(square.id());
                bound.push((square.id(), Bound::Swatch(run.clone())));
                line = line.with_fixed(square);
            }
            let line = NewWidget::new(line).with_props(Gap::ZERO);
            let line = if alone {
                line.erased()
            } else {
                let line = Strip::new(line, Axis::Horizontal, stops, label).of_a_choice();
                NewWidget::new(line).erased()
            };
            match before {
                Some(before) => {
                    let before = build(texts, kinds, before, false, bound);
                    NewWidget::new(Pair::new(before, line)).erased()
                }
                None => line,
            }
        }
        // Rows in a list of their own, within a tool's settings: back to back, each across
        // the list's width, as a section's.
        Content::List(items) if items.iter().any(|item| matches!(item, Content::Row { .. })) => {
            let details = details(texts, items);
            let build = |item| listed(item, build_listed(texts, kinds, item, &details, bound));
            let items = items.iter().map(build).collect();
            let (stretch, gap) = (true, Length::ZERO);
            NewWidget::new(Listing::new(title(), Lay { stretch, gap }, items)).erased()
        }
        Content::List(items) => {
            if row {
                let line = items.iter().fold(Line::new(), |line, item| {
                    // Of an item a button asks where it stands, for the side of its tooltip, and a
                    // value, for a bar has no second line for it.
                    let bar = matches!(item, Content::Button { .. } | Content::Value { .. });
                    line.own(build(texts, kinds, item, bar, bound))
                        .space(GAP_LARGE)
                });
                return NewWidget::new(line).erased();
            }
            let mut list = Flex::column().cross_axis_alignment(CrossAxisAlignment::Start);
            for item in items {
                list = list.with_fixed(build(texts, kinds, item, false, bound));
            }
            NewWidget::new(list).erased()
        }
        // The whole of a drawer, which the frame takes apart.
        Content::Parts {
            head, items, foot, ..
        } => {
            let all = head.iter().chain(items).chain(foot);
            build(
                texts,
                kinds,
                &Content::List(all.cloned().collect()),
                row,
                bound,
            )
        }
        Content::Tree(nodes) => {
            let mut column = Flex::column().cross_axis_alignment(CrossAxisAlignment::Start);
            tree(texts, kinds, nodes, 0, &mut column, bound);
            NewWidget::new(column).erased()
        }
        Content::Swatch { color, label, run } => {
            let label = text(texts, label);
            let square = square(texts, kinds, (color, &label), run, Keys::Stop, bound);
            swatch(square, label, SIGN_APART, None).0
        }
        Content::Swatches { colors, label } => {
            swatch(
                NewWidget::new(Swatch::of(colors, false)),
                text(texts, label),
                GAP,
                None,
            )
            .0
        }
        Content::Eye {
            label,
            on,
            run,
            enabled,
        } => {
            let label = text(texts, label);
            eye(&label, (*on, *enabled), run, Keys::Stop, bound).erased()
        }
        Content::Fold {
            depth,
            folded,
            run,
            label,
        } => {
            let indent = INDENT * f64::from(*depth);
            let line = Flex::row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .with_fixed_spacer(indent.px());
            let line = match folded {
                Some(folded) => {
                    let name = text(texts, label);
                    line.with_fixed(triangle(texts, &name, indent, *folded, run.as_ref(), bound))
                }
                None => line.with_fixed_spacer(ICON.px()),
            };
            NewWidget::new(line).with_props(Gap::ZERO).erased()
        }
        Content::Mark { icon, label, level } => {
            let mark = IconMark::new(*icon, text(texts, label), level_color(*level));
            NewWidget::new(mark).erased()
        }
        Content::Cells {
            texts: cells,
            original,
        } => {
            let cells = cells.iter().map(|cell| text(texts, cell)).collect();
            let cells = NewWidget::new(Cells::new(cells, *original));
            bound.push((cells.id(), Bound::Cells));
            cells.erased()
        }
        Content::Rule => NewWidget::new(Rule).erased(),
        Content::Part { text: name, mark } => {
            let label = NewWidget::new(Elided::told(text(texts, name)).open().color(SECONDARY));
            let mut line = Line::new().own(label).space(GAP).rest(NewWidget::new(Rule));
            if let Some((icon, tip)) = mark {
                let mark = NewWidget::new(IconMark::new(*icon, text(texts, tip), INK));
                line = line.space(GAP_SMALL).rigid(mark);
            }
            NewWidget::new(line).erased()
        }
        Content::Heading {
            text: name,
            tip,
            right,
            button,
        } => {
            let name = NewWidget::new(Elided::told(text(texts, name)).open());
            let mut line = Line::new().close().own(name);
            if let Some(tip) = tip {
                let name = text(texts, &Text::Key(TextKey::message("check-note")));
                let tip = NewWidget::new(Tip::new(name, text(texts, tip)));
                bound.push((tip.id(), Bound::Tip));
                line = line.space(GAP_SMALL).rigid(tip);
            }
            let mut side = Line::new().close();
            if let Some(right) = right {
                let right =
                    NewWidget::new(Elided::told(text(texts, right)).open().color(SECONDARY));
                bound.push((right.id(), Bound::Note));
                side = side.own(right);
            }
            if let Some(button) = button {
                let button = low(texts, button, bound);
                side = side.space(GAP).own(button);
            }
            let [line, side] = [line, side].map(|line| NewWidget::new(line).erased());
            NewWidget::new(Pair::new(line, side)).erased()
        }
        Content::Middle(label) => NewWidget::new(Elided::middle(text(texts, label))).erased(),
        Content::Name(name) => name_column(texts, name).0,
        // Out of a list of rows and of a hint: in the column of 86, which every such line has.
        Content::Detail { .. } => build_listed(texts, kinds, content, &details(texts, &[]), bound),
        Content::Buttons {
            depth,
            first,
            second,
        } => {
            let first = low(texts, first, bound);
            let buttons = match second {
                Some(second) => {
                    let pair = Pair::new(first, low(texts, second, bound)).close();
                    NewWidget::new(pair).erased()
                }
                None => first,
            };
            let indent = Padding::left((INDENT * f64::from(*depth)).px());
            NewWidget::new(SizedBox::new(buttons))
                .with_props(indent)
                .erased()
        }
        Content::Note(note) | Content::Warning(note) => {
            let label = wrapped(texts, note, note_color(content));
            bound.push((label.id(), Bound::Note));
            label.erased()
        }
        Content::Under { text, run } => {
            let text = build(texts, kinds, text, false, bound);
            let under = NewWidget::new(UnderRow::new(text));
            bound.push((
                under.id(),
                Bound::Row {
                    run: Some(run.clone()),
                    context: None,
                    hover: None,
                    tree: None,
                    eye: None,
                    fold: None,
                    under: true,
                },
            ));
            under.erased()
        }
        Content::Whole(shown) => wrapped(texts, shown, look::color::LABEL).erased(),
        // Across the width it is offered, a flex row asking for all of it: the text cut before
        // the slot at the right end, which is there in every state.
        Content::Tipped { label, tip, remove } => {
            let label = Elided::new(text(texts, label)).tip(Some(text(texts, tip)));
            let slot = match remove {
                Some(remove) => SizedBox::new(build(texts, kinds, remove, false, bound)),
                None => SizedBox::empty(),
            };
            let slot = NewWidget::new(slot.size(SLOT.px(), SLOT.px()));
            let line = Flex::row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .with(NewWidget::new(label), 1.0)
                .with_fixed(slot);
            NewWidget::new(line).with_props(Gap::ZERO).erased()
        }
        Content::Facts {
            lead,
            name,
            warn,
            right,
            lines,
        } => {
            // the head as an ink row's swatch and name,
            // or the name alone, a place at the right where there is one; the lines as
            // `Content::Detail`'s without the indent.
            let shown = text(texts, name);
            let title = Elided::new(shown.clone()).tip(Some(shown));
            let title = if *warn { title.color(WARNING) } else { title };
            let title = NewWidget::new(title).erased();
            let mut head = Line::new().close();
            if let Lead::Swatch(color) = lead {
                let square = square(texts, kinds, (color, ""), &None, Keys::None, bound);
                head = head.rigid(square).space(GAP);
            }
            head = head.rest(title);
            if let Some(right) = right {
                let right =
                    NewWidget::new(Elided::told(text(texts, right)).open().color(SECONDARY));
                head = head.space(GAP).own(right);
            }
            let head = NewWidget::new(head).erased();
            let value = look::color::LABEL;
            let lines = lines
                .iter()
                .flat_map(|line| match line {
                    Fact::Line {
                        name,
                        value: shown,
                        warn,
                    } => {
                        // A remark has no name row.
                        let name = (!text(texts, name).is_empty())
                            .then(|| wrapped(texts, name, SECONDARY));
                        let color = if *warn { WARNING } else { value };
                        vec![FactRow::Line(name, wrapped(texts, shown, color))]
                    }
                    Fact::Table { heads, rows } => {
                        let cells = |cells: &[Text], color| {
                            cells
                                .iter()
                                .map(|cell| wrapped(texts, cell, color))
                                .collect()
                        };
                        let rows = rows.iter().map(|row| FactRow::Row(cells(row, value)));
                        [FactRow::Heads(cells(heads, SECONDARY))]
                            .into_iter()
                            .chain(rows)
                            .collect()
                    }
                })
                .collect();
            NewWidget::new(Facts::new(head, lines, NAME)).erased()
        }
        Content::Sortable { rows, keys, run } => {
            let mut inner = Vec::new();
            let rows = (0..)
                .zip(rows)
                .map(|(index, row)| {
                    let mut row = build(texts, kinds, row, false, &mut inner);
                    stand(&mut row, index);
                    row
                })
                .collect();
            // The swatches keep the pointer they capture: their click opens the picker.
            let capturing = inner
                .iter()
                .filter(|(_, bound)| matches!(bound, Bound::Swatch(_)))
                .map(|(id, _)| *id)
                .collect();
            bound.extend(inner);
            let platform = ifpdf_program::keys::Platform::current();
            let [up, down, menu] = crate::inner::key_events::item_keys(platform);
            let own = crate::inner::key_events::platform(platform);
            let about = Text::Message {
                key: TextKey::message("inks-keys"),
                args: vec![("up", up), ("down", down), ("menu", menu)],
            };
            let said = [title(), text(texts, &about)];
            let list = Sortable::new(rows, keys.clone(), capturing, own, said);
            let list = NewWidget::new(list);
            bound.push((list.id(), Bound::Sortable(*run)));
            list.erased()
        }
        Content::Row {
            items,
            selected,
            dimmed,
            tooltip,
            run,
            context,
            tree,
            hover,
            stop,
        } => {
            let tooltip = tooltip.as_ref().map(|tip| text(texts, tip));
            // A line of words under a row with a mark, which runs nothing, says what that row is of
            // (the Extensions tab): it is read whole, wrapped, the row as high as it.
            let says = match &items[..] {
                [Content::Mark { icon, .. }, Content::Label(says)]
                    if *icon == Icon::NONE && run.is_none() && tree.is_none() =>
                {
                    Some(text(texts, says))
                }
                _ => None,
            };
            let notes =
                (items.iter()).all(|item| matches!(item, Content::Note(_) | Content::Warning(_)));
            // The buttons of an extension's row, one or two alone under it: as high as they, clear
            // of the rows above and under by as much as their texts are.
            let button = matches!(
                &items[..],
                [Content::Mark { icon, .. }, Content::Button { .. }]
                    | [Content::Mark { icon, .. }, Content::Button { .. }, Content::Button { .. }]
                    if *icon == Icon::NONE && run.is_none() && tree.is_none()
            );
            // Of two the second goes with the first, under it where both do not fit.
            let second = items.get(2).filter(|_| button);
            // The buttons of an extension's pages of settings behind its switch.
            let owner = match &items[..] {
                [
                    Content::Mark { label, .. },
                    Content::Toggle { .. },
                    Content::Button { .. },
                    ..,
                ] => Some(text(texts, label)),
                _ => None,
            };
            // The words after a row's name, which go under it where they leave it too little.
            //
            let name = (items.iter()).position(|item| matches!(item, Content::Label(_)));
            let words = (name.filter(|_| tree.is_none()))
                .and_then(|at| items.get(at + 1..))
                .filter(|words| !words.is_empty())
                .filter(|words| words.iter().all(|item| matches!(item, Content::Note(_))));
            // Its name where that is of two lines: what stands beside it has another form then.
            let two = items.iter().find_map(|item| match item {
                Content::TwoLines { name, .. } => Some(text(texts, name)),
                _ => None,
            });
            let controls = (items.iter()).any(|item| matches!(item, Content::Controls(_)));
            let mut line = Line::new().close();
            // Of such a row the switch and, beside it or under it, its buttons.
            let mut pages = None;
            let row_keys = content.takes_keys();
            // What of the row's own takes the focus: none in a tree, whose rows alone have the keys, and
            // in a flat list what the row's arrows lead to.
            let list = tree.is_none() && row_keys && stop.is_some();
            let keys = match tree {
                Some(_) => Keys::None,
                None if list => Keys::Arrows,
                None => Keys::Stop,
            };
            let mut inner = Vec::new();
            // What names the row for a screen reader: its words in their order, a name with
            // its value, or with none its switch's or its field's; the first is its own name.
            let (mut named, mut held) = (Vec::new(), None);
            let mut own_name = None;
            // What else a press on is one on the row: what holds its words, and words that do not name it.
            let mut title = Vec::new();
            let mut locked = Vec::new();
            let first = bound.len();
            // Where the last square without words ends: such a one takes its own width and names
            // nothing.
            let mut bare = None;
            let apart = items.len() - usize::from(second.is_some()) - words.map_or(0, <[_]>::len);
            for (index, item) in items.iter().take(apart).enumerate() {
                if index > 0 && pages.is_none() {
                    line = line.space(GAP_SMALL);
                }
                line = match item {
                    // The switch, a name longer than the line wrapped, and the buttons at the row's
                    // right end, under it where both do not fit.
                    Content::Toggle {
                        label,
                        on,
                        run,
                        enabled,
                        ..
                    } if owner.is_some() => {
                        let (label, state) = (text(texts, label), (*on, *enabled));
                        let (switch, words) =
                            switch(&label, state, run, LineBreaking::WordWrap, bound);
                        held = Some(words);
                        pages = Some((NewWidget::new(Align::left(switch)).erased(), None));
                        line
                    }
                    // The name is said once.
                    Content::Toggle {
                        label,
                        on,
                        run,
                        enabled,
                        hint: None,
                    } if two.is_some() && two == Some(text(texts, label)) => {
                        let name = text(texts, label);
                        let state = (*on, *enabled);
                        line.rigid(bare_check(&name, String::new(), state, run, bound))
                    }
                    Content::Controls(controls) => line.rest(beside(texts, controls, bound)),
                    // The indent is a part that gives way, after the controls have.
                    //
                    Content::Fold {
                        depth,
                        folded,
                        run,
                        label,
                    } if controls => {
                        let indent = INDENT * f64::from(*depth);
                        let room = NewWidget::new(Elided::new("").heard(false));
                        let line = line.column(room, indent);
                        match folded {
                            Some(folded) => {
                                let name = text(texts, label);
                                let run = run.as_ref();
                                line.rigid(triangle(texts, &name, indent, *folded, run, bound))
                            }
                            None => line.space(ICON),
                        }
                    }
                    Content::TwoLines { name, more } => {
                        let name = text(texts, name);
                        own_name.get_or_insert_with(|| name.clone());
                        let tip = tooltip.clone().filter(|tip| !name.ends_with(tip));
                        let name = NewWidget::new(cut(name, tip));
                        named.push(name.id());
                        let more = more.as_ref().map(|more| {
                            let gray = match *selected {
                                true => look::color::SECONDARY_ON_CURRENT,
                                false => SECONDARY,
                            };
                            let more = Elided::told(text(texts, more)).color(gray);
                            let more = NewWidget::new(more);
                            named.push(more.id());
                            more
                        });
                        let lines = NewWidget::new(TwoLines::new(name, more));
                        title.push(lines.id());
                        line.rest(lines)
                    }
                    Content::Picture(shown) => {
                        let high = match two {
                            Some(_) => two_lines::HIGH,
                            None => TEXT_LINE,
                        };
                        let name = text(texts, &shown.name);
                        let picture = NewWidget::new(PictureView::new(shown, name).still(high));
                        bound.push((picture.id(), Bound::Still));
                        line.own(picture)
                    }
                    Content::Toggle {
                        label,
                        on,
                        run,
                        enabled,
                        hint: None,
                    } => {
                        let (label, state) = (text(texts, label), (*on, *enabled));
                        let (switch, words) =
                            switch(&label, state, run, LineBreaking::WordWrap, bound);
                        held = Some(words);
                        line.own(switch)
                    }
                    Content::Button {
                        label,
                        run,
                        enabled,
                        tip,
                    } if let Some(owner) = &owner => {
                        let press = Press::new(texts, label, run, *enabled, tip.as_ref());
                        // Whose settings it opens, for a screen reader: many rows have one alike.
                        let said = press.said(Some(owner));
                        let hint = Hint::new(press.shown.clone());
                        let button = low_face(&hint, said, *enabled);
                        let button = tipped(button, press, Some(hint), Side::Above, bound);
                        let button = SizedBox::new(button).height(BUTTON.px());
                        let button = NewWidget::new(Held {
                            inner: NewWidget::new(button).erased().to_pod(),
                        });
                        if let Some((_, before)) = &mut pages {
                            *before = Some(match before.take() {
                                None => button.erased(),
                                Some(before) => {
                                    let two = Pair::new(before, button.erased()).beside();
                                    NewWidget::new(two).erased()
                                }
                            });
                        }
                        line
                    }
                    Content::Press { enabled, .. }
                        if let Some(button) = icon_press(texts, item, keys, bound) =>
                    {
                        inner.extend(enabled.then(|| button.id()));
                        line.rigid(button)
                    }
                    Content::Eye {
                        label,
                        on,
                        run,
                        enabled,
                    } => {
                        let eye = eye(&text(texts, label), (*on, *enabled), run, keys, bound);
                        // In a tree a left click on the row may choose it: not one on a locked eye.
                        locked.extend((tree.is_some() && !enabled).then(|| eye.id()));
                        inner.extend(enabled.then(|| eye.id()));
                        line.rigid(eye)
                    }
                    // A first empty mark stands for a missing eye, before a switch for a
                    // missing icon, so that the switches of a list stand in one column.
                    Content::Mark { icon, .. } if index == 0 && *icon == Icon::NONE => {
                        let switch = matches!(items.get(1), Some(Content::Toggle { .. }));
                        line.space(if switch { ICON } else { BUTTON })
                    }
                    // In a layer's row the eye stands after the fold, before the printer.
                    Content::Mark { icon, .. }
                        if index == 1
                            && *icon == Icon::NONE
                            && matches!(items.first(), Some(Content::Fold { .. }))
                            && matches!(items.get(2), Some(Content::Mark { .. })) =>
                    {
                        line.space(BUTTON)
                    }

                    Content::Swatch { color, label, run } => {
                        let label = text(texts, label);
                        let mut square = square(texts, kinds, (color, &label), run, keys, bound);
                        inner.extend(run.is_some().then(|| square.id()));
                        if label.is_empty() {
                            bare = Some(line.len() + 1);
                            square.widget.set_tip(tooltip.clone());
                            line.rigid(square)
                        } else {
                            own_name.get_or_insert_with(|| label.clone());
                            // The row's tooltip is its name's: the toolkit never asks the row.
                            let (named_square, name) = swatch(square, label, GAP, tooltip.clone());
                            named.push(name);
                            title.push(named_square.id());
                            line.rest(named_square)
                        }
                    }
                    Content::Swatches { colors, label } => {
                        let mut square = NewWidget::new(Swatch::of(colors, false));
                        let label = text(texts, label);
                        if label.is_empty() {
                            bare = Some(line.len() + 1);
                            square.widget.set_tip(tooltip.clone());
                            line.rigid(square)
                        } else {
                            own_name.get_or_insert_with(|| label.clone());
                            let (named_square, name) = swatch(square, label, GAP, tooltip.clone());
                            named.push(name);
                            title.push(named_square.id());
                            line.rest(named_square)
                        }
                    }
                    Content::Button { .. } if let Some(second) = second => {
                        let first = at_own_width(build(texts, kinds, item, false, bound));
                        let second = at_own_width(build(texts, kinds, second, false, bound));
                        line.rest(NewWidget::new(Pair::new(first, second).beside()))
                    }
                    Content::Label(_) if says.is_some() => {
                        let says = Text::Plain(says.clone().unwrap_or_default());
                        line.rest(wrapped(texts, &says, look::color::LABEL))
                    }
                    // The row's tooltip is its label's too, as with a swatch; where the label
                    // ends with it, it only repeats the label and shows while that is cut,
                    // as the label does where the row has none.
                    Content::Label(label) => {
                        let label = text(texts, label);
                        let more = tooltip.clone().filter(|tip| !label.ends_with(tip));
                        own_name.get_or_insert_with(|| label.clone());
                        let label = NewWidget::new(cut(label, more)).erased();
                        named.push(label.id());
                        let label = match words {
                            Some(words) => {
                                let words = notes_line(texts, words, &mut named);
                                title.push(words.id());
                                let pair = Pair::new(label, words).least(NAME_LEAST);
                                let pair = NewWidget::new(pair);
                                title.push(pair.id());
                                pair.erased()
                            }
                            None => label,
                        };
                        line.rest(label)
                    }
                    Content::Middle(name) => {
                        own_name.get_or_insert_with(|| text(texts, name));
                        let name = build(texts, kinds, item, false, bound);
                        named.push(name.id());
                        line.rest(name)
                    }
                    Content::Count { .. }
                        if let Some((field, words)) = count_field(texts, item, bound) =>
                    {
                        held = Some(words);
                        match two {
                            Some(_) => line.own(field),
                            None => line.rest(field),
                        }
                    }
                    Content::Value { label, value } => {
                        let (value, words) = value_line(texts, label, value, true);
                        named.extend(words);
                        title.push(value.id());
                        line.own(value)
                    }
                    // After a word of the same line, what says more of it takes the rest and is cut
                    // at the row's end.
                    Content::Note(note) if notes && index > 0 && index + 1 == items.len() => {
                        let more = Elided::told(text(texts, note)).color(SECONDARY);
                        let more = NewWidget::new(more);
                        named.push(more.id());
                        line.rest(more)
                    }
                    // A row is one line high.
                    Content::Note(note) | Content::Warning(note) => {
                        let words = Elided::told(text(texts, note))
                            .open()
                            .color(note_color(item));
                        let words = NewWidget::new(words);
                        bound.push((words.id(), Bound::Note));
                        named.push(words.id());
                        line.own(words)
                    }
                    // At the end of a layer's row the name gives way first, then the count, and a mark
                    // never.
                    Content::Mark { .. } if tree.is_some() => {
                        line.rigid(build(texts, kinds, item, false, bound))
                    }
                    Content::Cells {
                        texts: cells,
                        original,
                    } if tree.is_some() && matches!(items.last(), Some(Content::Mark { .. })) => {
                        let cells = cells.iter().map(|cell| text(texts, cell)).collect();
                        let cells = NewWidget::new(Cells::new(cells, *original).close());
                        bound.push((cells.id(), Bound::Cells));
                        named.push(cells.id());
                        line.own(cells)
                    }
                    Content::Cells { .. } => {
                        let words = build(texts, kinds, item, false, bound);
                        named.push(words.id());
                        line.own(words)
                    }
                    Content::Own(own) if own.stands() == Stands::Words => {
                        let words = build(texts, kinds, item, false, bound);
                        named.push(words.id());
                        line.own(words)
                    }
                    Content::Name(name) => {
                        let (name, words) = name_column(texts, name);
                        title.extend([name.id(), words]);
                        line.own(name)
                    }
                    Content::Whole(_) => {
                        let words = build(texts, kinds, item, false, bound);
                        title.push(words.id());
                        line.own(words)
                    }
                    _ => line.own(build(texts, kinds, item, false, bound)),
                };
            }
            let paged = pages.is_some();
            if let Some((switch, Some(buttons))) = pages {
                line = line.rest(NewWidget::new(Pair::new(switch, buttons)));
            }
            // With nothing else to take the rest, the room after the last such square does, so that
            // the row stays filled: what follows keeps to its right end. The row's tooltip is there.
            if let Some(at) = bare.filter(|_| !line.rests()) {
                let room = NewWidget::new(Elided::new("").tip(tooltip.clone()).heard(false));
                title.push(room.id());
                line = line.rest_at(at, room);
            }
            // A left press on a box with its words is the box's alone, not the row's command too.
            if run.is_some() {
                let boxes = items.iter().filter_map(|item| match item {
                    Content::Toggle { run, .. } => Some(run),
                    _ => None,
                });
                let boxes = Vec::from_iter(boxes);
                let own = bound
                    .iter()
                    .skip(first)
                    .filter_map(|(id, bound)| match bound {
                        Bound::Run(run) if boxes.contains(&run) => Some(*id),
                        _ => None,
                    });
                locked.extend(own);
            }
            // A last mark keeps the panel's margin to the row's right edge.
            if matches!(items.last(), Some(Content::Mark { .. })) {
                line = line.space(PANEL_MARGIN);
            }
            let summary = items
                .iter()
                .any(|item| matches!(item, Content::Swatches { .. }));
            // What of its own goes on in a second line where the row is narrow.
            let folds = |item: &Content| match item {
                Content::Own(own) => own.stands() == Stands::High,
                item => matches!(
                    item,
                    Content::Toggle { .. }
                        | Content::Pick { .. }
                        | Content::Colors { .. }
                        | Content::Heading { .. }
                        | Content::Setting { .. }
                        | Content::Amount { check: Some(_), .. }
                        | Content::Tree(_)
                        | Content::Tipped { .. }
                        | Content::Name(_)
                        | Content::Graph(_)
                        | Content::Detail { .. }
                        | Content::Buttons { .. }
                        | Content::Whole(_)
                        | Content::Under { .. }
                        | Content::Explained { .. }
                        | Content::Group { .. }
                        | Content::Palette(_)
                        | Content::TwoLines { .. }
                        | Content::Controls(_)
                        | Content::Line(..)
                ),
            };
            // With the 3 a row that grows keeps above and under what it holds: 4.
            let air = if button { 1.0 } else { 0.0 };
            let own = Bound::Row {
                run: run.clone(),
                context: context.clone(),
                hover: hover.clone(),
                tree: tree.map(|tree| Branch::of(tree, items)),
                eye: eye_of(items).filter(|_| tree.is_none()),
                fold: fold_of(items).filter(|_| tree.is_none() && run.is_none()),
                under: false,
            };
            title.extend(&named);
            // A switch's or a field's words are a control's: they name the row, and are not its title.
            if named.is_empty() && !of_above(content) {
                named.extend(held);
            }
            // Nobody hears an eye that has no focus: in a tree its row says it.
            let off = |item: &Content| matches!(item, Content::Eye { on: false, .. });
            let hidden = tree.is_some() && items.iter().any(off);
            let hidden = hidden.then(|| text(texts, &Text::Key(TextKey::message("row-hidden"))));
            let said = said_of(tooltip.as_deref(), own_name.as_ref());
            let said = Vec::from_iter([hidden, said].into_iter().flatten());
            let choice = tree.is_some() && row_keys || list && run.is_some();
            let chosen = choice.then(|| text(texts, &Text::Key(TextKey::message("row-selected"))));
            let mut row = ListRow::new(
                NewWidget::new(line)
                    .with_props(Padding::from_vh(air.px(), Length::ZERO))
                    .erased(),
                *selected,
                *dimmed,
                summary,
                (!said.is_empty()).then(|| said.join("\n")),
            )
            .named(named)
            .title(title)
            .off(locked)
            .tree(tree.map(|tree| (tree.level, tree.expanded)))
            .hover(hover.is_some())
            .grows(says.is_some() || button || paged || words.is_some() || items.iter().any(folds))
            .keys(row_keys)
            .chosen(chosen)
            .stop(stop.unwrap_or(tree.is_none()));
            if list {
                row = row.list(inner);
            }
            let row = NewWidget::new(row);
            bound.push((row.id(), own));
            row.erased()
        }
        Content::Group { .. } => {
            let build = |texts: &Texts, kinds: &Kinds, content: &Content, bound: &mut Vec<_>| {
                build(texts, kinds, content, false, bound)
            };
            group(texts, kinds, content, build, bound)
        }
        Content::Own(own) => (kinds.build)(texts, own, bound),
    }
}

/// A [`Content::Group`], what is in it built by `inside`.
fn group(
    texts: &Texts,
    kinds: &Kinds,
    group: &Content,
    inside: impl Fn(&Texts, &Kinds, &Content, &mut Vec<(WidgetId, Bound)>) -> NewWidget<dyn Widget>,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let mut column = Flex::column().cross_axis_alignment(CrossAxisAlignment::Start);
    let Content::Group {
        title,
        folded,
        run,
        side,
        content,
    } = group
    else {
        return NewWidget::new(column).erased();
    };
    let title = text(texts, title);
    let icon = if *folded { FOLDED } else { UNFOLDED };
    let fold = IconButton::new(icon, &title, false, BUTTON, ICON);
    let fold = NewWidget::new(
        fold.tip(Side::Left)
            .keys(Keys::Stop)
            .folding(!*folded, fold_word(texts, *folded)),
    );
    bound.push((fold.id(), Bound::Run(run.clone())));
    let line = Flex::row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .with_fixed(fold)
        .with(NewWidget::new(Elided::told(title)), 1.0);
    let line = NewWidget::new(line);
    // At the panel's least width the side, a choice, goes under the title.
    let line = match side {
        Some(side) => {
            let line = line.erased();
            let side = build(texts, kinds, side, false, bound);
            NewWidget::new(Pair::new(line, side)).erased()
        }
        None => line.erased(),
    };
    column = column.with_fixed(line);
    if !*folded {
        let inner = inside(texts, kinds, content, bound);
        // A graph has its own room for the numbers at its left.
        let own = matches!(**content, Content::Graph(_));
        let indent = Padding::left(if own { 0.0 } else { INDENT }.px());
        column = column.with_fixed(NewWidget::new(wrap(inner)).with_props(indent));
    }
    NewWidget::new(column).erased()
}

/// Whether the row `item` speaks of the row above it: led by a mark with no icon and no words,
/// it runs nothing and holds a text or buttons. The empty mark of an extension without an icon has a
/// word, its name: that row is one of its own.
fn of_above(item: &Content) -> bool {
    let Content::Row {
        items,
        run: None,
        tree: None,
        ..
    } = item
    else {
        return false;
    };
    let empty = Text::Plain(String::new());
    let led = |mark: &Content| matches!(mark, Content::Mark { icon, label, .. } if *icon == Icon::NONE && *label == empty);
    let says = |item: &Content| matches!(item, Content::Label(_) | Content::Button { .. });
    matches!(&items[..], [mark, rest @ ..] if led(mark) && !rest.is_empty() && rest.iter().all(says))
}

/// Whether what a fold opens is open, in a word for a screen reader.
pub fn fold_word(texts: &Texts, folded: bool) -> String {
    let key = if folded {
        "fold-collapsed"
    } else {
        "fold-expanded"
    };
    text(texts, &Text::Key(TextKey::message(key)))
}

/// The button that opens and closes a row `indent` from its list's edge.
fn triangle(
    texts: &Texts,
    name: &str,
    indent: f64,
    folded: bool,
    run: Option<&Invocation>,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<IconButton> {
    let icon = if folded { FOLDED } else { UNFOLDED };
    let fold = IconButton::new(icon, name, false, ICON, ICON).tip(Side::Left);
    // Its tooltip clear of the eyes after the folds, of a row one deeper too.
    let eye = ICON + INDENT + GAP_SMALL + BUTTON;
    fold.set_group(Rect::new(-indent, 0.0, eye, ICON));
    let fold = NewWidget::new(fold.folding(!folded, fold_word(texts, folded)));
    bound.extend(run.map(|run| (fold.id(), Bound::Run(run.clone()))));
    fold
}




fn beside(
    texts: &Texts,
    controls: &[Control],
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let numbers = (controls.iter()).all(|control| matches!(control, Control::Number { .. }));
    let first = if numbers {
        controls.len().div_ceil(2)
    } else {
        1
    };
    let words = (controls.iter()).rposition(|control| matches!(control, Control::Words { .. }));
    let line = || {
        let line = Line::new().gap(GAP_SMALL);
        line.folding(f64::INFINITY).across()
    };
    let (mut over, mut under) = (line(), line());
    for (at, one) in controls.iter().enumerate() {
        let one = control(texts, one, bound);
        let to = if at < first { &mut over } else { &mut under };
        let own = std::mem::take(to);
        *to = match words == Some(at) {
            true => own.rest(one),
            false => own.own(one),
        };
    }
    if controls.len() == 1 {
        return NewWidget::new(over).erased();
    }
    let both = [over, under].into_iter().fold(line(), |both, part| {
        let rests = part.rests();
        let part = NewWidget::new(part);
        if rests {
            both.rest(part)
        } else {
            both.own(part)
        }
    });
    NewWidget::new(both).erased()
}

/// One of [`beside`], its name for a screen reader alone.
fn control(
    texts: &Texts,
    control: &Control,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    match control {
        Control::Pick {
            label,
            options,
            chosen,
        } => {
            let (given, rows) = picked(texts, options, *chosen);
            let field = NewWidget::new(ComboBox::pick(&text(texts, label), given, rows).tight());
            bound.push((field.id(), Bound::Pick));
            field.erased()
        }
        Control::Number {
            label,
            before,
            value,
            unit,
            decimals,
            range,
            length,
            run,
            key,
        } => {
            let unit = text(texts, unit);
            let given = (number_text(value, *decimals), *decimals);
            let field = Amount::showing(text(texts, label), None, given, unit.clone(), true);
            let field = field.bare().echoing();
            let range = range.filter(|_| length.is_none());
            let field = match range {
                Some(range) => field.within(range, *decimals),
                None => field,
            };
            let field = NewWidget::new(field);
            let takes = NumberField {
                decimals: *decimals,
                range,
                length: length.clone().map(|field| (field, unit_words(texts))),
                unit,
            };
            let own = Bound::Number {
                run: run.clone(),
                key: key.clone(),
                takes,
                shown: value.clone(),
            };
            bound.push((field.id(), own));
            match before {
                Some(before) => {
                    let word = NewWidget::new(Elided::new(text(texts, before)).heard(false));
                    let line = Line::new().gap(GAP_SMALL).rigid(word).own(field);
                    NewWidget::new(line).erased()
                }
                None => field.erased(),
            }
        }
        Control::Words {
            label,
            value,
            rows,
            run,
            key,
        } => {
            let (name, given) = (text(texts, label), text(texts, value));
            let (rows, _) = entry_list(texts, rows, None);
            let listed = !rows.is_empty();
            let field = ComboBox::entry(&name, &name, given.clone(), rows).filling();
            let field = match listed {
                true => field.reading(),
                false => field.yielding(),
            };
            let field = NewWidget::new(field);
            let own = Bound::Entry {
                run: run.clone(),
                key: key.clone(),
                length: None,
                angle: None,
                given,
                entered: None,
            };
            bound.push((field.id(), own));
            field.erased()
        }
    }
}

/// What `item`, whose own widget is `built`, is to the column it stands in: a row of words, a
/// switch or a field is one of a list, for these name it.
pub fn kind(item: &Content, built: WidgetId) -> Kind {
    let names = |item: &Content| match item {
        Content::Own(own) => own.stands() == Stands::Words,
        item => matches!(
            item,
            Content::Label(_)
                | Content::Middle(_)
                | Content::Swatch { .. }
                | Content::Swatches { .. }
                | Content::Note(_)
                | Content::Warning(_)
                | Content::Value { .. }
                | Content::Cells { .. }
                | Content::Count { .. }
                | Content::TwoLines { .. }
                | Content::Toggle { hint: None, .. }
        ),
    };
    match item {
        Content::Row { tree: Some(_), .. } => Kind::Branch,
        Content::Row { .. } if of_above(item) => Kind::Text,
        Content::Row { items, .. } if items.iter().any(names) => Kind::Row(built),
        Content::Own(own) if own.stands() == Stands::Row => Kind::Row(built),
        Content::Note(_) | Content::Warning(_) | Content::Whole(_) | Content::Under { .. } => {
            Kind::Text
        }
        _ => Kind::Other,
    }
}

/// A row's number and the text in it, which has its name; none of any other content.
fn count_field(
    texts: &Texts,
    content: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> Option<(NewWidget<dyn Widget>, WidgetId)> {
    let Content::Count {
        label,
        value,
        unit,
        run,
        key,
    } = content
    else {
        return None;
    };
    let count = Amount::count(text(texts, label), value.clone(), text(texts, unit));
    let words = count.area();
    let count = NewWidget::new(count);
    let bind = Bound::Count {
        run: run.clone(),
        key: key.clone(),
        given: value.clone(),
    };
    bound.push((count.id(), bind));
    Some((count.erased(), words))
}

/// `item`, built as `widget`, for a [`Listing`].
pub fn listed(item: &Content, widget: NewWidget<dyn Widget>) -> Item {
    let kind = kind(item, widget.id());
    Item { widget, kind }
}

/// What a screen reader says of a row after its `name`: its tooltip `tip` without a first line that is
/// that name.
pub fn said_of(tip: Option<&str>, name: Option<&String>) -> Option<String> {
    let tip = tip?;
    let (first, rest) = tip.split_once('\n').unwrap_or((tip, ""));
    let said = if Some(first) == name.map(String::as_str) {
        rest.trim_start_matches('\n')
    } else {
        tip
    };
    (!said.is_empty()).then(|| said.to_string())
}

/// The place `index` told to `row`, where it is a row built for a list.
fn stand(row: &mut NewWidget<dyn Widget>, index: u32) {
    let own: &mut dyn std::any::Any = &mut *row.widget;
    if let Some(own) = own.downcast_mut::<ListRow>() {
        own.stand(index);
    }
}

/// A label with its value, and the ids of both texts: on one line where both fit whole, else the
/// value under its label; in a place `one` line high always beside it.
fn value_line(
    texts: &Texts,
    label: &Text,
    value: &Text,
    one: bool,
) -> (NewWidget<dyn Widget>, [WidgetId; 2]) {
    let label = text(texts, label);
    let value = NewWidget::new(Elided::told(text(texts, value)));
    if !one {
        let label = NewWidget::new(Elided::told(label));
        let ids = [label.id(), value.id()];
        let pair = Pair::new(label.erased(), value.erased()).close();
        return (NewWidget::new(pair).erased(), ids);
    }
    let label = NewWidget::new(Elided::told(label));
    let ids = [label.id(), value.id()];
    let line = Line::new().close().own(label).space(GAP_LARGE).rest(value);
    (NewWidget::new(line).erased(), ids)
}

/// `widget` at its own width where its line is wider.
fn at_own_width(widget: NewWidget<dyn Widget>) -> NewWidget<dyn Widget> {
    NewWidget::new(Line::new().close().own(widget)).erased()
}

/// A text button as wide as its text and as high as an icon's, so that nothing moves when it
/// comes or goes; its text is cut only where the whole line is narrower.
pub fn low(
    texts: &Texts,
    (label, run): &(Text, Invocation),
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    at_own_width(low_padded((text(texts, label), run), LOW_PAD, Elided::says, bound).erased())
}

/// The same button itself, `beside` at each side of its text.
fn low_padded(
    (shown, run): (String, &Invocation),
    beside: f64,
    words: fn(&Hint) -> Elided,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<SizedBox> {
    let press = Press {
        shown,
        run,
        enabled: true,
        tip: None,
    };
    let hint = Hint::new(press.shown.clone());
    let button = NewWidget::new(Button::new(NewWidget::new(words(&hint))));
    let button = button.with_props(Padding::from_vh(0.0.px(), beside.px()));
    let button = tipped(button, press, Some(hint), Side::Above, bound);
    NewWidget::new(SizedBox::new(button).height(BUTTON.px()))
}

/// A text button as high as an icon's, as [`low`]'s, `said` its name for a screen reader; its
/// widget and the button's own id.
pub fn low_button(shown: String, said: String, enabled: bool) -> (NewWidget<SizedBox>, WidgetId) {
    let button = low_face(&Hint::new(shown), said, enabled);
    let id = button.id();
    let button = NewWidget::new(SizedBox::new(button).height(BUTTON.px()));
    (button, id)
}

/// The button of [`low_button`] itself.
fn low_face(shown: &Hint, said: String, enabled: bool) -> NewWidget<Button> {
    let button = NewWidget::new(Button::new(said_as(
        cut_words(Elided::says(shown), enabled, false),
        said,
    )));
    off(
        button.with_props(Padding::from_vh(0.0.px(), LOW_PAD.px())),
        enabled,
    )
}

/// `button` disabled where it is not `enabled`: its text dims; the toolkit's own black would stand
/// out more than the enabled.
fn off(button: NewWidget<Button>, enabled: bool) -> NewWidget<Button> {
    match enabled {
        true => button,
        false => button
            .disabled(true)
            .with_props(Background::Color(look::color::BUTTON_OFF)),
    }
}

/// The `label` of a button which a screen reader hears as `said`.
fn said_as(label: NewWidget<impl Widget + ?Sized>, said: String) -> NewWidget<Said> {
    let label = label.erased().to_pod();
    NewWidget::new(Said { label, said })
}

/// The words of a button of one line, `hint` told whether they are cut; dimmed where it is not
/// `enabled`, and for the eye alone where they are not `heard`.
fn cut_words(words: Elided, enabled: bool, heard: bool) -> NewWidget<Elided> {
    let words = words.heard(heard);
    NewWidget::new(match enabled {
        true => words,
        false => words.color(look::color::TEXT_OFF),
    })
}

/// A text a screen reader hears as `said`: a button is named by what it holds.
struct Said {
    label: WidgetPod<dyn Widget>,
    said: String,
}

impl Widget for Said {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.label);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross: Option<Length>,
    ) -> Length {
        let context = LayoutSize::maybe(axis.cross(), cross);
        ctx.compute_length(&mut self.label, len_req.into(), context, axis, cross)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.label, size);
        ctx.place_child(&mut self.label, Point::ORIGIN);
        ctx.derive_baselines(&self.label);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::Label
    }

    /// The words themselves are not heard: a leaf.
    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_value(self.said.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.label.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Said", id = id.trace())
    }
}

/// What a [`Content::Button`] is, its texts in the interface's language.
pub struct Press<'a> {
    shown: String,
    run: &'a Invocation,
    enabled: bool,
    tip: Option<String>,
}

impl<'a> Press<'a> {
    pub fn new(
        texts: &Texts,
        label: &Text,
        run: &'a Invocation,
        enabled: bool,
        tip: Option<&Text>,
    ) -> Press<'a> {
        Press {
            shown: text(texts, label),
            run,
            enabled,
            tip: tip.map(|tip| text(texts, tip)),
        }
    }

    /// Its name for a screen reader: its words, whose it is where that is said, its tooltip.
    fn said(&self, owner: Option<&String>) -> String {
        let parts = [Some(&self.shown), owner, self.tip.as_ref()];
        let parts: Vec<&str> = parts.into_iter().flatten().map(String::as_str).collect();
        parts.join(", ")
    }
}

/// What a main button says.
pub fn main_says(texts: &Texts, label: &Text, tip: Option<&Text>, enabled: bool) -> Says {
    Says {
        label: text(texts, label),
        tip: tip.map(|tip| text(texts, tip)),
        enabled,
    }
}

/// A text button of one line, its words cut where the place is narrower: a resting pointer shows them
/// whole then, and its tooltip, on its `side`.
fn cut_button(
    press: Press<'_>,
    side: Side,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let hint = Hint::new(press.shown.clone());
    let words = cut_words(
        Elided::says(&hint).open(),
        press.enabled,
        press.tip.is_none(),
    );
    let button = match press.tip {
        None => Button::new(words),
        Some(_) => Button::new(said_as(words, press.said(None))),
    };
    let button = off(NewWidget::new(button), press.enabled);
    tipped(button, press, Some(hint), side, bound)
}

/// The `button` of `press`, bound to what it runs; one with a tooltip in a [`Bare`], for the toolkit
/// gives a tooltip only to the widget under the pointer, and none to a disabled one;
/// so one whose words may be `cut`, told while they are. With a tooltip both are bound, the button
/// first: a click comes from the `Bare`, the keys and a screen reader's press from the button, and a
/// focus found again goes to it. Without one a click is the button's too.
fn tipped(
    button: NewWidget<Button>,
    press: Press<'_>,
    cut: Option<Hint>,
    side: Side,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    bound.push((button.id(), Bound::Run(press.run.clone())));
    if press.tip.is_none() && cut.is_none() {
        return button.erased();
    }
    let own = press.tip.is_some();
    let bare = Bare {
        inner: button.erased().to_pod(),
        says: press.tip.unwrap_or_default(),
        cut,
        own,
        side,
        on: false,
        click: |_| ButtonPress {
            button: Some(PointerButton::Primary),
        },
        square: false,
        enabled: press.enabled,
        look: Look::default(),
        drawn: (false, false),
    };
    let bare = NewWidget::new(bare);
    if own {
        bound.push((bare.id(), Bound::Run(press.run.clone())));
    }
    bare.erased()
}

/// A button on a line of its own, its text on more lines where the place is narrower. Where its
/// longest word does not fit between the side paddings, the text has their room too, down to
/// [`EDGE`] on each side, as a segment's has; a word wider even than that is broken.
fn wrapped_button(press: Press<'_>, bound: &mut Vec<(WidgetId, Bound)>) -> NewWidget<dyn Widget> {
    let label = look::wrapping(press.shown.clone())
        .with_text_alignment(TextAlign::Center)
        .accessibility_hidden(press.tip.is_some());
    let label = NewWidget::new(label).with_props(LineBreaking::WordWrap);
    let label = match press.enabled {
        true => label,
        false => label.with_props(ContentColor::new(look::color::TEXT_OFF)),
    };
    let label = NewWidget::new(Roomy {
        label: label.erased().to_pod(),
        text: press.shown.clone(),
    });
    let button = match press.tip {
        None => Button::new(label),
        Some(_) => Button::new(said_as(label, press.said(None))),
    };
    let button = NewWidget::new(button);
    let (above, _) = BUTTON_PAD;
    let button = button.with_props(Padding::from_vh(above.px(), EDGE.px()));
    let button = off(button, press.enabled);
    let button = tipped(button, press, None, Side::Above, bound).to_pod();
    NewWidget::new(Filling { button }).erased()
}

/// The words of a [`wrapped_button`], whose own side paddings are [`EDGE`]: the rest of the
/// toolkit's stands on each side of them, but where the longest word of `text` needs that room.
struct Roomy {
    label: WidgetPod<dyn Widget>,
    text: String,
}

impl Roomy {
    /// The room beside the words in a place `width` wide.
    fn beside(&self, ctx: &mut impl TextCtx, width: f64) -> f64 {
        let beside = BUTTON_PAD.1 - EDGE;
        let mut styles = StyleSet::new(look::size::TEXT);
        look::text_styles(&mut styles);
        let (font, layout) = ctx.contexts();
        // Broken at no width at all, the text is as wide as its longest word.
        let word = lay_text(font, layout, &styles, &self.text, Some(0.0)).width();
        // A sum of the same widths comes back with a float's error.
        match f64::from(word) <= width - 2.0 * beside + 0.01 {
            true => beside,
            false => 0.0,
        }
    }
}

impl Widget for Roomy {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.label);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        // The whole place: the words are centered here, so no wrapper's place is rounded to a
        // pixel before theirs.
        if let (Axis::Horizontal, LenReq::FitContent(space)) = (axis, len_req) {
            return space;
        }
        let (cross, added) = match axis {
            Axis::Horizontal => (cross_length, 2.0 * (BUTTON_PAD.1 - EDGE)),
            Axis::Vertical => {
                let cross = cross_length.map(|width| {
                    let beside = self.beside(ctx, width.get());
                    (width.get() - 2.0 * beside).max(0.0).px()
                });
                (cross, 0.0)
            }
        };
        let context = LayoutSize::maybe(axis.cross(), cross);
        let label = ctx.compute_length(&mut self.label, len_req.into(), context, axis, cross);
        (label.get() + added).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, size: Size) {
        let beside = self.beside(ctx, size.width);
        let room = Size::new((size.width - 2.0 * beside).max(0.0), size.height);
        let words = ctx.compute_size(&mut self.label, SizeDef::fit(room), room.into());
        ctx.run_layout(&mut self.label, words);
        let at = ((room - words).to_vec2() * 0.5).to_point();
        ctx.place_child(&mut self.label, Point::new(beside + at.x, at.y));
        ctx.derive_baselines(&self.label);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.label.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Roomy", id = id.trace())
    }
}

/// A button as wide as its place, not as its words.
struct Filling {
    button: WidgetPod<dyn Widget>,
}

impl Widget for Filling {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.button);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        if let (Axis::Horizontal, LenReq::FitContent(space)) = (axis, len_req) {
            return space;
        }
        let none = LayoutSize::NONE;
        ctx.compute_length(&mut self.button, len_req.into(), none, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.button, size);
        ctx.place_child(&mut self.button, Point::ORIGIN);
        ctx.derive_baselines(&self.button);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.button.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Filling", id = id.trace())
    }
}

/// A button at its own width, never wider than its place: one of several side by side or one under the
/// other.
struct Held {
    inner: WidgetPod<dyn Widget>,
}

impl Widget for Held {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.inner);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let context = LayoutSize::maybe(axis.cross(), cross_length);
        ctx.compute_length(&mut self.inner, len_req.into(), context, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
        let own = ctx.compute_length(&mut self.inner, whole, none, Axis::Horizontal, None);
        let own = Size::new(own.get().min(size.width), size.height);
        ctx.run_layout(&mut self.inner, own);
        ctx.place_child(&mut self.inner, Point::ORIGIN);
        ctx.derive_baselines(&self.inner);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.inner.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Held", id = id.trace())
    }
}

/// What a graph draws of a [`Content::Graph`]: all of it but its texts and what its marks run.
pub fn drawing(graph: &Graph) -> Drawing {
    let mark = |mark: &GraphMark| Mark {
        at: mark.at,
        up: mark.up,
        least: mark.least,
        most: mark.most,
        shown: mark.shown,
    };
    let line = |line: &GraphLine| NamedLine {
        color: line.color,
        at: line.at.clone(),
    };
    Drawing {
        most: graph.most,
        line: graph.line.clone(),
        marks: graph.marks.iter().map(mark).collect(),
        dots: graph.dots.clone(),
        lines: graph.lines.iter().map(line).collect(),
    }
}

/// A checkbox with its text, broken as `breaking` says, bound to `run`; `on`, and `enabled`: not,
/// it shows its state and takes no click and no key.
pub fn toggle(
    text: &str,
    (on, enabled): (bool, bool),
    run: &Invocation,
    breaking: LineBreaking,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    switch(text, (on, enabled), run, breaking, bound).0
}

/// The same, and the id of its text, which names the row it stands in.
fn switch(
    text: &str,
    (on, enabled): (bool, bool),
    run: &Invocation,
    breaking: LineBreaking,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> (NewWidget<dyn Widget>, WidgetId) {
    let label = NewWidget::new(look::wrapping(text)).with_props(breaking);
    let words = label.id();
    let toggle = look::checkbox(on, label, enabled);
    bound.push((toggle.id(), Bound::Run(run.clone())));
    (toggle.erased(), words)
}

/// An eye by its name, `on` or not and `enabled`, taking the focus by `keys`.
fn eye(
    name: &str,
    (on, enabled): (bool, bool),
    run: &Invocation,
    keys: Keys,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<IconButton> {
    let button = IconButton::eye(name, on).tip(Side::Left).keys(keys);
    let eye = NewWidget::new(if enabled { button } else { button.disabled() });
    bound.push((eye.id(), Bound::Run(run.clone())));
    eye
}

/// A [`Content::Name`] in its column, and its words.
fn name_column(texts: &Texts, name: &Text) -> (NewWidget<dyn Widget>, WidgetId) {
    let name = wrapped(texts, name, SECONDARY);
    let words = name.id();
    let column = NewWidget::new(SizedBox::new(name).width(NAME.px()));
    (column.erased(), words)
}

/// A swatch's square of `color` by its name; with `run` clickable, bound to it, taking the focus by
/// `keys`.
fn square(
    texts: &Texts,
    kinds: &Kinds,
    (color, name): (&Option<[u8; 3]>, &str),
    run: &Option<Invocation>,
    keys: Keys,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<Swatch> {
    let colors: Vec<[u8; 3]> = color.iter().copied().collect();
    let square = NewWidget::new(match run {
        Some(run) => Swatch::named(name, &colors, keys).opening((kinds.said)(texts, run)),
        None => Swatch::of(&colors, false),
    });
    if let Some(run) = run {
        bound.push((square.id(), Bound::Swatch(run.clone())));
    }
    square
}

/// A name or a value of a line (`Content::Detail`, `Fact`): wrapped, and broken inside a word
/// too, for a content may be one word of hundreds of characters and a word wider than the
/// column goes on in the next line, not over its neighbor.
fn wrapped(texts: &Texts, shown: &Text, color: masonry::peniko::Color) -> NewWidget<Label> {
    NewWidget::new(look::wrapping(text(texts, shown)))
        .with_props((LineBreaking::WordWrap, ContentColor::new(color)))
}

/// The color of a note or a warning.
fn note_color(note: &Content) -> masonry::peniko::Color {
    match note {
        Content::Warning(_) => WARNING,
        _ => SECONDARY,
    }
}

/// The least of a row's name the words after it leave it on its line, or its
/// whole width if that is less.
const NAME_LEAST: f64 = by_text(32.0);

/// The words after a row's name on a line of their own, the last cut where the line ends; each says
/// itself in `named` too.
fn notes_line(
    texts: &Texts,
    words: &[Content],
    named: &mut Vec<WidgetId>,
) -> NewWidget<dyn Widget> {
    let mut line = Line::new().close();
    for (index, item) in words.iter().enumerate() {
        if index > 0 {
            line = line.space(GAP_SMALL);
        }
        let Content::Note(note) = item else {
            continue;
        };
        let word = NewWidget::new(Elided::told(text(texts, note)).color(SECONDARY));
        named.push(word.id());
        line = if index + 1 == words.len() {
            line.rest(word)
        } else {
            line.own(word)
        };
    }
    NewWidget::new(line).erased()
}

/// A text of one line, cut with "…": under a resting pointer it shows `tip`, or with none its own
/// whole text while it is cut.
fn cut(label: String, tip: Option<String>) -> Elided {
    match tip {
        None => Elided::told(label),
        tip => Elided::new(label).tip(tip),
    }
}

/// A swatch's square, `gap` pixels, then its label, cut with "…", with the label's tooltip; the
/// label's id too.
pub fn swatch(
    square: NewWidget<Swatch>,
    label: String,
    gap: f64,
    tip: Option<String>,
) -> (NewWidget<dyn Widget>, WidgetId) {
    let label = NewWidget::new(cut(label, tip));
    let name = label.id();
    let line = Flex::row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .with_fixed(square)
        .with_fixed_spacer(gap.px())
        .with(label, 1.0);
    let line = NewWidget::new(line).with_props(Gap::ZERO).erased();
    (line, name)
}

/// A choice's field, `name` its name for a screen reader, showing the words and the rows of
/// [`picked`].
fn pick_field(
    name: &str,
    (given, rows): (String, Vec<Row>),
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let field = NewWidget::new(ComboBox::pick(name, given, rows));
    bound.push((field.id(), Bound::Pick));
    field.erased()
}

/// The toolkit's own button with words, whose line a name beside it keeps.
const PUSH: f64 = TEXT_LINE + 2.0 * (BUTTON_PAD.0 + LINE.get());

/// A setting's line that says a text ([`Content::Whole`]), wrapped, what else it holds at the text's
/// first line: a mark before it, a button at the right end.
fn setting_text(
    texts: &Texts,
    kinds: &Kinds,
    items: &[Content],
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let mut line = Line::new().close().top();
    for (at, item) in items.iter().enumerate() {
        let built = build(texts, kinds, item, false, bound);
        // The first line of a text at the middle of a button, as the setting's label.
        let top = match item {
            Content::Whole(_) => middle(PUSH, TEXT_LINE),
            Content::Mark { .. } => middle(PUSH, ICON),
            _ => 0.0,
        };
        let built = NewWidget::new(SizedBox::new(built)).with_props(Padding::top(top.px()));
        if at > 0 {
            let marked = matches!(items.get(at - 1), Some(Content::Mark { .. }));
            line = line.space(if marked { SIGN_APART } else { SETTING_APART });
        }
        line = match item {
            Content::Whole(_) => line.rest(built),
            _ => line.own(built),
        };
    }
    NewWidget::new(line).erased()
}

/// The same in the look of a setting's, which the label column names.
fn setting_pick(
    texts: &Texts,
    label: &Text,
    (options, chosen): (&[PickOption], usize),
    said: Option<String>,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let (given, rows) = picked(texts, options, chosen);
    let field = ComboBox::pick(&text(texts, label), given, rows).setting();
    let field = NewWidget::new(field.described(said));
    bound.push((field.id(), Bound::Pick));
    field.erased()
}

/// A content on a line of its own in a drawer or a side section: a text button and
/// a segmented control fill the line to its right edge, those of a list and of a group in it too.
/// Everywhere else [`build`] lays them, each as wide as its words.
pub fn build_in_panel(
    texts: &Texts,
    kinds: &Kinds,
    content: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    match content {
        Content::Button {
            label,
            run,
            enabled,
            tip,
        } => {
            let press = Press::new(texts, label, run, *enabled, tip.as_ref());
            wrapped_button(press, bound)
        }
        Content::Choice {
            label,
            options,
            chosen,
        } => choice(texts, label, (options, *chosen), (Fill::Last, None), bound),
        Content::List(items) => {
            let rows = items.iter().any(|item| matches!(item, Content::Row { .. }));
            let details = details(texts, items);
            let build = |item: &Content| {
                let widget = match item {
                    Content::Detail { .. } => build_listed(texts, kinds, item, &details, bound),
                    _ => build_in_panel(texts, kinds, item, bound),
                };
                listed(item, widget)
            };
            let items = items.iter().map(build).collect();
            let gap = if rows { Length::ZERO } else { DEFAULT_GAP };
            NewWidget::new(Listing::new(title(), Lay { stretch: rows, gap }, items)).erased()
        }
        Content::Group { .. } => group(texts, kinds, content, build_in_panel, bound),
        _ => build(texts, kinds, content, false, bound),
    }
}

/// The segments of a choice as wide as `fill` says, described by `said` to a screen reader.
pub fn choice(
    texts: &Texts,
    label: &Text,
    (options, chosen): (&[(Text, Invocation)], Option<usize>),
    (fill, said): (Fill, Option<String>),
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let shown: Vec<String> = options.iter().map(|(name, _)| text(texts, name)).collect();
    let (choice, ids) = Choice::new(&text(texts, label), &shown, chosen);
    let choice = NewWidget::new(choice.described(said).filled(fill));
    bound.push((choice.id(), Bound::Choice));
    for (id, (_, run)) in ids.into_iter().zip(options) {
        bound.push((id, Bound::Run(run.clone())));
    }
    choice.erased()
}

/// The icon of what a setting does, `about`.
pub fn explain(texts: &Texts, about: &Text) -> NewWidget<Explain> {
    let name = text(texts, &Text::Key(TextKey::message("settings-about")));
    NewWidget::new(Explain::new(name, text(texts, about)))
}

/// A row of a tab of the Settings window: of a setting, what it does is under an icon after its
/// control; in a panel ([`build`]) it is a line under it.
pub fn build_in_settings(
    texts: &Texts,
    kinds: &Kinds,
    row: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    match row {
        Content::Setting {
            label,
            control,
            note,
        } => {
            let about = match note {
                Some(SettingNote::About(about) | SettingNote::Shared(about)) => Some(about),
                Some(SettingNote::InSight(_)) | None => None,
            };
            let about = about.map(|about| text(texts, about));
            setting_row(
                texts,
                kinds,
                label,
                control,
                note.as_ref(),
                Some(about),
                bound,
            )
        }
        Content::List(items)
            if items
                .iter()
                .any(|item| matches!(item, Content::Setting { .. })) =>
        {
            let mut list = Flex::column().cross_axis_alignment(CrossAxisAlignment::Start);
            for item in items {
                list = list.with_fixed(build_in_settings(texts, kinds, item, bound));
            }
            let gap = Gap::new(ROW_GAP.px());
            NewWidget::new(list).with_props(gap).erased()
        }
        _ => build(texts, kinds, row, false, bound),
    }
}

/// A setting's name, right-aligned in its column, `top` under the row's top.
pub fn setting_label(texts: &Texts, label: &Text, top: f64) -> NewWidget<Line> {
    let shown = text(texts, label);
    // A name longer than the column wraps in it, inside a word too.
    let name = look::wrapping(shown).with_text_alignment(TextAlign::End);
    let color = ContentColor::new(SETTING_LABEL);
    let props = (LineBreaking::WordWrap, color, Padding::top(top.px()));
    let name = NewWidget::new(name).with_props(props);
    // As wide as the name itself where it fits, else as the column.
    NewWidget::new(Line::new().top().end().own(name))
}

/// the label right-aligned in its column, the control beside it, the note under the
/// control, wrapping. In the Settings window, `described`, the control is described by what is in it
/// and has the icon of an explanation of its own after it.
fn setting_row(
    texts: &Texts,
    kinds: &Kinds,
    label: &Text,
    control: &Content,
    note: Option<&SettingNote>,
    described: Option<Option<String>>,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    // The label's line at the middle of a control, or of a button beside it, or at the first
    // line of a text or a checkbox's.
    let button = |item: &Content| matches!(item, Content::Button { .. });
    let top = match control {
        Content::Label(_) => 0.0,
        Content::Toggle { .. } => 1.0,
        Content::List(items) if items.iter().any(button) => middle(PUSH, TEXT_LINE),
        _ => middle(CELL, TEXT_LINE),
    };
    let column = setting_label(texts, label, top);
    let row = matches!(control, Content::List(_));
    let in_settings = described.is_some();
    let said = described.flatten();
    // One that says its description itself; the rest are in a group that does.
    let says = matches!(control, Content::Choice { .. } | Content::Pick { .. });
    let group = said.clone().filter(|_| !says).map(|said| {
        // A checkbox under another of the same label has none beside it.
        let name = match control {
            Content::Toggle { label: own, .. } if text(texts, label).is_empty() => own,
            _ => label,
        };
        [text(texts, name), said]
    });
    let control = match control {
        // A text wraps in the column as the note does, never cut.
        //
        Content::Label(said) => wrapped(texts, said, look::color::LABEL).erased(),
        // A line led by an amount or a choice of the setting's own name says the name once,
        // in the label column;
        // one led by a text says it whole.
        Content::List(items)
            if matches!(items.first(), Some(Content::Amount { label: own, .. } | Content::Pick { label: own, .. }) if own == label)
                || matches!(items.first(), Some(Content::Label(_))) =>
        {
            // A choice, a number and a button together leave less between them, and the
            // choice says what the number is.
            let picks = matches!(items.first(), Some(Content::Pick { .. }));
            let apart = if picks { GAP_SMALL } else { GAP_LARGE };
            // One under another where they do not fit side by side.
            let mut line = Line::new().folding(f64::INFINITY);
            for (at, item) in items.iter().enumerate() {
                let built = match item {
                    Content::Amount { .. } if at == 0 => amount_line(texts, item, true, bound),
                    Content::Pick {
                        label,
                        options,
                        chosen,
                    } if at == 0 => Some(setting_pick(
                        texts,
                        label,
                        (options, *chosen),
                        said.clone(),
                        bound,
                    )),
                    Content::Stepped { amount, step } => {
                        Some(stepped_line(texts, kinds, amount, *step, picks, bound))
                    }
                    Content::Label(said) => {
                        Some(NewWidget::new(Elided::told(text(texts, said)).open()).erased())
                    }
                    _ => None,
                };
                let built = built.unwrap_or_else(|| build(texts, kinds, item, false, bound));
                line = line.own(built).space(apart);
            }
            NewWidget::new(line).erased()
        }
        Content::List(items) if items.iter().any(|i| matches!(i, Content::Whole(_))) => {
            setting_text(texts, kinds, items, bound)
        }
        // The label column names it; Tab comes to it, as to the other settings.
        Content::Pick {
            label,
            options,
            chosen,
        } => setting_pick(texts, label, (options, *chosen), said, bound),
        Content::Choice {
            label,
            options,
            chosen,
        } => choice(texts, label, (options, *chosen), (Fill::Text, said), bound),
        _ => build(texts, kinds, control, row, bound),
    };
    let control = match note {
        Some(SettingNote::About(about)) if in_settings => {
            let icon = explain(texts, about);
            bound.push((icon.id(), Bound::Explain));
            NewWidget::new(Explained::new(control, icon, group)).erased()
        }
        _ => control,
    };
    let mut right = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .with_fixed(control);
    let under = note.filter(|note| match note {
        SettingNote::InSight(_) => true,
        SettingNote::About(_) => !in_settings,
        SettingNote::Shared(_) => false,
    });
    if let Some(note) = under {
        let note = wrapped(texts, note.text(), SETTING_NOTE);
        bound.push((note.id(), Bound::Note));
        right = right.with_fixed_spacer(GAP_SMALL.px()).with_fixed(note);
    }
    let mut right = NewWidget::new(right);
    if in_settings {
        // A line under its control stands nearer to it than to the next row.
        right = right.with_props(Gap::ZERO);
    }
    let line = Line::new().top().folding(SETTING_LEAST);
    let line = line.column(column, SETTING_COLUMN);
    let line = line.space(SETTING_APART).rest_from(right, SETTING_LEAST);
    NewWidget::new(line).erased()
}

/// The nodes of a tree, each indented by its level.
fn tree(
    texts: &Texts,
    kinds: &Kinds,
    nodes: &[TreeNode],
    level: u32,
    column: &mut Flex,
    bound: &mut Vec<(WidgetId, Bound)>,
) {
    for node in nodes {
        let indent = Padding::left((INDENT * f64::from(level)).px());
        let widget = build(texts, kinds, &node.content, false, bound);
        let row = NewWidget::new(wrap(widget)).with_props(indent);
        let taken = std::mem::replace(column, Flex::column());
        *column = taken.with_fixed(row);
        tree(texts, kinds, &node.children, level + 1, column, bound);
    }
}

/// A column of one widget that offers it the column's width, not more (a row would offer a
/// child all it asks).
fn wrap(widget: NewWidget<dyn Widget>) -> Flex {
    Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .with_fixed(widget)
}

/// A control with a tooltip on its side: a bar's `Toggle` in its short form, the checkbox alone, its
/// whole name under it,
/// and a `Button` with a tooltip ([`tipped`]). The pointer is this widget's,
/// for the toolkit gives a tooltip only to the widget under the pointer: a click submits `click` of
/// `on` (a checkbox's state), bound as the control is, and the control has the toolkit's look under
/// it by [`Bare::look`]; the focus, the keys and a screen reader's click are the control's own.
pub struct Bare<A> {
    inner: WidgetPod<dyn Widget>,
    says: String,
    /// The control's own words, told before the rest while they are cut.
    cut: Option<Hint>,
    /// A click is this widget's action, bound to it; else the control's own, bound to that alone.
    own: bool,
    side: Side,
    on: bool,
    click: fn(bool) -> A,
    /// The checkbox's box, square, in the place of the inner control's own size.
    square: bool,
    enabled: bool,
    look: Look,
    /// Whether the border and the ground of a control under the pointer are set on it.
    drawn: (bool, bool),
}

/// What the look of a [`Bare`]'s control goes by.
#[derive(Clone, Copy, Default)]
struct Look {
    hovered: bool,
    pressed: bool,
    focused: bool,
}

/// The button in `widget`, a [`Bare`] that takes the pointer for it and is itself bound to nothing.
pub fn button_of_bare(widget: WidgetRef<'_, dyn Widget>) -> Option<WidgetId> {
    let bare = widget.downcast::<Bare<ButtonPress>>()?;
    (!bare.inner().own).then(|| bare.inner().inner.id())
}

/// The control a pointer press holds, which acts at the release.
pub fn pressed(tree: &impl Tree) -> Option<WidgetId> {
    let id = tree.captured()?;
    let of = tree.look(id, button_of_bare).flatten();
    Some(of.unwrap_or(id))
}

impl<A> Bare<A> {
    /// Gives the control the toolkit's look of one under the pointer and pressed (`masonry::theme`,
    /// Button and Checkbox), and takes it back. A property set on a widget stands over the theme's:
    /// over the border of the focus too, so one with the focus has none set.
    fn look(&mut self, ctx: &mut UpdateCtx<'_>) {
        let Look {
            hovered,
            pressed,
            focused,
        } = self.look;
        let now = (hovered && !focused, pressed);
        if !self.enabled || now == self.drawn {
            return;
        }
        self.drawn = now;
        let (border, ground) = now;
        ctx.mutate_child_later(&mut self.inner, move |mut inner| {
            if border {
                inner.insert_prop(BorderColor {
                    color: look::color::BUTTON_EDGE,
                });
            } else {
                inner.remove_prop::<BorderColor>();
            }
            if ground {
                inner.insert_prop(Background::Color(look::color::BUTTON_PRESSED));
            } else {
                inner.remove_prop::<Background>();
            }
        });
    }
}

impl<A: Send + std::fmt::Debug + 'static> Widget for Bare<A> {
    type Action = A;

    fn propagates_pointer_interaction(&self) -> bool {
        false
    }

    fn accepts_tooltips(&self) -> bool {
        true
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                ctx.capture_pointer();
                if self.own {
                    ctx.set_handled();
                } else if self.enabled {
                    // As the toolkit's button, whose press goes on to its parents.
                    ctx.set_focus(self.inner.id());
                }
            }
            PointerEvent::Up(e) if e.button == Some(PointerButton::Primary) => {
                if self.enabled && ctx.is_active() && ctx.is_hovered() {
                    let action = (self.click)(self.on);
                    if self.own {
                        ctx.submit_action::<A>(action);
                    } else {
                        ctx.mutate_child_later(&mut self.inner, |mut inner| {
                            inner.ctx.submit_action::<A>(action);
                        });
                    }
                }
                if self.own {
                    ctx.set_handled();
                }
            }
            _ => {}
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::TooltipRequested(_) => {
                let cut = self.cut.as_ref().and_then(Hint::told);
                let own = Some(self.says.as_str()).filter(|says| !says.is_empty());
                let says: Vec<&str> = cut.into_iter().chain(own).collect();
                if !says.is_empty() {
                    let says = says.join("\n");
                    tip::show_beside(ctx, &says, self.side, ctx.content_box());
                }
                return;
            }
            Update::HoveredChanged(on) => self.look.hovered = *on,
            Update::ActiveChanged(on) => self.look.pressed = *on,
            Update::ChildFocusChanged(on) => self.look.focused = *on,
            _ => return,
        }
        self.look(ctx);
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.inner);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        if self.square {
            // The checkbox's box, square.
            return look::size::CONTROL;
        }
        let (auto, none) = (LenDef::from(len_req), LayoutSize::NONE);
        ctx.compute_length(&mut self.inner, auto, none, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.inner, size);
        ctx.place_child(&mut self.inner, Point::ORIGIN);
        if self.square {
            // The label past the box is not seen; the focus ring around the box is: its width out and
            // the half of it.
            ctx.set_clip_path(size.to_rect().inflate(1.5 * RING, 1.5 * RING));
        } else {
            ctx.derive_baselines(&self.inner);
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.inner.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Bare", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_program::Invocation;
    use ifpdf_program::Units::{self, Inches, Millimeters};
    use ifpdf_program::content::LengthField;
    use ifpdf_program::texts::{ENGLISH_TEXTS, Language, RUSSIAN_TEXTS, TextKey, Texts};
    use ifpdf_ui::given::Given;
    use ifpdf_ui::look;
    use masonry_testing::TestHarness;

    use super::{
        Bound, Button, CrossAxisAlignment, Filling, Flex, LineBreaking, NewWidget, Press, Rect,
        Size, Stood, TextAlign, Widget, WidgetId, WidgetRef, typed, unparted, wrapped_button,
    };
    use ifpdf_ui::testing::{properties, rect_in};
    use masonry::widgets::Label;

    /// The id of the first `W` in `widget`, itself included.
    fn inside<W: Widget>(widget: WidgetRef<'_, dyn Widget>) -> Option<WidgetId> {
        match widget.downcast::<W>() {
            Some(found) => Some(found.id()),
            None => widget.children().into_iter().find_map(inside::<W>),
        }
    }

    /// The button of `shown` on a line of its own in a place `width` wide, and the one the toolkit
    /// alone makes of the same words, its paddings whole: the size of each and where its words stand
    /// in it.
    fn buttons(shown: &str, width: f64) -> [(Size, Rect); 2] {
        let run = Invocation {
            id: "app.settings".to_string(),
            settings: serde_json::json!({}),
        };
        let press = Press {
            shown: shown.to_string(),
            run: &run,
            enabled: true,
            tip: None,
        };
        let own = wrapped_button(press, &mut Vec::new());
        let label = look::wrapping(shown).with_text_alignment(TextAlign::Center);
        let label = NewWidget::new(label).with_props(LineBreaking::WordWrap);
        let button = NewWidget::new(Button::new(label)).erased().to_pod();
        let plain = NewWidget::new(Filling { button }).erased();
        let ids = [own.id(), plain.id()];
        let column = Flex::column()
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_fixed(own)
            .with_fixed(plain);
        let size = (width as u32, 600);
        let column = NewWidget::new(column);
        let harness = TestHarness::create_with_size(properties(), column, size);
        ids.map(|id| {
            let button = inside::<Button>(harness.get_widget_with_id(id)).expect("a button");
            let words = inside::<Label>(harness.get_widget_with_id(button)).expect("its words");
            let at = rect_in(&harness, button);
            assert_eq!(at.width(), width, "the button takes the place");
            (at.size(), rect_in(&harness, words) - at.origin().to_vec2())
        })
    }

    /// A button's words keep 4 to its border at the least, its border taken in.
    fn held((button, words): (Size, Rect)) -> bool {
        words.x0 >= 4.0 && words.x1 <= button.width - 4.0
    }

    /// a word longer than the room between a button's side paddings is not torn. A button
    /// in a drawer at its least width is 140 wide, 130 beside its scroll bar.
    #[test]
    fn a_buttons_long_word_is_not_torn() {
        let torn = [("Предупреждения", 140.0), ("исправлениям", 130.0)].map(|(word, width)| {
            let [own, _] = buttons(word, width);
            let [one_line, _] = buttons("и", width);
            (word, own.1.height() > one_line.1.height() || !held(own))
        });
        assert_eq!(torn, [("Предупреждения", false), ("исправлениям", false)]);
    }

    /// a button whose words fit between its paddings is as the toolkit makes it, its box
    /// and the place of its words.
    #[test]
    fn a_button_whose_words_fit_keeps_its_paddings() {
        for words in [
            "Измерить…",
            "Вернуть порядок наложения",
            "Reset print order",
        ] {
            for width in [130.0, 140.0, 300.0] {
                let [own, plain] = buttons(words, width);
                assert_eq!(own, plain, "{words} in {width}");
            }
        }
    }

    /// a name without spaces wider than the panel still breaks and stays in its button.
    #[test]
    fn a_name_without_spaces_breaks_in_its_button() {
        let [own, _] = buttons(&"name_of_a_file_".repeat(8), 140.0);
        let [one_line, _] = buttons("и", 140.0);
        assert!(own.1.height() > one_line.1.height(), "{own:?}");
        assert!(held(own), "{own:?}");
    }

    /// a control made anew is found at its own place alone. A list longer by a job's row gives
    /// it to no neighbor; one whose own press took it away gives it to the next, the last to the last; a
    /// tool's button that gets a second click as its tool is chosen stays one.
    #[test]
    fn the_focus_goes_to_no_neighbor() {
        let run = |id: &str, n: usize| Invocation {
            id: id.to_string(),
            settings: serde_json::json!({ "n": n }),
        };
        let ids: Vec<WidgetId> = (0..8)
            .map(|_| NewWidget::new(Label::new("")).id())
            .collect();
        let list = |from: usize, bound: Vec<Bound>| -> Vec<(WidgetId, Bound)> {
            ids[from..].iter().copied().zip(bound).collect()
        };
        let crosses = |ns: &[usize]| ns.iter().map(|n| Bound::Run(run("cross", *n))).collect();
        let old = list(0, crosses(&[1, 2, 3]));
        let found = |at: usize, now: &[usize], gone: bool| {
            let now = list(4, crosses(now));
            let stood = Stood::of(&old, ids[at], false).expect("it is there");
            let id = stood.find(&now, gone)?;
            now.iter().position(|(own, _)| *own == id)
        };
        assert_eq!(found(1, &[0, 1, 2, 3], false), Some(2), "it runs the same");
        assert_eq!(found(1, &[4, 5, 6], false), Some(1), "as many: its place");
        assert_eq!(found(1, &[4, 5, 6, 7], false), None, "more");
        assert_eq!(found(1, &[1, 3], false), None, "taken by another's command");
        assert_eq!(found(1, &[1, 3], true), Some(1), "the next one");
        assert_eq!(found(2, &[1, 2], true), Some(1), "the last one");
        assert_eq!(found(0, &[], true), None);

        let (tool, twice) = (run("tool.pick", 1), run("zoom", 1));
        let other = Bound::Run(run("tool.pick", 2));
        let old = list(0, vec![Bound::Run(tool.clone()), other.clone()]);
        let now = list(4, vec![Bound::Twice { run: tool, twice }, other]);
        let stood = Stood::of(&old, ids[0], false).expect("it is there");
        assert_eq!(stood.find(&now, false), Some(ids[4]));

        // The text under a row stands for the row, however many texts are there now.
        let row = |n: usize, under: bool| Bound::Row {
            run: Some(run("show", n)),
            context: None,
            hover: None,
            tree: None,
            eye: None,
            fold: None,
            under,
        };
        let old = list(0, vec![row(1, false), row(2, false), row(2, true)]);
        let now = [(1, false), (2, false), (2, true), (2, true)];
        let now = list(4, now.map(|(n, under)| row(n, under)).to_vec());
        let stood = Stood::of(&old, ids[2], false).expect("it is there");
        assert_eq!(stood.find(&now, false), Some(ids[5]));

        // A choice among more of them is found by what it chooses.
        let of = |id: &str| {
            [
                Bound::Choice,
                Bound::Run(run(id, 0)),
                Bound::Run(run(id, 1)),
            ]
        };
        let old = list(0, of("unit").to_vec());
        let now = list(2, [of("other"), of("unit")].concat());
        let stood = Stood::of(&old, ids[0], false).expect("it is there");
        assert_eq!(stood.find(&now, false), Some(ids[5]));

        // One kind of the program's own is no other, though neither runs anything.
        let own = |name: &'static str| Bound::Own {
            of: Given::new(name),
            name,
            runs: None,
            in_place: true,
            acts: true,
            blank: None,
        };
        let old = list(0, vec![own("one")]);
        let stood = Stood::of(&old, ids[0], false).expect("it is there");
        let again = |name| stood.find(&list(4, vec![own(name)]), false);
        assert_eq!(again("one"), Some(ids[4]));
        assert_eq!(again("other"), None);
    }

    /// of the controls A, P, B and C, P pressed, the nearest one that stays and is on has the
    /// focus where P is gone; where P stays, on or off, it is its own.
    #[test]
    fn the_nearest_control_stands_for_one_that_went() {
        let ids: Vec<WidgetId> = (0..8)
            .map(|_| NewWidget::new(Label::new("")).id())
            .collect();
        let of = |name: char| {
            let (id, settings) = (format!("panel.{name}"), serde_json::json!({}));
            Bound::Run(Invocation { id, settings })
        };
        let list = |from: usize, names: &str| -> Vec<(WidgetId, Bound)> {
            let bound = names.chars().map(of);
            ids[from..].iter().copied().zip(bound).collect()
        };
        let old = list(0, "apbc");
        let given = |now: &str, off: &str| {
            let now = list(4, now);
            let stood = Stood::of(&old, ids[1], false).expect("it is there");
            let nearest = || {
                let around = super::Around::of(&old, ids[1]).expect("it is there");
                around.nearest(&now, |(_, own)| !off.chars().any(|name| *own == of(name)))
            };
            let id = stood.find(&now, true).or_else(nearest)?;
            let (_, own) = now.into_iter().find(|(own, _)| *own == id)?;
            "apbc".chars().find(|name| own == of(*name))
        };
        assert_eq!(given("abc", ""), Some('b'), "the one after it");
        assert_eq!(given("ac", ""), Some('a'), "nearer than the next but one");
        assert_eq!(given("a", ""), Some('a'));
        assert_eq!(given("", ""), None);
        assert_eq!(given("apbc", "p"), Some('p'), "it is there");
        assert_eq!(given("abc", "b"), Some('a'), "passed by");
        assert_eq!(given("abc", "ab"), Some('c'));
    }

    /// a number keeps its unit on its line, and only a whole word is a unit.
    #[test]
    fn a_number_is_not_parted_from_its_unit() {
        assert_eq!(unparted("18.28 mm"), "18.28\u{a0}mm");
        assert_eq!(unparted("100 %"), "100\u{a0}%");
        assert_eq!(unparted("2 inks"), "2 inks");
    }

    /// A field showing `shown`, with `decimals` after the point in each unit.
    fn field(shown: Units, decimals: [u8; 3]) -> LengthField {
        let key = "unit".to_string();
        LengthField {
            shown,
            decimals,
            key,
        }
    }

    /// a typed length by the unit written after it, the interface's word, the
    /// short name or the inch's sign, else by the one shown; a fraction in inches alone.
    /// a number without its zero, a whole and its fraction by a hyphen, the digits of the field's
    /// own per unit.
    #[test]
    fn typed_lengths() {
        let words = |words: [&str; 3]| words.map(str::to_string);
        let (english, russian) = (words(["mm", "in", "pt"]), words(["мм", "дюйм", "пт"]));
        let gauge = [2, 3, 2];
        for (text, words, shown, length) in [
            ("1.2 mm", &english, Inches, (1.2, Millimeters)),
            ("1,2мм", &russian, Inches, (1.2, Millimeters)),
            ("1/16 in", &russian, Millimeters, (1.0 / 16.0, Inches)),
            ("1 1/2\"", &english, Millimeters, (1.5, Inches)),
            ("1/16", &english, Inches, (1.0 / 16.0, Inches)),
            ("0.047", &english, Inches, (0.047, Inches)),
            ("5", &english, Inches, (5.0, Inches)),
            (".4 mm", &english, Inches, (0.4, Millimeters)),
            ("1-1/2 in", &english, Millimeters, (1.5, Inches)),
        ] {
            let read = typed(text, &field(shown, gauge), words);
            assert_eq!(read, Some(length), "{text:?}");
        }
        let fine = typed("0.0079", &field(Inches, [2, 4, 2]), &english);
        assert_eq!(fine, Some((0.0079, Inches)), "four digits in inches");
        assert_eq!(typed("0.0079", &field(Inches, gauge), &english), None);
        for (text, shown) in [
            ("1/16", Millimeters),
            ("1/0", Inches),
            ("1/16 mm", Inches),
            ("1.234 mm", Inches),
            ("mm", Millimeters),
            ("-1", Millimeters),
            ("1.2 cm", Millimeters),
            ("-1/2", Inches),
            ("1-", Inches),
        ] {
            assert_eq!(
                typed(text, &field(shown, gauge), &english),
                None,
                "{text:?}"
            );
        }
    }

    /// what a number among controls runs by its text: the number, or the text and the word
    /// why it is none, each time it is typed; the number it shows already nothing, nor a text shown that the
    /// field now reads, but by Enter.
    #[test]
    fn a_number_or_the_text_typed() {
        use ifpdf_program::content::NumberShown;
        use serde_json::{Value, json};

        use super::{NumberField, number_run};

        let was = json!({ "value": 1, "unit": "pt" });
        let run = Invocation {
            id: "rule.set".to_string(),
            settings: was.clone(),
        };
        let points = NumberField {
            decimals: 1,
            range: Some([0.0, 400.0]),
            length: None,
            unit: "pt".to_string(),
        };
        let words = ["mm", "in", "pt"].map(str::to_string);
        let length = NumberField {
            length: Some((field(Millimeters, [2, 3, 2]), words)),
            ..points.clone()
        };
        let (five, text) = (NumberShown::Number(5.0), |text: &str| {
            NumberShown::Text(text.to_string())
        });
        // What the field shows and what is typed there, and at the value's key, at the unit's, and the code
        // of the word; none where nothing runs.
        type Given = Option<(Value, &'static str, Option<&'static str>)>;
        let number = |number: f64, unit| Some((json!(number), unit, None));
        let half = |text: &str, code| Some((json!(text), "pt", code));
        let read = |takes: &NumberField, shown: &NumberShown, typed: &str, left| -> Given {
            let key = "value".to_string();
            let ran = number_run(run.clone(), key, takes, shown, (typed, left));
            let ran = ran.expect("never an error alone")?;
            let unit = &ran.run.settings["unit"];
            let unit = ["mm", "in", "pt"].into_iter().find(|one| unit == *one);
            let value = ran.run.settings["value"].clone();
            let value = value.as_f64().map_or(value, |number| json!(number));
            Some((
                value,
                unit.expect("a unit"),
                ran.told.map(|error| error.code),
            ))
        };
        for (takes, shown, typed, given) in [
            (&points, &five, "12.5", number(12.5, "pt")),
            (&points, &five, "7 pt", number(7.0, "pt")),
            (&points, &five, "4 1", half("4 1", Some("number.read"))),
            (&points, &five, "-", half("-", Some("number.read"))),
            (&points, &five, "700", half("700", Some("number.range"))),
            (
                &points,
                &five,
                "700 pt",
                half("700 pt", Some("number.range")),
            ),
            (&points, &five, "", half("", None)),
            (&points, &five, "5", None),
            (
                &points,
                &text("4 1"),
                "4 1",
                half("4 1", Some("number.read")),
            ),
            (&points, &text(""), "", None),
            (&length, &five, "2 in", number(2.0, "in")),
            (&length, &five, "700", number(700.0, "mm")),
            (&length, &five, "2 i", half("2 i", Some("number.length"))),
        ] {
            for left in [false, true] {
                let what = format!("{typed:?} over {shown:?}, left {left}");
                assert_eq!(read(takes, shown, typed, left), given, "{what}");
            }
        }
        // 300 was out of a range that is wider now.
        assert_eq!(
            read(&points, &text("300"), "300", false),
            number(300.0, "pt")
        );
        assert_eq!(read(&points, &text("300"), "300", true), None);
    }

    /// every text the builder's sources tell by a key of their own, and the three units
    /// of a length, stands in both tables of `ifpdf-program`: a program without the commands has no others.
    #[test]
    fn every_text_is_in_the_programs_tables() {
        let mut own = Texts::new();
        for (language, table) in [
            (Language::ENGLISH, ENGLISH_TEXTS),
            (Language::RUSSIAN, RUSSIAN_TEXTS),
        ] {
            own.add("program", &language, table).expect("its table");
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut keys = ["mm", "in", "pt"]
            .map(|unit| TextKey::message(format!("gauge-unit-{unit}")))
            .to_vec();
        let mut folders = vec![root.join("src/inner")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).expect("the sources are readable") {
                let path = entry.expect("an entry of the sources").path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let source = std::fs::read_to_string(&path).expect("a source reads");
                let above = source
                    .split("\n#[cfg(test)]\nmod ")
                    .next()
                    .unwrap_or(&source);
                for call in ["message(", "error("] {
                    for (at, _) in above.match_indices(call) {
                        let rest = above[at + call.len()..].trim_start();
                        let literal = rest
                            .strip_prefix('"')
                            .and_then(|text| text.split('"').next());
                        keys.extend(literal.map(|name| match call {
                            "error(" => TextKey::error(name),
                            _ => TextKey::message(name),
                        }));
                    }
                }
            }
        }
        assert!(keys.len() > 3, "the search finds the literals");
        let told = |key: &TextKey| {
            [Language::ENGLISH, Language::RUSSIAN]
                .iter()
                .all(|language| own.has(language, key))
        };
        keys.retain(|key| !told(key));
        assert!(
            keys.is_empty(),
            "not in the tables of ifpdf-program: {keys:#?}"
        );
    }
}
