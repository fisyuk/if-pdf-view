//! The kinds of declared content that are View's own:
//! each speaks of a page, of an ink's kind, of a display or of a command of the document, so the
//! common base does not know them. They stand in a panel's content by its one door, [`Content::Own`].

use crate::extension::{Content, Own, Stands};
use crate::inks::ShownKind;
use crate::session::omitted::at_least;
use crate::{Invocation, Text, TextKey};

/// A kind of content that only a program with a document has.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewKind {
    /// The page in small with a frame around what the window shows,
    /// set in place: a drag in it outlives every change of its content.
    Navigator(crate::Navigator),
    /// The pages of a document in small, set in place: a press on
    /// one goes to it.
    Thumbnails(crate::Thumbnails),
    /// A place an extension draws in itself and takes the pointer and the keys: its part is
    /// asked at once, with no attendant between. Its ratio and its name are set in place.
    Canvas(crate::PanelCanvas),
    /// The zoom under the navigator: minus, a slider with its knob at `at`, 0 to 1, plus,
    /// then the zoom as a text; set in place.
    ZoomRow { at: f64, text: Text },
    /// The buttons under an open row that leads to places, `depth`
    /// steps of 16 in: icon buttons at the left, the worded ones of `right` at the right edge, and
    /// at the right edge of the first line the icon button of `copy`.
    Places {
        depth: u8,
        turn: Option<PlaceTurn>,
        /// `view.zoom.place` of the place the row is at.
        zoom: Invocation,
        /// The next press gives the zoom before back: the window's state, not the row's.
        near: bool,
        right: Vec<(Text, Invocation)>,
        /// `None` where the row has nothing to copy.
        copy: Option<Invocation>,
    },
    /// A right-aligned value of the ink meter's area; with `area`, the covered area
    /// drawn right-aligned before it, as wide as it needs.
    Meter { text: Text, area: Option<Text> },
    /// The line a ruler is held to: an end mark at each end,
    /// their centers `length` logical pixels apart, `caption` under its middle. It starts at the
    /// column of a setting's values where that has `room` for a line, else it stands in the middle.
    Ruler {
        length: f64,
        room: f64,
        caption: Text,
    },
    /// A line of braille's cells: each
    /// cell its six places and what stands under it, as many cells to a line as the width holds,
    /// the rest going on below, indented by half a cell. `label` is its accessible name, the
    /// line's text.
    Braille {
        label: Text,
        cells: Vec<BrailleCell>,
    },
    /// The 16 × 16 mark of an ink's kind right of its name,
    /// `tooltip` its rule; Normal has none.
    KindMark { kind: ShownKind, tooltip: Text },
    /// The substrate's row: an ink row with no eye, its
    /// swatch of `colors` (one, or a clear film's checker as four quadrants, left to right, top
    /// to bottom) running `run` on a click, `label` beside it, `tooltip` the row's, a hairline
    /// under it as under a list's summary. Never dragged.
    SubstrateRow {
        colors: Vec<[u8; 3]>,
        label: Text,
        tooltip: Text,
        run: Invocation,
    },
}

impl ViewKind {
    /// The kind of View's that `own` is; none of another maker's.
    pub fn of(own: &Own) -> Option<&ViewKind> {
        own.of()
    }
}

/// The one place that says how each kind stands in a row and in a list.
impl From<ViewKind> for Content {
    fn from(kind: ViewKind) -> Content {
        let stands = match &kind {
            ViewKind::Navigator(_)
            | ViewKind::Thumbnails(_)
            | ViewKind::Canvas(_)
            | ViewKind::ZoomRow { .. }
            | ViewKind::Places { .. }
            | ViewKind::KindMark { .. } => Stands::Alone,
            ViewKind::Meter { .. } => Stands::Words,
            ViewKind::Ruler { .. } | ViewKind::Braille { .. } => Stands::High,
            ViewKind::SubstrateRow { .. } => Stands::Row,
        };
        Content::Own(Own::new(kind, stands))
    }
}

/// A cell of a [`ViewKind::Braille`]: its raised dots, bits 0 to 5 for dots 1 to 6, and what stands
/// under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrailleCell {
    pub dots: u8,
    pub under: String,
    pub look: CellLook,
    /// A thin red frame stands around it.
    pub framed: bool,
}

/// How a braille cell is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellLook {
    /// Its letter under it; an empty cell, nothing.
    Letter,
    /// An indicator, its mark under it in gray: "#", "⇧".
    Sign,
    /// A cell the language does not know: its dots in red, nothing under it.
    Unknown,
    /// An unsure cell: its dots in red, "?" under it.
    Unsure,
}

/// The place of its row a [`ViewKind::Places`] is at: `at`, from 1, of `count`, and `more` where there
/// may be others past them: "1 of 128+".
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceTurn {
    pub at: u32,
    pub count: u32,
    pub more: bool,
    pub previous: Invocation,
    pub next: Invocation,
}

impl PlaceTurn {
    /// "2 of 5".
    pub fn note(&self) -> Text {
        place_at(&self.at.to_string(), &self.of())
    }

    fn of(&self) -> String {
        at_least(self.count as usize, self.more)
    }

    /// The notes no other of the row's is wider than: a digit's width is the font's.
    pub fn widest(&self) -> Vec<Text> {
        let digits = self.count.to_string().len();
        let widest = |digit: char| place_at(&digit.to_string().repeat(digits), &self.of());
        ('0'..='9').map(widest).collect()
    }
}

/// The turn of an open row, `at` of `count`.
pub(crate) fn place_at(at: &str, count: &str) -> Text {
    Text::Message {
        key: TextKey::message("place-at"),
        args: vec![("at", at.to_string()), ("count", count.to_string())],
    }
}
