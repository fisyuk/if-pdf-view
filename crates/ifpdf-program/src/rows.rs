//! A long list as data alone: what it shows, the row to be shown, and what the list tells back, the rows
//! it has places for and those it holds.

use std::ops::Range;

use crate::content::Content;

/// The height of a row of View's own lists, logical pixels: of its widget too.
pub const ROW_HEIGHT: f64 = 24.0;

/// A list of a panel: how many rows, each how high, and those asked.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelRows {
    pub panel: String,
    /// The list's own: another is another list.
    pub id: String,
    pub count: u32,
    /// Logical pixels.
    pub height: f64,
    /// The rows stand as far apart as the items of a drawer's list, not back to back.
    pub apart: bool,
    pub show: Option<ShowRow>,
    /// The rows asked, each with its index, in order; none: late.
    pub rows: Vec<(u32, Option<Content>)>,
    /// The lasting key of each row given, a late one's too, by its index; none where the list
    /// gives none.
    pub keys: Vec<(u32, u64)>,
    /// What moved since the list was shown last, by its keys.
    pub moved: Option<RowsMoved>,
}

impl PanelRows {
    /// Whose list it is: the panel and the list's own name.
    pub fn list(&self) -> (&str, &str) {
        (&self.panel, &self.id)
    }
}

/// A row to be brought into view, once for each `request`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShowRow {
    pub row: u32,
    pub request: u32,
    /// Its top to the top of the view, also of one whole in view; else to the middle.
    pub top: bool,
}

/// The rows a list has places for: those in view with one more on each side, and the row with the
/// focus with its neighbors.
#[derive(Clone, Debug, PartialEq)]
pub struct RowsNear {
    pub panel: String,
    pub id: String,
    /// In order, apart from each other.
    pub ranges: Vec<Range<u32>>,
}

/// What a list with keys shows as a refresh begins: the list on the
/// screen is what the rows given are compared with.
#[derive(Clone, Debug, PartialEq)]
pub struct RowsHeld {
    pub panel: String,
    pub id: String,
    /// As the list told them last, in [`RowsNear`]: the application may refresh before that is taken.
    pub ranges: Vec<Range<u32>>,
    /// The places it has whose key is known, in order.
    pub keys: Vec<(u32, u64)>,
    /// The row being read, which keeps its place on the screen.
    pub read: Option<u32>,
    pub focused: Option<u32>,
}

/// Where the rows a list held are now.
#[derive(Clone, Debug, PartialEq)]
pub struct RowsMoved {
    /// Each held place by its former index; none: the row is gone.
    pub rows: Vec<(u32, Option<u32>)>,
    /// The former and the new index of the row that keeps its place on the screen: the one being read,
    /// or the nearest that is left.
    pub kept: Option<(u32, u32)>,
}
