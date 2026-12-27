//! A long list of an extension's in a drawer:
//! what it shows, as data alone, and what the list tells back, the rows it has places for
//! ([`RowsNear`]). The rows are asked at every refresh and kept nowhere here.

use std::ops::Range;

use super::Session;
use crate::{Content, WindowId};

/// A list of a drawer: how many rows, each how high, and those asked.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelRows {
    pub panel: String,
    /// The list's own: another is another list.
    pub id: String,
    pub count: u32,
    /// Logical pixels.
    pub height: f64,
    pub show: Option<ShowRow>,
    /// The rows asked, each with its index, in order; none: late.
    pub rows: Vec<(u32, Option<Content>)>,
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

impl Session {
    /// What the list of the window's open drawer has places for. Another document leaves it: the
    /// list tells its places only as they change.
    pub fn set_rows_near(&mut self, window: WindowId, near: RowsNear) {
        self.rows_near.insert(window, near);
    }

    /// The ranges to ask of the list `id` of `panel`, now of `count` rows: none empty, none past its
    /// end, for it may have got shorter since it told them.
    pub(crate) fn rows_asked(
        &self,
        window: WindowId,
        (panel, id): (&str, &str),
        count: u32,
    ) -> Vec<Range<u32>> {
        let near =
            (self.rows_near.get(&window)).filter(|near| near.panel == panel && near.id == id);
        (near.into_iter().flat_map(|near| &near.ranges))
            .map(|range| range.start..range.end.min(count))
            .filter(|range| !range.is_empty())
            .collect()
    }
}
