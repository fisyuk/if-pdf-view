//! Declared content ([`Content`]) and the plain data it is made of: its texts, its icons, the unit of its
//! lengths, and the parts of its kinds.

use std::any::Any;
use std::fmt;
use std::sync::Arc;

use ifpdf_view_extension::Level;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Invocation;
use crate::picture::PanelPicture;
use crate::rows::PanelRows;
use crate::texts::{Language, TextKey, Texts};

/// A text of a panel: a message of the texts, a message with its arguments, or a value as it is
/// (a name from the document).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Key(TextKey),
    Message {
        key: TextKey,
        args: Vec<(&'static str, String)>,
    },
    Plain(String),
    /// The texts one after another: a message inside a sentence ("spot · pages 1–3").
    Join(Vec<Text>),
}

impl Text {
    /// The words of the text in `language` by `texts`; of a message they lack, or with no texts, its
    /// key's id.
    pub fn words(&self, texts: Option<&Texts>, language: &Language) -> String {
        let of = |key: &TextKey, args: &[(&'static str, String)]| {
            (texts.and_then(|texts| texts.get(language, key, args)))
                .unwrap_or_else(|| key.id.clone())
        };
        match self {
            Text::Key(key) => of(key, &[]),
            Text::Message { key, args } => of(key, args),
            Text::Plain(text) => text.clone(),
            Text::Join(parts) => (parts.iter())
                .map(|part| part.words(texts, language))
                .collect(),
        }
    }
}

/// An icon: SVG path data (the `d` attribute) in a 24 × 24 box, y down, stroked by the Window in
/// the theme's text color. No toolkit type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Icon(pub &'static str);

impl Icon {
    /// No icon: an empty slot.
    pub const NONE: Icon = Icon("");
}

/// The widgets take an icon as its path: they know no command and not this type.
impl From<Icon> for &'static str {
    fn from(icon: Icon) -> &'static str {
        icon.0
    }
}

/// The unit of the lengths shown: one for the application, every window's, kept in the stored
/// arrangement ([`crate::Arrangement::units`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Units {
    #[default]
    #[serde(rename = "mm")]
    Millimeters,
    #[serde(rename = "in")]
    Inches,
    #[serde(rename = "pt")]
    Points,
}

impl Units {
    /// The units in the order of the switch and of every list.
    pub const ALL: [Units; 3] = [Units::Millimeters, Units::Inches, Units::Points];

    /// The unit of a short name; any other is millimeters.
    pub fn of(name: &str) -> Units {
        let named = |one: &Units| one.short() == name;
        Units::ALL.into_iter().find(named).unwrap_or_default()
    }

    /// The next unit of the switch: mm → in → pt → mm.
    pub fn next(self) -> Units {
        match self {
            Units::Millimeters => Units::Inches,
            Units::Inches => Units::Points,
            Units::Points => Units::Millimeters,
        }
    }

    /// The unit's short name, in message ids, the settings and the stored form: `mm`, `in`, `pt`.
    pub fn short(self) -> &'static str {
        match self {
            Units::Millimeters => "mm",
            Units::Inches => "in",
            Units::Points => "pt",
        }
    }
}

/// A line of a `Content::Pick`'s list: its name, its note at the right end; not `enabled`, it is
/// gray and runs nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct PickOption {
    pub name: Text,
    pub note: Text,
    pub enabled: bool,
    pub run: Invocation,
}

/// A row's place in a tree for a screen reader: its level from 1 (as ARIA's), and
/// whether it is expanded, `None` for a row with no children.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeItem {
    pub level: u32,
    pub expanded: Option<bool>,
    /// In a long list the index of the row's parent, where the list's maker gives it.
    pub parent: Option<u32>,
}

/// What a row runs as the pointer comes onto it and goes off it.
#[derive(Clone, Debug, PartialEq)]
pub struct Hover {
    pub enter: Invocation,
    pub leave: Invocation,
}

/// A number field that takes a length: a number in `shown`, the unit of a bare number, or
/// in the unit typed after it; at most `decimals` digits after the point in each unit of
/// [`Units::ALL`]; in inches a fraction too. The typed unit goes out at `key`.
#[derive(Clone, Debug, PartialEq)]
pub struct LengthField {
    pub shown: Units,
    pub decimals: [u8; 3],
    pub key: String,
}

/// One of [`Content::Controls`]; its label is for a screen reader.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// As [`Content::Pick`].
    Pick {
        label: Text,
        options: Vec<PickOption>,
        chosen: usize,
    },
    /// A number field: Enter, the focus leaving with a typed text, or a command of the person's, which
    /// comes after it, runs `run` with the number at `key`, or with the text there where that is no number the field takes, and the person is told why.
    Number {
        label: Text,
        /// A word drawn before the field, which no screen reader hears.
        before: Option<Text>,
        value: NumberShown,
        unit: Text,
        decimals: u8,
        range: Option<[f64; 2]>,
        length: Option<LengthField>,
        run: Invocation,
        key: String,
    },
    /// Any words, typed or taken from a list, as [`Content::Entry`] has them; a free text without `rows`.
    Words {
        label: Text,
        value: Text,
        rows: Vec<Vec<EntryRow>>,
        run: Invocation,
        key: String,
    },
}

/// What the field of a [`Control::Number`] shows: a number, or a text as it was typed.
#[derive(Clone, Debug, PartialEq)]
pub enum NumberShown {
    Number(f64),
    Text(String),
}

/// The width of a `Content::Entry` that is `wide`, a note's.
pub const NOTE_FIELD: f64 = 250.0;

/// What a `Content::Entry` takes.
#[derive(Clone, Debug, PartialEq)]
pub enum Takes {
    /// A length in `unit`, the one shown, or in the unit typed after it: the interface's word, `mm`,
    /// `in`, `pt`, or `"` for inches. At most three digits after a point or a comma in inches, two
    /// else, either side of the point may be empty (`.4`); in inches a fraction too, `1/16`,
    /// `1 1/2`, `1-1/2`. The number goes out at the field's key, its unit at `unit`.
    ///
    Length { unit: Units },
    /// Any words, none too.
    Words,
    /// An angle in degrees, −180 to 180: a "-" or "−" before the number, at most two digits after
    /// a point or a comma, a "°" after it. The text
    /// emptied runs `empty` by Enter alone; left by the focus it runs nothing.
    Angle { empty: Invocation },
}

/// A row of a `Content::Entry`'s list: its name, what stands at its right, whether it is the one
/// in effect, and what it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryRow {
    pub label: Text,
    pub note: Option<Text>,
    pub chosen: bool,
    pub run: Invocation,
}

/// The places that end a `Content::Entry`'s list:
/// a row of them, as a switch's, then the rows of the `chosen` one. A click on a place, Left and
/// Right run its `run`; the list stays open. Its width is that of the widest row of all, so that
/// the box does not change under the pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryTabs {
    pub tabs: Vec<EntryTab>,
    pub chosen: usize,
}

/// A place of [`EntryTabs`]: its name, what a click on it runs, its rows.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryTab {
    pub label: Text,
    pub run: Invocation,
    pub rows: Vec<EntryRow>,
}

/// `Content::Graph`: a line over two axes in percent, both from 0 to `most`, and its marks.
/// Data alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    /// The accessible name.
    pub label: Text,
    /// What stands along the axis across and the axis up.
    pub axes: [Text; 2],
    pub most: f64,
    /// The line's points, from left to right.
    pub line: Vec<[f64; 2]>,
    /// As many at every number: a mark with no place has `shown` false.
    pub marks: Vec<GraphMark>,
    /// Points drawn as dots on the line, across and up in percent.
    ///
    pub dots: Vec<[f64; 2]>,
    /// In the place of `line`, lines with names, listed under the graph in this order; pointing at
    /// a name shows its line.
    pub lines: Vec<GraphLine>,
}

/// A line of a [`Graph`] with a name.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphLine {
    pub name: Text,
    pub color: [u8; 3],
    /// Its points, from left to right.
    pub at: Vec<[f64; 2]>,
}

/// A mark of a [`Graph`]: dragged, it runs `run` with each new tenth of a percent under the
/// pointer at the setting `key`.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphMark {
    /// Across and up, in percent.
    pub at: [f64; 2],
    /// Moved up and down, else across.
    pub up: bool,
    /// The limits of a drag; `least` is at most `most` for a shown mark alone.
    pub least: f64,
    pub most: f64,
    /// Not shown, it is not drawn and not taken.
    pub shown: bool,
    pub run: Invocation,
    pub key: String,
}

/// A group of the tools of `Content::Palette`, `label` its name for a screen reader. A `joined`
/// group keeps to the group before it: the two go to a new row together where they do not fit
/// whole in the rest of a row.
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteGroup {
    pub label: Text,
    pub items: Vec<PaletteItem>,
    pub joined: bool,
}

/// A button of `Content::Palette`: its icon, its name (the tooltip and the accessible name),
/// whether it is on, and what a click runs; a `note` stands under the name in its tooltip and
/// after the group's name in its description for a screen reader. One not `enabled` is
/// dimmed at its place and takes no press.
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteItem {
    pub icon: Icon,
    pub label: Text,
    pub on: bool,
    pub run: Invocation,
    pub note: Option<Text>,
    pub enabled: bool,
}

/// What a row of the settings says beside its control.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingNote {
    /// What the setting does, the same whatever its state: in the Settings window under an icon after
    /// the control. An extension's note is of this kind.
    About(Text),
    /// The same as the note of the row before, which alone has its icon: the control is described by
    /// it too.
    Shared(Text),
    /// A state, or what the hands do meanwhile: a line under the control, always in sight.
    InSight(Text),
}

impl SettingNote {
    /// Its words.
    pub fn text(&self) -> &Text {
        match self {
            SettingNote::About(text) | SettingNote::Shared(text) | SettingNote::InSight(text) => {
                text
            }
        }
    }
}

/// What stands before a `Content::Facts`'s name.
#[derive(Clone, Debug, PartialEq)]
pub enum Lead {
    /// An ink's swatch, its color `None` while unknown.
    Swatch(Option<[u8; 3]>),
    /// Nothing: the name starts the head.
    Bare,
}

/// A line of `Content::Facts`.
#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    /// A `Content::Detail`'s line without its indent: the name in the block's column of names,
    /// as wide as the widest of them and never under 86, the value wrapped and broken inside a
    /// word too, in the warning color where `warn`. Where the room beside the column is under
    /// 86 every line of the block has its name on a row of its own and its value under it.
    /// A line whose name is an empty text is a remark: no name row in either form.
    Line { name: Text, value: Text, warn: bool },
    /// A table: `heads` in the secondary color, wrapped where the column is narrow, then each of
    /// `rows` with a hairline over it, its values whole; a row of one cell takes the whole width.
    Table {
        heads: Vec<Text>,
        rows: Vec<Vec<Text>>,
    },
}

/// How high the head and the foot of a [`Content::Parts`] are, and when they go to their top.
///
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    /// View's, of Objects: a head without a limit and a foot never low; the foot goes to its top with
    /// another first item, for there the facts of another row begin.
    Facts,
    /// A program's: each as high as its content, the head at most half of the column and the foot at
    /// most half of what it leaves. They go to their top with another count alone.
    Given,
}

/// A node of a tree of a panel.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNode {
    pub content: Content,
    pub children: Vec<TreeNode>,
}

/// The declarative content of a panel; the Window builds widgets from it. A panel is limited to
/// what `Content` can say: when it needs more, the point grows in View.
// Equal contents keep their widgets: a `Sortable`'s `run` compared by address at worst rebuilds
// its rows once.
#[allow(unpredictable_function_pointer_comparisons)]
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Label(Text),
    Value {
        label: Text,
        value: Text,
    },
    /// A checkbox with its label. Not `enabled`: it shows its state, takes no click and no key,
    /// and is accessible as disabled.
    Toggle {
        label: Text,
        on: bool,
        run: Invocation,
        enabled: bool,
        /// Told by a mark beside it, as an amount's note is.
        hint: Option<Text>,
    },
    /// A text button. Not `enabled`: no click and no key, accessible as disabled. Its `tip`
    /// is shown under a resting pointer, whether it is on or off, and a screen reader hears
    /// it after the label.
    Button {
        label: Text,
        run: Invocation,
        enabled: bool,
        tip: Option<Text>,
    },
    /// The main button of a program's panel, one to a panel: a [`Content::Button`] in another look, as
    /// wide as the panel's content, or as its words beside a [`Content::Button`] in a [`Content::Line`],
    /// which keeps the focus as it goes off and on.
    MainButton {
        label: Text,
        run: Invocation,
        enabled: bool,
        tip: Option<Text>,
    },
    /// In a row: its name, and under it a line that says more, each cut with "…".
    TwoLines {
        name: Text,
        more: Option<Text>,
    },
    /// Controls that belong together, on one line where they fit whole, else one under another.
    ///
    Controls(Vec<Control>),
    /// A field bound to the setting `key` of `run`: Enter, the focus leaving with a typed text, or a
    /// command of the person's, which comes after it, runs it with the new value, a number where `run` holds one (left with no number, nothing);
    /// Escape shows `value` again.
    Field {
        label: Text,
        value: Value,
        run: Invocation,
        key: String,
    },
    /// A field of a text of several lines bound to the setting `key` of `run`, under its
    /// label and as wide as its place, three lines high to eight by its text, then scrolled. Enter
    /// makes a new line; the focus leaving with a changed text, a command of the person's, which comes
    /// after it, or Enter with Command, on Windows and Linux with Ctrl, runs `run` with the text as typed; Escape shows `value` again. Another `value`
    /// alone, in `run` too, is set in place: a text being typed stays, and the new value shows when its
    /// edit ends. With `focus` it takes the focus once, in the refresh that first gives it.
    ///
    Lines {
        label: Text,
        value: String,
        run: Invocation,
        key: String,
        focus: bool,
    },
    List(Vec<Content>),
    /// A drawer in three lists: `items` scroll between `head` and `foot`, which keep their
    /// places and scroll in themselves where they have no room. The whole of a drawer: View's own, or a
    /// program's by `kinds::Pinned`, and `ends` says whose rule holds.
    Parts {
        head: Vec<Content>,
        items: Vec<Content>,
        foot: Vec<Content>,
        ends: Ends,
    },
    /// A picture an extension draws, set in place as the
    /// navigator is; what the person does with it goes to the extension's attendant.
    Picture(PanelPicture),
    /// A slider, the zoom row's form: its two ends text buttons naming
    /// and running `ends`, its knob at `at`, 0 to 1, `text` at the right; set in place. A drag
    /// runs `run` with the knob's place times `max` at `key` (a percent: `max` 100); `label` is
    /// its accessible name.
    Slider {
        label: Text,
        at: f64,
        text: Text,
        ends: [(Text, Invocation); 2],
        run: Invocation,
        key: String,
        max: f64,
    },
    /// A slider in a line, set in place: its knob at `at`, 0 to 1; `label` and `text`
    /// are its accessible name and value. A drag or its keys run `run` with the whole number
    /// `range[0] × (range[1] / range[0])^place` at `key`.
    Rail {
        label: Text,
        text: Text,
        at: f64,
        run: Invocation,
        key: String,
        range: [f64; 2],
    },
    /// An [`Content::Amount`] whose field steps the number typed in it, else the value in effect:
    /// with the focus in it, Up and Down by `step[0]`, with Shift by
    /// `step[1]`, each running the field's command; everything else is the field's own. Of its
    /// `range` a step stops at the end, of none at 0, and runs nothing where it comes to the value in
    /// effect.
    Stepped {
        amount: Box<Content>,
        step: [f64; 2],
    },
    Tree(Vec<TreeNode>),
    /// A long list of a panel, its rows made as it scrolls, set in
    /// place.
    Rows(PanelRows),
    /// A 16 × 16 square of `color` with a hairline border, then the label; `None`: an empty
    /// outlined square. With `run`, a click on the square runs it.
    /// In a row, with an empty label, this square and
    /// that of [`Content::Swatches`] take their own width, 16, and name nothing.
    Swatch {
        color: Option<[u8; 3]>,
        label: Text,
        run: Option<Invocation>,
    },
    /// Items left to right. A left click on the row's free area runs `run`; a right click
    /// anywhere on the row, its items included, runs `context` (on macOS a Control-click as
    /// well); `selected` draws the selection background, `dimmed` the items at half opacity.
    /// A row holding [`Content::Swatches`] is a list's summary: a hairline under it.
    Row {
        items: Vec<Content>,
        selected: bool,
        dimmed: bool,
        tooltip: Option<Text>,
        run: Option<Invocation>,
        context: Option<Invocation>,
        /// With `Some`, the row is an item of a tree for a screen reader.
        tree: Option<TreeItem>,
        /// With `Some`, the window runs `enter` when the pointer comes onto the row and `leave`
        /// when it goes off it or the row goes away.
        hover: Option<Hover>,
        /// Whether Tab comes to the row, one of its list or its tree: set over a finished content by
        /// [`Content::mark_stops`]. With `None` no arrow leads to the row.
        stop: Option<bool>,
    },
    /// The first line of a section whose tool gives no number: its name with the note
    /// as its (i), at the right a state in the secondary color, set in place, and a text button.
    Heading {
        text: Text,
        tip: Option<Text>,
        right: Option<Text>,
        button: Option<(Text, Invocation)>,
    },
    /// A label cut with "…" in its middle, so that its end stays, under a resting pointer whole.
    Middle(Text),
    /// A label cut with "…" at its end where it does not fit, `tip` under a resting pointer.
    /// Across
    /// the width it is offered, a slot of 24 at its right end, always there, holding `remove`, a
    /// control, while it is `Some`.
    Tipped {
        label: Text,
        tip: Text,
        remove: Option<Box<Content>>,
    },
    /// The name of a thing in a column of 86, in the secondary color.
    Name(Text),
    /// A line under an open row: a name in that column, wider where a name of the list's is, its
    /// value wrapped and never cut, in red while `wrong`.
    Detail {
        name: Text,
        value: Text,
        wrong: bool,
    },
    /// One or two text buttons on a line of 24 of a list, `depth` steps of 16 in, as a [`Content::Fold`];
    /// where both do not fit whole, the second under the first.
    Buttons {
        depth: u8,
        first: (Text, Invocation),
        second: Option<(Text, Invocation)>,
    },
    /// The eye: a framed cell with an eye in it while `on`, empty else; a 24 × 24 hit box whose
    /// left click runs `run`; `label` is its accessible name. Not `enabled`: at half opacity, no
    /// click, accessible as disabled.
    Eye {
        label: Text,
        on: bool,
        run: Invocation,
        enabled: bool,
    },
    /// A tree row's indent and fold: 16 × `depth` (0-based), then a 16-wide slot
    /// with a triangle while `folded` is `Some` (`true`: folded); a click on it runs `run`;
    /// `label` is the triangle's accessible name.
    Fold {
        depth: u32,
        folded: Option<bool>,
        run: Option<Invocation>,
        label: Text,
    },
    /// A 16 × 16 icon of ours with an accessible name; [`Icon::NONE`] an empty slot.
    /// In a row, a first `Mark` of [`Icon::NONE`] stands for a missing eye (24 wide), and a last
    /// `Mark` keeps 8 to the row's right edge. `level` is its color, of the panel's own: of an
    /// error red, of a warning yellow, else that of the text.
    ///
    Mark {
        icon: Icon,
        label: Text,
        level: Level,
    },
    /// A swatch's square cut into quadrants of up to four colors, then the label.
    Swatches {
        colors: Vec<[u8; 3]>,
        label: Text,
    },
    /// A row's values in right-aligned columns, each 52 wide, wider where its text needs it.
    ///
    Cells {
        texts: Vec<Text>,
        /// The first column stands in the secondary color, and each is wider, 72: the Inkspector's
        /// Original.
        original: bool,
    },
    /// A hairline across.
    Rule,
    /// A part of a list: `text` in the secondary color, a
    /// hairline to the right edge, and `mark`, an icon with its accessible name, at its end.
    Part {
        text: Text,
        mark: Option<(Icon, Text)>,
    },
    /// A line of the panel's secondary text, wrapping at the panel's width; the
    /// first and the last lines of the ink meter's pop-up.
    Note(Text),
    /// A text in the primary color, wrapped at the panel's width, a word wider than it broken inside,
    /// and never cut.
    Whole(Text),
    /// The text of the row above it: a press on it runs `run`, what the row runs;
    /// for a screen reader and the keyboard the row alone is the control.
    Under {
        text: Box<Content>,
        run: Invocation,
    },
    /// A [`Content::Note`] in the warning yellow.
    ///
    Warning(Text),
    /// A block of facts: an ink of Ink
    /// Details, a font of Fonts. A head of 24: `lead`, `name` cut with "…", in the warning color
    /// where `warn`, `right` at the right end in the secondary color; then `lines`. Asks for all
    /// the width there is. Nothing in it is pressed.
    Facts {
        lead: Lead,
        name: Text,
        warn: bool,
        right: Option<Text>,
        lines: Vec<Fact>,
    },
    /// Rows the user reorders by dragging: `keys[i]` names
    /// `rows[i]`; the list, not a row, knows the gaps, and a drop runs `run(key, to)`, `to` the
    /// 1-based place the row takes after its removal.
    Sortable {
        rows: Vec<Content>,
        keys: Vec<String>,
        run: fn(&str, usize) -> Invocation,
    },
    /// A line like a section's header without its close button, bound to `run`, with `side` at
    /// its right end; unfolded, `content` below it, indented. A pointer resting on a `title` cut
    /// with "…" shows the whole.
    Group {
        title: Text,
        folded: bool,
        run: Invocation,
        side: Option<Box<Content>>,
        content: Box<Content>,
    },
    /// A segmented control: the options as adjoining
    /// buttons, the chosen one marked; a click on an option runs its invocation. Accessible as a
    /// radio group named `label`.
    Choice {
        label: Text,
        options: Vec<(Text, Invocation)>,
        chosen: Option<usize>,
    },
    /// The tools of a palette: an icon button each, in their
    /// order, a hairline between two groups, wrapping to further rows at the width there is.
    Palette(Vec<PaletteGroup>),
    /// A tool's button in a panel, its icon drawn as the
    /// toolbar draws a tool's, pressed while `on` (the window's tool), `tip` under a resting
    /// pointer, then `label`; a click runs `run`, its `tool.pick`.
    Tool {
        icon: Icon,
        label: Text,
        tip: Text,
        on: bool,
        run: Invocation,
    },
    /// Two contents on one line: the first at its own width at
    /// the left, the second to the right edge, after a button close to it; where both do
    /// not fit whole, the second under the first.
    Line(Box<Content>, Box<Content>),
    /// A line of a tool's settings: `label` left, a number field at least 44 wide
    /// near the right edge, `unit` after it; with `tip`, a small (i) after the label shows it on
    /// hover. The field takes digits with at most `decimals` after a point or a comma, either side
    /// of it may be empty (`.4`); with `length`, a length as [`Takes::Length`] says. Enter, the
    /// focus leaving with a typed text and a command of the person's, which comes after it, run `run`
    /// with the number at `key`, a whole one as an integer; Escape drops the text. It shows the value in
    /// effect again at each. Not `enabled`: it shows its value, takes no focus and runs nothing.
    Amount {
        label: Text,
        value: f64,
        decimals: u8,
        unit: Text,
        tip: Option<Text>,
        run: Invocation,
        key: String,
        enabled: bool,
        /// A length: the field reads a unit typed after the number.
        length: Option<LengthField>,
        /// The least and the most it takes: a number typed outside runs nothing. With a
        /// least below 0 a "-" or "−" may stand before the number, and the field is wide enough for
        /// the longest number of the range. With a `length` it is not read.
        range: Option<[f64; 2]>,
        /// A checkbox in the label's place, the label its own:
        /// on or not, and what a click on it runs; with nothing to run it is disabled and shows
        /// its state, the field as `enabled` says.
        check: Option<(bool, Option<Invocation>)>,
    },
    /// A number among a row's items: a field at least 44 wide
    /// showing `value`, `unit` after it; `label` is its accessible name. Enter, the focus leaving
    /// with a typed text and a command of the person's, which comes after it, run `run` with the trimmed
    /// words at `key`, unless they are empty or `value`: what a number is, the command says; Escape drops the text.
    /// It shows `value` again as an [`Content::Amount`]'s field does. In a row it takes the free
    /// width.
    Count {
        label: Text,
        value: String,
        unit: Text,
        run: Invocation,
        key: String,
    },
    /// An icon that is a button: 16 in a box of 24 × 24, `label` its tooltip and
    /// its accessible name; a click runs `run`. `on` is drawn and read as the current tool is; not
    /// `enabled`, it is at half opacity and runs nothing. It takes the focus as a button does, and
    /// Space or Enter with the focus on it presses it.
    Press {
        icon: Icon,
        label: Text,
        run: Invocation,
        on: bool,
        enabled: bool,
    },
    /// A graph with marks to drag, set in place: a drag in it
    /// outlives every change of its content.
    Graph(Graph),
    /// A choice of a color among a tool's settings: a square
    /// of each color, the `chosen` one ringed, none where there is no such one. Each has `label`
    /// and its color's name for a screen reader and what a click on it runs. A mark's color in View
    /// is one swatch of this form, made by
    /// `ifpdf_view_guests::look::swatch`: one option, none ringed, its run opening the mark's
    /// picker.
    Colors {
        label: Text,
        /// A control in the label's place, the label then for a screen reader alone.
        before: Option<Box<Content>>,
        options: Vec<(Text, [u8; 3], Invocation)>,
        chosen: usize,
    },
    /// A choice of one in a list that a click opens: `label` left, the `chosen` option's name
    /// right of it, with a chevron.
    Pick {
        label: Text,
        options: Vec<PickOption>,
        chosen: usize,
    },
    /// The toolbar's zoom field, 104 wide, for a tool, 68 for
    /// [`Takes::Angle`]. `value` is
    /// what is in effect ("Free", "1.20 mm", a name); where it is empty the field shows `label` in
    /// gray. Enter, the focus leaving with a typed text and a command of the person's, which comes after
    /// it, run `run` with what was typed at `key`, unless it is `value` or is not what the field `takes`; Escape
    /// and a press on the chevron drop the text; each shows `value` again. The chevron,
    /// named `list`, opens the rows, a line between two groups; a row runs its own. With no rows,
    /// no chevron. `tabs` stand last in the list: a line, their places, the chosen one's rows.
    Entry {
        label: Text,
        list: Text,
        value: Text,
        takes: Takes,
        rows: Vec<Vec<EntryRow>>,
        tabs: Option<EntryTabs>,
        run: Invocation,
        key: String,
        /// [`NOTE_FIELD`] wide in place of 104: a note's.
        wide: bool,
        /// The key its settings carry `true` under when Enter ended the input; Enter then runs it
        /// also with the text shown.
        entered: Option<String>,
        /// The field takes the focus when it appears in a tab of the Settings window, for an
        /// extension's; anywhere else it gives no focus.
        focus: bool,
    },
    /// A tool's options in rows: after the tool's name,
    /// the items of `needed` on as many rows of 32 as they take, rows from the second on over the
    /// document; `last` after them on their row, cut at the bar's edge; `under` on a plate under
    /// the rows, from the first field of `needed` that takes a length ([`Takes::Length`]) where it
    /// fits whole there, else from the bar's left edge; with no such field, from that edge. `last`
    /// stands 12 after the rest; a `Line` of colors and an amount there has a short form, the amount
    /// without its visible name, which stands where the whole one would be cut and it is whole. A
    /// `Toggle` has a short form too, in `needed` or as `last`: the checkbox alone, its name for a
    /// screen reader and as its tooltip. The last needed item stands short where the whole one with `last` whole
    /// after it would not fit, so before `last` takes its own; an earlier one where the whole one,
    /// with what follows it on its row at its least, would not fit and the short one with them
    /// would. A plate of nothing but labels lets
    /// the pointer through to the page.
    Bar {
        needed: Vec<Content>,
        last: Option<Box<Content>>,
        under: Vec<Content>,
    },
    /// A link: `label` in the links' blue, underlined, a small arrow out of a frame
    /// after it; `tip`, where it leads, its tooltip. It takes the focus, Enter and Space as a
    /// button does, and a click runs `run`.
    Link {
        label: Text,
        tip: Text,
        run: Invocation,
    },
    /// One row of a settings form: `label` right-aligned in a column, `control` beside
    /// it (a `List` laid out as a row), `note` where its kind says.
    Setting {
        label: Text,
        control: Box<Content>,
        note: Option<SettingNote>,
    },
    /// A line of a tab of the settings that says what the tab lists, the rest of it, `about`, under
    /// the icon at its end.
    Explained {
        text: Text,
        about: Text,
    },
    /// A kind of the program's own, which its maker builds.
    Own(Own),
}

/// A kind the base does not know: its maker builds it. View's alone.
#[derive(Clone)]
pub struct Own {
    of: Arc<dyn OwnValue>,
    stands: Stands,
}

/// What an [`Own`] is to the row it is in and to the list it stands in, asked before anything of it is
/// built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// None of the others.
    Alone,
    /// Its words name the row for a screen reader.
    Words,
    /// The row grows with it.
    High,
    /// It is a row by itself, and a list counts it so.
    Row,
}

/// A value of the program, whatever its type: equal to another by what they are, never by where they
/// lie, so that equal contents keep their widgets.
trait OwnValue: fmt::Debug + Send + Sync {
    fn any(&self) -> &dyn Any;
    fn same(&self, other: &dyn Any) -> bool;
}

impl<T: fmt::Debug + PartialEq + Send + Sync + 'static> OwnValue for T {
    fn any(&self) -> &dyn Any {
        self
    }

    fn same(&self, other: &dyn Any) -> bool {
        other.downcast_ref::<T>() == Some(self)
    }
}

impl PartialEq for Own {
    fn eq(&self, other: &Own) -> bool {
        self.stands == other.stands && (*self.of).same((*other.of).any())
    }
}

impl Own {
    pub fn new(value: impl fmt::Debug + PartialEq + Send + Sync + 'static, stands: Stands) -> Own {
        let of = Arc::new(value);
        Own { of, stands }
    }

    /// The value, where it is of this type.
    pub fn of<T: 'static>(&self) -> Option<&T> {
        (*self.of).any().downcast_ref()
    }

    pub fn stands(&self) -> Stands {
        self.stands
    }
}

impl fmt::Debug for Own {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (*self.of).fmt(f)
    }
}

impl Content {
    /// Gives each tree among the rows of this content its one stop of Tab, and one to all its other
    /// rows that take the keys, whatever stands between them: the first
    /// selected row, else the first. The rows of one tree are those with `tree` and no other row
    /// between them. A long list's rows are at hand in part alone: its widget knows which are in view.
    pub fn mark_stops(&mut self) {
        Content::mark_all([self]);
    }

    /// The same over the parts of one panel.
    pub fn mark_all<'a>(parts: impl IntoIterator<Item = &'a mut Content>) {
        fn mark(rows: &mut [&mut Content]) {
            let selected = |row: &&mut Content| matches!(row, Content::Row { selected: true, .. });
            let first = rows.iter().position(selected).unwrap_or(0);
            for (at, row) in rows.iter_mut().enumerate() {
                if let Content::Row { stop, .. } = row {
                    *stop = Some(at == first);
                }
            }
        }
        let mut rows = Vec::new();
        for part in parts {
            part.rows(&mut rows);
        }
        let of_tree = |row: &&mut Content| matches!(row, Content::Row { tree: Some(_), .. });
        for tree in rows.split_mut(|row| !of_tree(row)) {
            mark(tree);
        }
        rows.retain(|row| !of_tree(row) && row.takes_keys());
        mark(&mut rows);
    }

    /// Whether it is a row that takes the keys: with a command, of a tree, or with an eye that can be
    /// pressed.
    pub fn takes_keys(&self) -> bool {
        match self {
            Content::Row {
                items, run, tree, ..
            } => run.is_some() || tree.is_some() || items.iter().any(|item| item.eye().is_some()),
            _ => false,
        }
    }

    /// What an eye runs, where it can be pressed.
    pub fn eye(&self) -> Option<&Invocation> {
        match self {
            Content::Eye { run, enabled, .. } => enabled.then_some(run),
            _ => None,
        }
    }

    /// The rows of this list, those of the lists and the unfolded groups in it among them: a folded
    /// group's are not built.
    fn rows<'a>(&'a mut self, out: &mut Vec<&'a mut Content>) {
        match self {
            Content::List(items) => items.iter_mut().for_each(|item| item.rows(out)),
            Content::Parts {
                head, items, foot, ..
            } => {
                let all = head.iter_mut().chain(items).chain(foot);
                all.for_each(|item| item.rows(out));
            }
            Content::Group { folded: true, .. } => {}
            Content::Group { content, .. } => content.rows(out),
            Content::Sortable { rows, .. } => rows.iter_mut().for_each(|row| row.rows(out)),
            Content::Row { .. } => out.push(self),
            _ => {}
        }
    }

    /// This text as that of the row above it, which runs `run`.
    pub fn under(self, run: &Invocation) -> Content {
        Content::Under {
            text: Box::new(self),
            run: run.clone(),
        }
    }

    /// The content itself: of a [`Content::Under`] its text.
    pub fn told(&self) -> &Content {
        match self {
            Content::Under { text, .. } => text,
            other => other,
        }
    }
}
