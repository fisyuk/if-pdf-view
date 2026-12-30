//! A long list of a panel, an extension's in a
//! drawer or View's own (Objects, Layers): what it shows, as data alone, and what the list tells back,
//! the rows it has places for ([`RowsNear`]). The rows are asked at every refresh and kept nowhere here.

use std::ops::Range;

use super::Session;
use crate::{Content, WindowId};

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
    /// What the list of a panel of the window has places for. Another document leaves it, in the
    /// same tab or in another of the window: the list tells its places only as they change.
    pub fn set_rows_near(&mut self, window: WindowId, near: RowsNear) {
        if let Some(frame) = self.frame_mut(window) {
            frame.rows_near.insert(near.panel.clone(), near);
        }
    }

    /// The ranges to ask of the list `id` of `panel`, now of `count` rows: none empty, none past its
    /// end, for it may have got shorter since it told them.
    pub(crate) fn rows_asked(
        &self,
        window: WindowId,
        (panel, id): (&str, &str),
        count: u32,
    ) -> Vec<Range<u32>> {
        let near = (self.frame(window))
            .and_then(|frame| frame.rows_near.get(panel))
            .filter(|near| near.id == id);
        (near.into_iter().flat_map(|near| &near.ranges))
            .map(|range| range.start..range.end.min(count))
            .filter(|range| !range.is_empty())
            .collect()
    }
}

/// The long list `id` of View's own `panel` as the window shows it now: `walk` goes over all its rows
/// and makes those asked alone.
pub(crate) fn own_rows(
    (session, window): (&Session, WindowId),
    (panel, id): (&str, &str),
    apart: bool,
    walk: impl FnOnce(&mut Walked),
) -> Content {
    let mut walked = Walked {
        asked: session.rows_asked(window, (panel, id), u32::MAX),
        range: 0,
        count: 0,
        rows: Vec::new(),
    };
    walk(&mut walked);
    Content::Rows(PanelRows {
        panel: panel.to_string(),
        id: id.to_string(),
        count: walked.count,
        height: ROW_HEIGHT,
        apart,
        show: None,
        rows: walked.rows,
    })
}

/// The rows of a list of View's own as they are walked: all counted, those asked kept.
pub(crate) struct Walked {
    /// In order, and the first of them the walk is not past.
    asked: Vec<Range<u32>>,
    range: usize,
    count: u32,
    rows: Vec<(u32, Option<Content>)>,
}

/// A row counted: its index, and where it goes among the rows kept, if it was asked.
#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub index: u32,
    place: Option<usize>,
}

impl Slot {
    pub(crate) fn asked(self) -> bool {
        self.place.is_some()
    }
}

impl Walked {
    /// Counts the next row. Its content may be put after the rows that follow it are walked.
    pub(crate) fn next(&mut self) -> Slot {
        let index = self.count;
        self.count = index.saturating_add(1);
        while (self.asked.get(self.range)).is_some_and(|range| range.end <= index) {
            self.range += 1;
        }
        let asked = (self.asked.get(self.range)).is_some_and(|range| range.contains(&index));
        let place = asked.then(|| {
            self.rows.push((index, None));
            self.rows.len() - 1
        });
        Slot { index, place }
    }

    /// The content of the row at `slot`, where it was asked.
    pub(crate) fn put(&mut self, slot: Slot, row: Content) {
        if let Some((_, place)) = slot.place.and_then(|place| self.rows.get_mut(place)) {
            *place = Some(row);
        }
    }
}
