//! The kinds of [`Content`] said by what they mean: each structure turns into the kind of its name
//! ([`From`]). Named through the module, as `kinds::Row`, for a name like `Row` is easily a program's own.
//!
//! Most are another way to write a kind that stood before them: nothing new crosses to View and the JSON
//! is that of the kind. Of these it is not so: the kind holds the structure, which has a JSON of its own:
//! [`Pinned`], [`MainButton`], [`TwoLines`], [`Controls`].
//!
//! These may get fields: write one with `..`, over its `Default` or over its `new`, which takes what
//! the kind cannot be without.
//!
//! ```
//! use ifpdf_view_extension::{Content, Text, kinds};
//!
//! let row: Content = kinds::Row {
//!     items: vec![Content::Label(Text::Plain("Trim".to_string()))],
//!     state: kinds::RowState::Done,
//!     ..Default::default()
//! }
//! .into();
//! # assert!(matches!(row, Content::Row { dimmed: true, .. }));
//! ```

use serde::{Deserialize, Serialize};

use crate::{
    Content, EntryRow, EntryTabs, Fact, Hover, Invocation, Lead, LengthField, PickOption, ShowRow,
    Takes, Text, TreeItem, Turn,
};

/// The height of a row of one line in View's own lists.
const ROW: f64 = 24.0;
/// That of a row with [`TwoLines`]: two lines of 18 and 3 above and under them.
const ROW_OF_TWO: f64 = 42.0;

/// [`Content::Row`]: a row of a list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub items: Vec<Content>,
    pub selected: bool,
    /// How the thing of the row stands; in place of `dimmed`.
    pub state: RowState,
    pub tooltip: Option<Text>,
    pub run: Option<Invocation>,
    pub context: Option<Invocation>,
    pub tree: Option<TreeItem>,
    pub hover: Option<Hover>,
}

/// How the thing of a [`Row`] stands. How each looks is View's.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowState {
    #[default]
    Usual,
    /// Switched off, or not to be done now.
    Off,
    /// In order, or settled: nothing is left to do.
    Done,
    /// The file has it, the page shown has not.
    NotHere,
    /// Of an earlier state of the file or of the settings: out of date.
    Former,
    /// Said in passing; the weight is on the other rows.
    Aside,
    /// Names the rows under it, in a long list ([`Content::Rows`]), where a [`Heading`] cannot stand.
    Head,
}

impl From<Row> for Content {
    fn from(row: Row) -> Content {
        Content::Row {
            items: row.items,
            selected: row.selected,
            dimmed: row.state != RowState::Usual,
            tooltip: row.tooltip,
            run: row.run,
            context: row.context,
            tree: row.tree,
            hover: row.hover,
        }
    }
}

/// [`Content::Heading`]: the name of what stands under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub text: Text,
    pub tip: Option<Text>,
    /// How many there are, or how it stands, in a word; in place of `right`.
    pub count: Option<Text>,
    /// What one may do with all of it: the words and the command; in place of `button`.
    pub action: Option<(Text, Invocation)>,
}

impl Heading {
    pub fn new(text: Text) -> Heading {
        Heading {
            text,
            tip: None,
            count: None,
            action: None,
        }
    }
}

impl From<Heading> for Content {
    fn from(heading: Heading) -> Content {
        Content::Heading {
            text: heading.text,
            tip: heading.tip,
            right: heading.count,
            button: heading.action,
        }
    }
}

/// [`Content::Places`]: the buttons under an open row that leads to places.
#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    /// How many levels in their line stands: that of the row, 0 for one at the top of its list, or one
    /// more where it stands under the row's text.
    pub depth: u8,
    /// `None` where the row has one place.
    pub turn: Option<Turn>,
    /// The place the row is at now, as [`Effect::Show`](crate::Effect::Show) names one.
    pub page: usize,
    pub rect: [f64; 4],
    /// What else one may do there, the words and the command of each, in their order; in place of
    /// `right`.
    pub actions: Vec<(Text, Invocation)>,
    /// The command of the Copy button; `None` where the row has nothing to copy.
    pub copy: Option<Invocation>,
}

impl Places {
    /// Of a row at the top of its list, with one place, in line with the row and not under its text.
    pub fn new(page: usize, rect: [f64; 4]) -> Places {
        Places {
            depth: 0,
            turn: None,
            page,
            rect,
            actions: Vec::new(),
            copy: None,
        }
    }
}

impl From<Places> for Content {
    fn from(places: Places) -> Content {
        Content::Places {
            depth: places.depth,
            turn: places.turn,
            page: places.page,
            rect: places.rect,
            right: places.actions,
            copy: places.copy,
        }
    }
}

/// [`Content::Facts`]: a thing's name and what there is to say of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub lead: Lead,
    pub name: Text,
    pub warn: bool,
    /// How many there are, or how it stands, in a word; in place of `right`.
    pub count: Option<Text>,
    pub lines: Vec<Fact>,
}

impl Facts {
    /// With no lead and no warning.
    pub fn new(name: Text) -> Facts {
        Facts {
            lead: Lead::Bare,
            name,
            warn: false,
            count: None,
            lines: Vec::new(),
        }
    }
}

impl From<Facts> for Content {
    fn from(facts: Facts) -> Content {
        Content::Facts {
            lead: facts.lead,
            name: facts.name,
            warn: facts.warn,
            right: facts.count,
            lines: facts.lines,
        }
    }
}

/// [`Content::Group`]: a part with a title that folds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub title: Text,
    pub folded: bool,
    /// What a press on the title runs.
    pub run: Invocation,
    /// What acts on the group as a whole; in place of `side`.
    pub control: Option<Content>,
    pub content: Content,
}

impl Group {
    /// An open one.
    pub fn new(title: Text, run: Invocation, content: Content) -> Group {
        Group {
            title,
            folded: false,
            run,
            control: None,
            content,
        }
    }
}

impl From<Group> for Content {
    fn from(group: Group) -> Content {
        Content::Group {
            title: group.title,
            folded: group.folded,
            run: group.run,
            side: group.control.map(Box::new),
            content: Box::new(group.content),
        }
    }
}

/// [`Content::Bar`]: what a tool shows in the tool options bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bar {
    pub needed: Vec<Content>,
    /// What may be cut where there is no room; in place of `last`.
    pub extra: Option<Content>,
    /// What comes with them: a hint, the fields of the thing held; in place of `under`.
    pub more: Vec<Content>,
}

impl From<Bar> for Content {
    fn from(bar: Bar) -> Content {
        Content::Bar {
            needed: bar.needed,
            last: bar.extra.map(Box::new),
            under: bar.more,
        }
    }
}

/// [`Content::Entry`]: a field with a list of what may be put in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub label: Text,
    pub list: Text,
    pub value: Text,
    pub takes: Takes,
    pub rows: Vec<Vec<EntryRow>>,
    pub tabs: Option<EntryTabs>,
    pub run: Invocation,
    pub key: String,
    /// What the field is for; in place of `wide`.
    pub holds: Holds,
    /// As in [`Content::Entry`].
    pub entered: Option<String>,
    /// As in [`Content::Entry`].
    pub focus: bool,
}

/// What a field holds ([`Entry`]). How wide it is for that is View's.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Holds {
    /// A number, a name.
    #[default]
    Short,
    /// A note, an address, a sentence.
    Long,
}

impl Entry {
    /// An empty one with nothing in its list, which has the name of the field.
    pub fn new(label: Text, takes: Takes, key: impl Into<String>, run: Invocation) -> Entry {
        Entry {
            list: label.clone(),
            label,
            value: Text::Plain(String::new()),
            takes,
            rows: Vec::new(),
            tabs: None,
            run,
            key: key.into(),
            holds: Holds::Short,
            entered: None,
            focus: false,
        }
    }
}

impl From<Entry> for Content {
    fn from(entry: Entry) -> Content {
        Content::Entry {
            label: entry.label,
            list: entry.list,
            value: entry.value,
            takes: entry.takes,
            rows: entry.rows,
            tabs: entry.tabs,
            run: entry.run,
            key: entry.key,
            wide: entry.holds == Holds::Long,
            entered: entry.entered,
            focus: entry.focus,
        }
    }
}

/// [`Content::Rows`]: a long list of rows of one line, as high as in View's own lists; in place of a
/// `height` in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Rows {
    pub id: String,
    pub count: u32,
    pub show: Option<ShowRow>,
    /// How many lines of words its rows have: one height for all of them.
    pub lines: RowLines,
}

/// The height of the rows of a long list ([`Rows`]).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowLines {
    #[default]
    One,
    /// Rows that may have [`TwoLines`]: in a list of [`RowLines::One`] those stop the extension.
    Two,
}

impl RowLines {
    /// The height in [`Content::Rows`].
    pub fn height(self) -> f64 {
        match self {
            RowLines::One => ROW,
            RowLines::Two => ROW_OF_TWO,
        }
    }
}

impl Rows {
    pub fn new(id: impl Into<String>, count: u32) -> Rows {
        Rows {
            id: id.into(),
            count,
            show: None,
            lines: RowLines::default(),
        }
    }
}

impl From<Rows> for Content {
    fn from(rows: Rows) -> Content {
        Content::Rows {
            id: rows.id,
            count: rows.count,
            height: rows.lines.height(),
            show: rows.show,
        }
    }
}

/// [`Content::Pinned`]: a panel whose list scrolls between a head and a foot that stay. It is the whole
/// answer for a panel at [`PanelPlace::Drawer`](crate::PanelPlace::Drawer),
/// [`Source`](crate::PanelPlace::Source) or [`Work`](crate::PanelPlace::Work); anywhere else, or inside
/// other content, it stops the extension.
///
/// The head and the foot are as high as what is in them, the head at most half of the column and the foot
/// at most half of what the head leaves; what is higher scrolls within itself.
///
/// Give the head and the foot the same number of items each time, a button off rather than gone: with
/// another number they go to their top. And answer with this kind always, for a panel that turns from it
/// into a [`Content::List`] or back is built anew, with what was half typed in it lost.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pinned {
    /// What stays over the list, under the title of the panel: a total, a filter, a switch. In a column of
    /// tabs the panel has no title line, and the head begins right under the tabs.
    pub head: Vec<Content>,
    /// What scrolls, as the items of a [`Content::List`]: a long list ([`Rows`]) alone or among them, a
    /// short one, or words where there is nothing to list.
    pub body: Vec<Content>,
    /// What stays under it, for the most part buttons.
    pub foot: Vec<Content>,
}

impl From<Pinned> for Content {
    fn from(pinned: Pinned) -> Content {
        Content::Pinned(pinned)
    }
}

/// [`Content::TwoLines`]: the name of a row and, under it, a line that says more, in the gray of a second
/// word; each cut with "…" and whole under a resting pointer. Written over [`TwoLines::new`].
///
/// An item of a [`Row`], one a row: two in one, or one anywhere else, stop the extension. It takes the rest of
/// the line as a [`Content::Label`] does, and the other items stand at the middle of the row. Without `more`
/// the name stands at the middle of the same height. In a long list ([`Rows`]) the list says
/// `lines: RowLines::Two`.
///
/// Beside it a [`Content::Toggle`] whose label is the same as `name` draws its box alone, a
/// [`Content::Count`] has its own width and not half of the row, and a [`Content::Note`] is cut and never goes
/// under the name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TwoLines {
    pub name: Text,
    #[serde(default)]
    pub more: Option<Text>,
}

impl TwoLines {
    /// A name with nothing under it.
    pub fn new(name: Text) -> TwoLines {
        TwoLines { name, more: None }
    }
}

impl From<TwoLines> for Content {
    fn from(lines: TwoLines) -> Content {
        Content::TwoLines(lines)
    }
}

/// [`Content::MainButton`]: what one opens the panel for, blue and as wide as the panel's content, or as
/// wide as its words beside a [`Content::Button`]. The other fields over [`MainButton::new`].
///
/// One to a panel: a second one stops the extension, also where it is in a group that is closed. It
/// is an item of its own, in a panel of any place, in the head or the foot of a [`Pinned`], in a
/// panel's own window and in a [`Content::Group`]. In a row, a tool's options or the status line it stops
/// the extension.
///
/// (0.56) In all those places it may also be one side of a [`Content::Line`], first or second, whose other
/// side is a [`Content::Button`]: the two stand side by side from the left, each as wide as its words, or
/// one under the other, each as wide as the panel's content, where they do not fit. Beside anything else
/// it stops the extension.
///
/// Leave it in the answer with `enabled` off while there is nothing to do or the work is going on:
/// the label, the tip and `enabled` change in place, and the focus stays on it. Enter in a field of the
/// panel does not press it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MainButton {
    pub label: Text,
    pub run: Invocation,
    pub enabled: bool,
    /// Shown under a resting pointer whether it is on or off; a screen reader hears it after the label.
    #[serde(default)]
    pub tip: Option<Text>,
}

impl MainButton {
    /// One that is on, with no tip.
    pub fn new(label: Text, run: Invocation) -> MainButton {
        MainButton {
            label,
            run,
            enabled: true,
            tip: None,
        }
    }
}

impl From<MainButton> for Content {
    fn from(button: MainButton) -> Content {
        Content::MainButton(button)
    }
}

/// There is nothing to show here, in words.
pub fn nothing(text: Text) -> Content {
    Content::Middle(text)
}

/// A text whose end matters as much as its beginning, as a code or a path: where it does not fit, it is
/// cut in between and is whole under a resting pointer.
pub fn coded(text: Text) -> Content {
    Content::Middle(text)
}

/// [`Content::Controls`]: controls that belong together, as a comparison and its number, or a language and
/// a text in it. They stand on one line where all fit whole; else on two, the first alone over the others,
/// of numbers alone half over half; else each on its own. Only then is a long one cut.
///
/// It stands in a panel, by itself, in a [`Content::Group`] or as an item of a [`Row`] of a short list, of a
/// tree too, where it takes the rest of the line and the row grows with it. In a row of a long list, whose
/// rows have one height, in a tool's options, in a pop-up, in the status line, in a tab of the Settings
/// window, or with no control in it, it stops the extension.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Controls {
    pub controls: Vec<Control>,
}

/// One of [`Controls`]. Its label is for a screen reader and is not drawn; an empty text alone shows it in
/// gray.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Control {
    Pick(Pick),
    Number(Number),
    Words(Words),
}

/// A choice from a list: an option picked runs its own. As wide as its widest option.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pick {
    pub label: Text,
    pub options: Vec<PickOption>,
    /// Which of them is chosen.
    pub chosen: usize,
}

impl Pick {
    pub fn new(label: Text, options: Vec<PickOption>, chosen: usize) -> Pick {
        Pick {
            label,
            options,
            chosen,
        }
    }
}

/// A number. Enter, and the focus leaving with a typed text, run `run` with what was typed at `key`; a
/// command of the person's, by a button, a key or a menu, does it too, and comes after it. At `key` is **a
/// number, or the text itself where it is none**: one View cannot read, one outside `range`, an empty field.
/// Keep the text and answer with [`Typed::Text`]: the person goes on with it, and until it is a number the
/// rule is not finished. View tells the person why the field did not take it; the text shown already
/// runs nothing. The command's schema names both types at `key`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Number {
    pub label: Text,
    /// A short word drawn before the field: "C", "from". It is for the eye alone: say it in `label` too.
    #[serde(default)]
    pub before: Option<Text>,
    pub value: Typed,
    /// Drawn after the field; typed after a number, it is taken off.
    pub unit: Text,
    /// The most digits after the point.
    #[serde(default)]
    pub decimals: u8,
    /// The least and the most number, both taken; none below 0 without one.
    #[serde(default)]
    pub range: Option<[f64; 2]>,
    /// The number is a length: as in [`Content::Amount`]. The unit of a number goes out at its key; with a
    /// text that key is as `run` has it, for the text holds the unit too. The `range` is not read.
    #[serde(default)]
    pub length: Option<LengthField>,
    pub run: Invocation,
    pub key: String,
}

impl Number {
    /// A whole number of no unit.
    pub fn new(label: Text, value: Typed, key: impl Into<String>, run: Invocation) -> Number {
        Number {
            label,
            before: None,
            value,
            unit: Text::Plain(String::new()),
            decimals: 0,
            range: None,
            length: None,
            run,
            key: key.into(),
        }
    }
}

/// What the field of a [`Number`] shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Typed {
    Number(f64),
    /// The text as the person typed it; "" an empty field.
    Text(String),
}

/// Any words, typed or taken from a list: the name of an ink. Enter, and the focus leaving with a typed
/// text, run `run` with it at `key`, an empty one too, and so does a command of the person's, which comes
/// after it; a row of the list runs its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Words {
    pub label: Text,
    pub value: Text,
    /// The list, in groups with a line between two; with none of them a free text, and no arrow.
    #[serde(default)]
    pub rows: Vec<Vec<EntryRow>>,
    pub run: Invocation,
    pub key: String,
}

impl Words {
    /// A free text.
    pub fn new(label: Text, value: Text, key: impl Into<String>, run: Invocation) -> Words {
        Words {
            label,
            value,
            rows: Vec::new(),
            run,
            key: key.into(),
        }
    }
}

impl From<Controls> for Content {
    fn from(controls: Controls) -> Content {
        Content::Controls(controls)
    }
}
