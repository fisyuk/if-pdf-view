//! A long list of a panel, an extension's in a drawer, Objects or Layers:
//! one widget as high as all its rows, with places for the rows in view alone, one more on
//! each side, and the row with the focus with its neighbors. The [`Scroll`](super::scroll::Scroll) it
//! stands in tells it of every scroll and layout ([`Rows::told`]); it tells the frame which places it has
//! ([`Near`]), and the frame brings the rows into them ([`Rows::fill`]).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::given::Given;
use crate::look::size::DEFAULT_GAP;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, PaintCtx, PropertiesRef, RegisterCtx,
    Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use tracing::{Span, trace_span};

use super::list_row::ListRow;

/// How much of a row may be out of view for it to count as whole there: the tops stand on whole
/// pixels, the scroll does not.
const PART: f64 = 0.5;

/// What a place's row was made from: its content, none where it was late, whether that is a row of a
/// tree, whether it is the list's stop of Tab, which no late one is, and whether the arrows go on from a
/// late one.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub row: Option<Given>,
    pub tree: bool,
    pub stop: bool,
    pub steps: bool,
}

/// The ranges the frame is told, and as of then the rows Tab may come to ([`Rows::in_view`]).
type Told = (Vec<Range<u32>>, Option<Range<u32>>);

/// A long list as it is now: whose it is, the panel and the list's own name, its number of rows, their
/// height in logical pixels, and whether they stand as far apart as the items of a drawer's list or back
/// to back.
#[derive(Clone, Debug, PartialEq)]
pub struct Long {
    pub of: (String, String),
    pub count: u32,
    pub height: f64,
    pub apart: bool,
}

/// The rows a list has places for, by ranges in order, apart from each other: its action.
#[derive(Clone, Debug, PartialEq)]
pub struct Near {
    pub of: (String, String),
    pub ranges: Vec<Range<u32>>,
}

/// What a list with keys holds as a refresh begins ([`Rows::held`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    /// As the list told them last: the program may refresh before that is taken.
    pub ranges: Vec<Range<u32>>,
    /// The places it has whose key is known, in order.
    pub keys: Vec<(u32, u64)>,
    /// The row being read.
    pub read: Option<u32>,
}

pub struct Rows {
    of: (String, String),
    count: u32,
    height: f64,
    /// Between two rows.
    gap: f64,
    places: BTreeMap<u32, (WidgetPod<Place>, Option<Made>)>,
    /// The lasting key of the row in each place that is known: it goes with the place, or as
    /// another row comes into it.
    keys: BTreeMap<u32, u64>,
    /// The list gives keys.
    keyed: bool,
    /// What the frame was told last.
    told: Option<Told>,
    /// The list's top in the view and the view's height, as of the last telling.
    stood: Option<(f64, f64)>,
    /// The place whose row had the focus as it was made anew: kept like the focused one until the
    /// frame has given the focus back ([`Rows::settled`]).
    refilled: Option<u32>,
    /// What it is called for a screen reader.
    name: String,
}

/// Between two rows of a list, `apart` or back to back.
fn gap(apart: bool) -> f64 {
    if apart { DEFAULT_GAP.get() } else { 0.0 }
}

/// From the top of a row of the list `shown` to that of the next.
pub fn step(shown: &Long) -> f64 {
    shown.height + gap(shown.apart)
}

impl Rows {
    pub fn new(shown: &Long, name: String) -> Rows {
        Rows {
            of: shown.of.clone(),
            count: shown.count,
            height: shown.height,
            gap: gap(shown.apart),
            places: BTreeMap::new(),
            keys: BTreeMap::new(),
            keyed: false,
            told: None,
            stood: None,
            refilled: None,
            name,
        }
    }

    /// Whose list it is: the panel and the list's own name.
    pub fn list(&self) -> (&str, &str) {
        (&self.of.0, &self.of.1)
    }

    /// Brings the same list to its number of rows, their height and whether they stand apart.
    pub fn set(this: &mut WidgetMut<'_, Self>, count: u32, (height, apart): (f64, bool)) {
        let w = &mut *this.widget;
        if (w.count, w.height, w.gap) == (count, height, gap(apart)) {
            return;
        }
        (w.count, w.height, w.gap) = (count, height, gap(apart));
        w.keys.split_off(&count);
        for (_, (place, _)) in w.places.split_off(&count) {
            this.ctx.remove_child(place);
        }
        this.ctx.children_changed();
        this.ctx.request_layout();
    }

    /// Takes the rows held to where they are `now`, by their former index, in the list as `shown` has it:
    /// each keeps its widget, and one that is gone or not known goes.
    pub fn follow(this: &mut WidgetMut<'_, Self>, shown: &Long, now: impl Fn(u32) -> Option<u32>) {
        let w = &mut *this.widget;
        (w.count, w.height, w.gap) = (shown.count, shown.height, gap(shown.apart));
        for (index, (mut place, made)) in std::mem::take(&mut w.places) {
            let Some(now) = now(index) else {
                this.ctx.remove_child(place);
                continue;
            };
            {
                let mut own = this.ctx.get_mut(&mut place);
                let own = &mut own;
                if let Some(row) = &mut own.widget.row
                    && let Some(mut row) = own.ctx.get_mut(row).try_downcast::<ListRow>()
                {
                    ListRow::set_stand(&mut row, now);
                }
            }
            w.places.insert(now, (place, made));
        }
        let keys = std::mem::take(&mut w.keys).into_iter();
        w.keys = keys.filter_map(|(at, key)| Some((now(at)?, key))).collect();
        w.refilled = w.refilled.and_then(now);
        this.ctx.children_changed();
        this.ctx.request_layout();
        this.ctx.request_accessibility_update();
    }

    /// Forgets the keys: the list is of another document now.
    pub fn forget(this: &mut WidgetMut<'_, Self>) {
        this.widget.keys.clear();
    }

    /// The key of the row in the place `index`, where it is known.
    pub fn key(&self, index: u32) -> Option<u64> {
        self.keys.get(&index).copied()
    }

    /// Learns the keys of the rows in these places, or that they have none.
    pub fn learn(this: &mut WidgetMut<'_, Self>, keys: Vec<(u32, Option<u64>)>) {
        for (index, key) in keys {
            this.widget.keyed |= key.is_some();
            match key.filter(|_| this.widget.has(index)) {
                Some(key) => this.widget.keys.insert(index, key),
                None => this.widget.keys.remove(&index),
            };
        }
    }

    /// What the list holds as a refresh begins, none of one without keys. The row being read
    /// is the one at `pointed`, from the top of the list; else the one `focused`, if it is whole in view;
    /// else, where `first`, the first whole in view, or the first: of those whose key is known.
    pub fn held(&self, pointed: Option<f64>, focused: Option<u32>, first: bool) -> Option<Held> {
        let (ranges, _) = self.told.as_ref().filter(|_| self.keyed)?;
        let known = |index: &u32| self.keys.contains_key(index);
        let whole = |index: &u32| {
            let own = self.stands(*index);
            own.is_some_and(|(from, to, view)| from >= -PART && to <= view + PART)
        };
        let under = pointed.and_then(|y| {
            let row = self.rows_in(y, y).start;
            let from = f64::from(row) * self.step();
            // None between two of them.
            (row < self.count && from <= y && y < from + self.height).then_some(row)
        });
        let seen = || self.in_view().filter(|_| first).into_iter().flatten();
        let read = (under.filter(known))
            .or_else(|| focused.filter(|row| known(row) && whole(row)))
            .or_else(|| seen().find(|row| known(row) && whole(row)))
            .or_else(|| seen().find(known));
        Some(Held {
            ranges: ranges.clone(),
            keys: self.keys.iter().map(|(at, key)| (*at, *key)).collect(),
            read,
        })
    }

    /// From the top of a row to that of the next.
    fn step(&self) -> f64 {
        self.height + self.gap
    }

    /// The upper and the lower edge of the row `index` in the view, and the view's height.
    fn stands(&self, index: u32) -> Option<(f64, f64, f64)> {
        let (top, view) = self.stood?;
        let from = top + f64::from(index) * self.step();
        Some((from, from + self.height, view))
    }

    /// The rows from the `from`th pixel of the list to the `to`th, those it cuts too.
    fn rows_in(&self, from: f64, to: f64) -> Range<u32> {
        let count = f64::from(self.count);
        let first = ((from + self.gap) / self.step()).floor().clamp(0.0, count);
        let last = (to / self.step()).ceil().clamp(first, count);
        // Whole numbers within a `u32` by the clamps.
        first as u32..last as u32
    }

    /// `rows` with one more on each side.
    fn beside(&self, rows: &Range<u32>) -> Range<u32> {
        rows.start.saturating_sub(1)..rows.end.saturating_add(1).min(self.count)
    }

    /// Told by the scroll of its `view` in the window, after a scroll and after a layout: makes empty
    /// places for the rows in view and one more on each side, drops the others but the focused one
    /// with its neighbors and a pressed one, and tells the frame the ranges where they changed.
    pub fn told(this: &mut WidgetMut<'_, Self>, view: Rect, _offset: f64) {
        let top = (this.ctx.window_transform() * Point::ZERO).y - view.y0;
        let w = &mut *this.widget;
        w.stood = Some((top, view.height()));
        let seen = w.beside(&w.rows_in(-top, -top + view.height()));
        let mut focused = w.refilled;
        let mut pressed = Vec::new();
        for (index, (place, _)) in &mut w.places {
            let place = this.ctx.get_mut(place);
            if place.ctx.has_focus_target() {
                focused = Some(*index);
            }
            // A control in the row captures the press, not the place.
            if place.ctx.has_active() {
                pressed.push(*index);
            }
        }
        // The focused one's beside it, so that Tab goes on from there; one range where they meet.
        let near = focused.map(|index| w.beside(&(index..index + 1)));
        let ranges = match near {
            Some(near) if near.start <= seen.end && seen.start <= near.end => {
                let both = seen.start.min(near.start)..seen.end.max(near.end);
                vec![both]
            }
            Some(near) if near.start < seen.start => vec![near, seen],
            Some(near) => vec![seen, near],
            None => vec![seen],
        };
        let wanted: BTreeSet<u32> = (ranges.iter().cloned().flatten()).chain(pressed).collect();
        let gone: Vec<u32> = (w.places.keys().copied())
            .filter(|index| !wanted.contains(index))
            .collect();
        let made: Vec<u32> = (wanted.into_iter())
            .filter(|index| !w.places.contains_key(index))
            .collect();
        if !gone.is_empty() || !made.is_empty() {
            for index in gone {
                w.keys.remove(&index);
                if let Some((place, _)) = w.places.remove(&index) {
                    this.ctx.remove_child(place);
                }
            }
            for index in made {
                let place = NewWidget::new(Place { row: None }).to_pod();
                w.places.insert(index, (place, None));
            }
            this.ctx.children_changed();
            this.ctx.request_layout();
        }
        // At an end of the list, and beside the focused row, the rows in view change with the ranges
        // staying: the frame is told then too, for the stop of Tab goes with them.
        let now = (ranges, w.in_view());
        if w.told.as_ref() != Some(&now) {
            let ranges = now.0.clone();
            w.told = Some(now);
            let of = w.of.clone();
            this.ctx.submit_action::<Near>(Near { of, ranges });
        }
    }

    /// The rows in view, cut ones too; of a list that is out of view the row next to it, so that Tab
    /// comes to the list there too.
    pub fn in_view(&self) -> Option<Range<u32>> {
        let (top, view) = self.stood?;
        let seen = self.rows_in(-top, -top + view);
        Some(if seen.is_empty() {
            self.beside(&seen)
        } else {
            seen
        })
    }

    /// The rows made as the list's stop of Tab.
    #[cfg(any(test, feature = "testing"))]
    pub fn stops(&self) -> Vec<u32> {
        let stop = |(_, made): &(_, Option<Made>)| made.as_ref().is_some_and(|made| made.stop);
        let stops = self.places.iter().filter(|(_, place)| stop(place));
        stops.map(|(index, _)| *index).collect()
    }

    /// The places there are, with their widgets.
    #[cfg(any(test, feature = "testing"))]
    pub fn places(&self) -> Vec<(u32, WidgetId)> {
        let places = self.places.iter();
        places.map(|(at, (place, _))| (*at, place.id())).collect()
    }

    /// Whether there is a place for the row `index`.
    pub fn has(&self, index: u32) -> bool {
        self.places.contains_key(&index)
    }

    /// What the row in the place `index` was made from; none where there is no such place, and of one
    /// that has had no row yet.
    pub fn made(&self, index: u32) -> Option<&Made> {
        self.places.get(&index)?.1.as_ref()
    }

    /// Notes that the row in the place `index` is made from `row` now.
    pub fn reparent(this: &mut WidgetMut<'_, Self>, index: u32, row: Given) {
        if let Some((_, Some(made))) = this.widget.places.get_mut(&index) {
            made.row = Some(row);
        }
    }

    /// Whether the place of the row `index` is there and has had no row yet.
    pub fn blank(&self, index: u32) -> bool {
        (self.places.get(&index)).is_some_and(|(_, was)| was.is_none())
    }

    /// Has a list just made keep a place for the row `index`, which had the focus in the one before
    /// it, until the frame has given the focus back ([`Rows::settled`]).
    pub fn keep(this: &mut WidgetMut<'_, Self>, index: u32) {
        this.widget.refilled = Some(index);
    }

    /// Puts `row`, made from `made`, into the place of the row `index`.
    pub fn fill(
        this: &mut WidgetMut<'_, Self>,
        index: u32,
        row: NewWidget<dyn Widget>,
        made: Made,
    ) {
        let Some((place, was)) = this.widget.places.get_mut(&index) else {
            return;
        };
        *was = Some(made);
        let mut place = this.ctx.get_mut(place);
        if place.ctx.has_focus_target() {
            this.widget.refilled = Some(index);
        }
        if let Some(old) = place.widget.row.replace(row.to_pod()) {
            place.ctx.remove_child(old);
        }
        place.ctx.children_changed();
        place.ctx.request_layout();
        drop(place);
        // Its role is that of its rows.
        this.ctx.request_accessibility_update();
    }

    /// The frame has given the focus back, or to none.
    pub fn settled(this: &mut WidgetMut<'_, Self>) {
        if this.widget.refilled.take().is_some() {
            this.ctx.request_layout();
        }
    }

    /// How far its scroll is to go so that the row asked for, or the last one, stands in the middle of
    /// the view, none where it is whole in view; or its top at the top of the view. None of no rows.
    pub fn brings(&self, row: u32, top: bool) -> Option<f64> {
        let row = row.min(self.count.checked_sub(1)?);
        let (from, to, view) = self.stands(row)?;
        if top {
            return Some(from);
        }
        let whole = from >= -PART && to <= view + PART;
        (!whole).then_some((from + to - view) / 2.0)
    }

    /// Whether a row in it is a tree's.
    fn tree(&self) -> bool {
        let row = |(_, made): &(_, Option<Made>)| made.as_ref().is_some_and(|made| made.tree);
        self.places.values().any(row)
    }
}

impl Widget for Rows {
    type Action = Near;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for (place, _) in self.places.values_mut() {
            ctx.register_child(place);
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => 0.0.px(),
            (Axis::Vertical, _) => (f64::from(self.count) * self.step() - self.gap)
                .max(0.0)
                .px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let step = self.step();
        for (index, (place, _)) in &mut self.places {
            ctx.run_layout(place, Size::new(size.width, self.height));
            ctx.place_child(place, Point::new(0.0, f64::from(*index) * step));
        }
    }

    /// Nothing: a mark so far down as a long list goes would lose its place in the painter's `f32`.
    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        if self.tree() { Role::Tree } else { Role::List }
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        node.set_label(self.name.clone());
        node.set_size_of_set(self.count as usize);
    }

    fn children_ids(&self) -> ChildrenIds {
        self.places.values().map(|(place, _)| place.id()).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Rows", id = id.trace())
    }
}

/// The place of a row, as high as the list's rows are: a row fills it, its items in the middle, and
/// one that is higher is cut at its end. Empty until the frame brings a row.
struct Place {
    row: Option<WidgetPod<dyn Widget>>,
}

impl Widget for Place {
    type Action = masonry::core::NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        if let Some(row) = &mut self.row {
            ctx.register_child(row);
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        // The list lays it out by its own height.
        match len_req {
            LenReq::FitContent(space) => space,
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        if let Some(row) = &mut self.row {
            let (auto, none) = (LenDef::MaxContent, LayoutSize::NONE);
            let width = Some(size.width.px());
            let own = ctx.compute_length(row, auto, none, Axis::Vertical, width);
            ctx.run_layout(row, Size::new(size.width, own.get().max(size.height)));
            ctx.place_child(row, Point::ORIGIN);
        }
        ctx.set_clip_path(size.to_rect());
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        self.row.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Place", id = id.trace())
    }
}
