//! A long list of a panel, an extension's in a
//! drawer or View's own (Objects, Layers): what it shows, as data alone, and what the list tells back,
//! the rows it has places for ([`RowsNear`]). The rows are asked at every refresh and kept nowhere here.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

pub use ifpdf_program::rows::{PanelRows, ROW_HEIGHT, RowsHeld, RowsMoved, RowsNear, ShowRow};

use super::Session;
use crate::{Content, WindowId};

/// What a window keeps of its long lists between two refreshes.
#[derive(Clone, Default)]
pub(super) struct Places {
    /// By panel.
    near: HashMap<String, RowsNear>,
    held: Option<RowsHeld>,
}

impl Session {
    /// Tells what the drawer's long list with keys has as a refresh begins; none for one without keys.
    pub fn set_rows_held(&mut self, window: WindowId, held: Option<RowsHeld>) {
        if let Some(frame) = self.frame_mut(window) {
            frame.rows_near.held = held;
        }
    }

    /// What the list `id` of `panel` holds in the window ([`Session::set_rows_held`]).
    pub(crate) fn rows_held(
        &self,
        window: WindowId,
        (panel, id): (&str, &str),
    ) -> Option<&RowsHeld> {
        let held = self.frame(window)?.rows_near.held.as_ref();
        held.filter(|held| (held.panel.as_str(), held.id.as_str()) == (panel, id))
    }

    /// What the list of a panel of the window has places for. Another document leaves it, in the
    /// same tab or in another of the window: the list tells its places only as they change.
    pub fn set_rows_near(&mut self, window: WindowId, near: RowsNear) {
        if let Some(frame) = self.frame_mut(window) {
            frame.rows_near.near.insert(near.panel.clone(), near);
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
            .and_then(|frame| frame.rows_near.near.get(panel))
            .filter(|near| near.id == id)
            .map(|near| &near.ranges);
        let held = self.rows_held(window, (panel, id)).map(|held| &held.ranges);
        (held.or(near).into_iter().flatten())
            .map(|range| range.start..range.end.min(count))
            .filter(|range| !range.is_empty())
            .collect()
    }
}

/// The long list `id` of View's own `panel` as the window shows it now: `walk` goes over all its rows
/// and makes those asked alone. In a `drawer` its rows stand as the items there and have their keys, as an
/// extension's may: where one it held has moved, the list is walked again for where each is now and for
/// the rows at the new places.
pub(crate) fn own_rows(
    (session, window): (&Session, WindowId),
    (panel, id): (&str, &str),
    drawer: bool,
    walk: impl Fn(&mut Walked),
) -> Content {
    let mut walked = Walked::over(session.rows_asked(window, (panel, id), u32::MAX));
    walk(&mut walked);
    let held = session
        .rows_held(window, (panel, id))
        .filter(|held| drawer && !walked.stands(held));
    let moved = held.map(|held| {
        let mut finding = Walked::over(Vec::new());
        finding.sought = Some(held.keys.iter().map(|(_, key)| (*key, None)).collect());
        walk(&mut finding);
        let now = |key: &u64| *finding.sought.as_ref()?.get(key)?;
        let rows: Vec<(u32, Option<u32>)> = (held.keys.iter())
            .map(|(was, key)| (*was, now(key)))
            .collect();
        let kept = held.read.and_then(|read| kept(&rows, read));
        walked = Walked::over(moved_ranges(held, &rows, kept, finding.count));
        walk(&mut walked);
        RowsMoved { rows, kept }
    });
    Content::Rows(PanelRows {
        panel: panel.to_string(),
        id: id.to_string(),
        count: walked.count,
        height: ROW_HEIGHT,
        apart: drawer,
        show: None,
        rows: walked.rows,
        keys: if drawer { walked.keys } else { Vec::new() },
        moved,
    })
}

/// The rows of a list of View's own as they are walked: all counted, those asked kept.
pub(crate) struct Walked {
    /// In order, and the first of them the walk is not past.
    asked: Vec<Range<u32>>,
    range: usize,
    count: u32,
    rows: Vec<(u32, Option<Content>)>,
    keys: Vec<(u32, u64)>,
    /// The keys whose rows are looked for, with where each was met; none in a walk for rows.
    sought: Option<HashMap<u64, Option<u32>>>,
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
    fn over(asked: Vec<Range<u32>>) -> Walked {
        Walked {
            asked,
            range: 0,
            count: 0,
            rows: Vec::new(),
            keys: Vec::new(),
            sought: None,
        }
    }

    /// Counts the next row, whose lasting key is that of `of`, another for each row of the list. Its
    /// content may be put after the rows that follow it are walked; one left without any is late.
    pub(crate) fn next(&mut self, of: impl Hash) -> Slot {
        let index = self.count;
        self.count = index.saturating_add(1);
        while (self.asked.get(self.range)).is_some_and(|range| range.end <= index) {
            self.range += 1;
        }
        let asked = (self.asked.get(self.range)).is_some_and(|range| range.contains(&index));
        let key = || {
            let mut hasher = DefaultHasher::new();
            of.hash(&mut hasher);
            hasher.finish()
        };
        if let Some(at) = self.sought.as_mut().and_then(|at| at.get_mut(&key())) {
            *at = Some(index);
        }
        let place = asked.then(|| {
            self.keys.push((index, key()));
            self.rows.push((index, None));
            self.rows.len() - 1
        });
        Slot { index, place }
    }

    /// How many rows follow before the next one asked; none where keys are looked for.
    pub(crate) fn idle(&mut self) -> usize {
        if self.sought.is_some() {
            return 0;
        }
        while (self.asked.get(self.range)).is_some_and(|range| range.end <= self.count) {
            self.range += 1;
        }
        let next = self.asked.get(self.range).map_or(u32::MAX, |r| r.start);
        next.saturating_sub(self.count) as usize
    }

    /// Counts `rows` rows of those [`Walked::idle`] tells of.
    pub(crate) fn pass(&mut self, rows: usize) {
        let rows = u32::try_from(rows).unwrap_or(u32::MAX);
        self.count = self.count.saturating_add(rows);
    }

    /// The content of the row at `slot`, where it was asked.
    pub(crate) fn put(&mut self, slot: Slot, row: Content) {
        if let Some((_, place)) = slot.place.and_then(|place| self.rows.get_mut(place)) {
            *place = Some(row);
        }
    }

    /// Whether every row `held` is where it was, as far as the rows walked tell.
    fn stands(&self, held: &RowsHeld) -> bool {
        held.keys.iter().all(|(index, key)| {
            let now = self.keys.binary_search_by_key(index, |(index, _)| *index);
            let now = now.ok().and_then(|at| self.keys.get(at));
            *index < self.count && now.is_none_or(|(_, now)| now == key)
        })
    }
}

pub(crate) fn twice<T: Eq + std::hash::Hash>(mut all: impl Iterator<Item = T>) -> bool {
    let mut seen = HashSet::new();
    !all.all(|one| seen.insert(one))
}

/// The row that keeps its place on the screen, by its former and its new index: `read`, else the nearest
/// after it that is there, else the nearest before it, of the `rows` that stood in one unbroken run with
/// it. The run round a focused row out of view is another.
pub(crate) fn kept(rows: &[(u32, Option<u32>)], read: u32) -> Option<(u32, u32)> {
    let at = rows.iter().position(|(was, _)| *was == read)?;
    let mut runs = rows.chunk_by(|a, b| a.0 + 1 == b.0);
    let mut from = 0;
    let run = runs.find(|run| {
        from += run.len();
        at < from
    })?;
    let there = |(was, now): &(u32, Option<u32>)| Some((*was, (*now)?));
    let (before, after) = run.split_at(at + run.len() - from);
    (after.iter().find_map(there)).or_else(|| before.iter().rev().find_map(there))
}

/// The ranges `held` had places for, moved with their rows: the view's by as much as the `kept` row, the
/// focused row's own by as much as that row, none where that row is gone. In order, within `count`, joined
/// where they meet.
pub(crate) fn moved_ranges(
    held: &RowsHeld,
    rows: &[(u32, Option<u32>)],
    kept: Option<(u32, u32)>,
    count: u32,
) -> Vec<Range<u32>> {
    let now = |was: u32| {
        rows.iter()
            .find(|(own, _)| *own == was)
            .map(|(_, now)| *now)
    };
    let has = |range: &Range<u32>, row: Option<u32>| row.is_some_and(|row| range.contains(&row));
    let by = |range: &Range<u32>, (was, now): (u32, u32)| {
        let to = |index: u32| {
            let index = i64::from(index) + i64::from(now) - i64::from(was);
            // Within a `u32` by the clamp.
            index.clamp(0, i64::from(count)) as u32
        };
        to(range.start)..to(range.end)
    };
    let mut ranges = Vec::new();
    for range in &held.ranges {
        let view = match held.read {
            Some(_) => has(range, held.read),
            None => held.ranges.len() == 1 || !has(range, held.focused),
        };
        let focused = held.focused.filter(|row| range.contains(row));
        if view {
            ranges.push(by(range, kept.unwrap_or((0, 0))));
        }
        // Its key may not be known yet: then it is where it was.
        if let Some(row) = focused
            && let Some(to) = now(row).unwrap_or(Some(row))
        {
            match view {
                // In view, and gone from there by itself: its own place, with its neighbors.
                true => ranges.push(to.saturating_sub(1)..to.saturating_add(2).min(count)),
                false => ranges.push(by(range, (row, to))),
            }
        }
        if !view && focused.is_none() {
            ranges.push(by(range, (0, 0)));
        }
    }
    ranges.retain(|range| !range.is_empty());
    ranges.sort_by_key(|range| range.start);
    ranges.dedup_by(|next, range| {
        let meet = next.start <= range.end;
        if meet {
            range.end = range.end.max(next.end);
        }
        meet
    });
    ranges
}
