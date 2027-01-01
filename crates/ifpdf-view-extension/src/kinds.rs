//! The kinds of [`Content`] said by what they mean: each structure turns into the kind of its name
//! ([`From`]), so nothing new crosses to View and the JSON is that of the kind. Named through the
//! module, as `kinds::Row`, for a name like `Row` is easily a program's own.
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

use crate::{
    Content, EntryRow, EntryTabs, Fact, Hover, Invocation, Lead, ShowRow, Takes, Text, TreeItem,
    Turn,
};

/// The height of a row of one line in View's own lists.
const ROW: f64 = 24.0;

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
}

impl Rows {
    pub fn new(id: impl Into<String>, count: u32) -> Rows {
        Rows {
            id: id.into(),
            count,
            show: None,
        }
    }
}

impl From<Rows> for Content {
    fn from(rows: Rows) -> Content {
        Content::Rows {
            id: rows.id,
            count: rows.count,
            height: ROW,
            show: rows.show,
        }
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
