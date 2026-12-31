//! A long list of a panel, an extension's in a drawer, Objects or Layers:
//! one widget as high as all its rows, with places for the rows in view alone, one more on
//! each side, and the row with the focus with its neighbors. The [`Scroll`](super::scroll::Scroll) it
//! stands in tells it of every scroll and layout ([`Rows::told`]); it tells the frame which places it has
//! ([`RowsNear`]), and the frame brings the rows into them ([`Rows::fill`]).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use ifpdf_view_commands::{Content, PanelRows, RowsHeld, RowsNear};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, PaintCtx, PropertiesRef, RegisterCtx,
    Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::theme::DEFAULT_GAP;
use tracing::{Span, trace_span};

use super::ink_row::InkRow;

/// How much of a row may be out of view for it to count as whole there: the tops stand on whole
/// pixels, the scroll does not.
const PART: f64 = 0.5;

/// What a place's row was made from: its content, none where it was late, whether it is the list's stop
/// of Tab, which no late one is, and whether the arrows go on from a late one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Made {
    pub row: Option<Content>,
    pub stop: bool,
    pub steps: bool,
}

/// The ranges the frame is told, and as of then the rows Tab may come to ([`Rows::in_view`]).
type Told = (Vec<Range<u32>>, Option<Range<u32>>);

pub(crate) struct Rows {
    panel: String,
    id: String,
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
pub(crate) fn step(shown: &PanelRows) -> f64 {
    shown.height + gap(shown.apart)
}

impl Rows {
    pub(crate) fn new(shown: &PanelRows, name: String) -> Rows {
        Rows {
            panel: shown.panel.clone(),
            id: shown.id.clone(),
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

    /// Whose list it is, as [`PanelRows::list`].
    pub(crate) fn list(&self) -> (&str, &str) {
        (&self.panel, &self.id)
    }

    /// Brings the same list to its number of rows, their height and whether they stand apart.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, count: u32, (height, apart): (f64, bool)) {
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
    pub(crate) fn follow(
        this: &mut WidgetMut<'_, Self>,
        shown: &PanelRows,
        now: impl Fn(u32) -> Option<u32>,
    ) {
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
                    && let Some(mut row) = own.ctx.get_mut(row).try_downcast::<InkRow>()
                {
                    InkRow::set_stand(&mut row, now);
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
    pub(crate) fn forget(this: &mut WidgetMut<'_, Self>) {
        this.widget.keys.clear();
    }

    /// The key of the row in the place `index`, where it is known.
    pub(crate) fn key(&self, index: u32) -> Option<u64> {
        self.keys.get(&index).copied()
    }

    /// Learns the keys of the rows in these places, or that they have none.
    pub(crate) fn learn(this: &mut WidgetMut<'_, Self>, keys: Vec<(u32, Option<u64>)>) {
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
    pub(crate) fn held(
        &self,
        pointed: Option<f64>,
        focused: Option<u32>,
        first: bool,
    ) -> Option<RowsHeld> {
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
        Some(RowsHeld {
            panel: self.panel.clone(),
            id: self.id.clone(),
            ranges: ranges.clone(),
            keys: self.keys.iter().map(|(at, key)| (*at, *key)).collect(),
            read,
            focused,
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
    pub(crate) fn told(this: &mut WidgetMut<'_, Self>, view: Rect, _offset: f64) {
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
            let (panel, id) = (w.panel.clone(), w.id.clone());
            this.ctx
                .submit_action::<RowsNear>(RowsNear { panel, id, ranges });
        }
    }

    /// The rows in view, cut ones too; of a list that is out of view the row next to it, so that Tab
    /// comes to the list there too.
    pub(crate) fn in_view(&self) -> Option<Range<u32>> {
        let (top, view) = self.stood?;
        let seen = self.rows_in(-top, -top + view);
        Some(if seen.is_empty() {
            self.beside(&seen)
        } else {
            seen
        })
    }

    /// The rows made as the list's stop of Tab.
    #[cfg(test)]
    pub(crate) fn stops(&self) -> Vec<u32> {
        let stop = |(_, made): &(_, Option<Made>)| made.as_ref().is_some_and(|made| made.stop);
        let stops = self.places.iter().filter(|(_, place)| stop(place));
        stops.map(|(index, _)| *index).collect()
    }

    /// Whether there is a place for the row `index`.
    pub(crate) fn has(&self, index: u32) -> bool {
        self.places.contains_key(&index)
    }

    /// Whether the place of the row `index` is there and has not the row `now` in it.
    pub(crate) fn lacks(&self, index: u32, now: (Option<&Content>, bool, bool)) -> bool {
        let same = |made: &Made| (made.row.as_ref(), made.stop, made.steps) == now;
        (self.places.get(&index)).is_some_and(|(_, was)| !was.as_ref().is_some_and(same))
    }

    /// Whether the row in the place `index` differs from the row `now` in the index of its parent alone:
    /// it needs no new widget.
    pub(crate) fn reparents(&self, index: u32, now: (&Content, bool, bool)) -> bool {
        let made = (self.places.get(&index)).and_then(|(_, made)| made.as_ref());
        made.is_some_and(|made| {
            let row = made.row.as_ref();
            (made.stop, made.steps) == (now.1, now.2)
                && row.is_some_and(|row| but_parent(row, now.0))
        })
    }

    /// Notes that the row in the place `index` is made from `row` now.
    pub(crate) fn reparent(this: &mut WidgetMut<'_, Self>, index: u32, row: Content) {
        if let Some((_, Some(made))) = this.widget.places.get_mut(&index) {
            made.row = Some(row);
        }
    }

    /// Whether the place of the row `index` is there and has had no row yet.
    pub(crate) fn blank(&self, index: u32) -> bool {
        (self.places.get(&index)).is_some_and(|(_, was)| was.is_none())
    }

    /// Has a list just made keep a place for the row `index`, which had the focus in the one before
    /// it, until the frame has given the focus back ([`Rows::settled`]).
    pub(crate) fn keep(this: &mut WidgetMut<'_, Self>, index: u32) {
        this.widget.refilled = Some(index);
    }

    /// Puts `row`, made from `made`, into the place of the row `index`.
    pub(crate) fn fill(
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
    pub(crate) fn settled(this: &mut WidgetMut<'_, Self>) {
        if this.widget.refilled.take().is_some() {
            this.ctx.request_layout();
        }
    }

    /// How far its scroll is to go so that the row asked for, or the last one, stands in the middle of
    /// the view, none where it is whole in view; or its top at the top of the view. None of no rows.
    pub(crate) fn brings(&self, row: u32, top: bool) -> Option<f64> {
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
        let row = |(_, made): &(_, Option<Made>)| {
            let row = made.as_ref().and_then(|made| made.row.as_ref());
            matches!(row, Some(Content::Row { tree: Some(_), .. }))
        };
        self.places.values().any(row)
    }
}

/// Whether two rows of a tree differ in the index of the parent alone.
pub(crate) fn but_parent(one: &Content, two: &Content) -> bool {
    let parent = |row: &Content| match row {
        Content::Row { tree, .. } => tree.map(|tree| tree.parent),
        _ => None,
    };
    let Some(two_parent) = parent(two).filter(|_| parent(one) != parent(two)) else {
        return false;
    };
    let mut one = one.clone();
    if let Content::Row {
        tree: Some(tree), ..
    } = &mut one
    {
        tree.parent = two_parent;
    }
    one == *two
}

impl Widget for Rows {
    type Action = RowsNear;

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

#[cfg(test)]
mod tests {
    use ifpdf_view_commands::{Invocation, Text, Texts, TreeItem};
    use masonry::accesskit::{Action, ActionRequest, TreeId};
    use masonry::core::keyboard::{Key, NamedKey};
    use masonry::core::{PointerButton, TextEvent, WidgetTag};
    use masonry::kurbo::Vec2;
    use masonry_testing::{TestHarness, TestHarnessParams, assert_render_snapshot};

    use super::super::icon::Pressed;
    use super::super::scroll::{Scroll, Told};
    use super::*;
    use crate::content::{Bound, long_row};
    use crate::testing::default_property_set;

    const BOX: WidgetTag<Scroll<Rows>> = WidgetTag::named("scroll");
    const ROWS: WidgetTag<Rows> = WidgetTag::named("rows");
    /// The view, logical pixels.
    const VIEW: (u32, u32) = (240, 400);
    const COUNT: u32 = 500_000;
    const HIGH: f64 = 24.0;

    type List = TestHarness<Scroll<Rows>>;

    /// The rows of a tree, three levels in turn, or of a plain list; one selected, one late.
    struct Shown {
        tree: bool,
        selected: Option<u32>,
        late: Option<u32>,
    }

    impl Shown {
        fn row(&self, index: u32) -> Made {
            let run = || Invocation::bare("list.act");
            let depth = index % 3;
            let fold = Content::Fold {
                depth,
                folded: (depth < 2).then_some(false),
                run: (depth < 2).then(run),
                label: Text::Plain("Parts".to_string()),
            };
            let label = Content::Label(Text::Plain(format!("Row {}", index + 1)));
            let row = Content::Row {
                items: if self.tree {
                    vec![fold, label]
                } else {
                    vec![label]
                },
                selected: self.selected == Some(index),
                dimmed: false,
                tooltip: None,
                run: Some(run()),
                context: None,
                tree: self.tree.then_some(TreeItem {
                    level: depth + 1,
                    expanded: (depth < 2).then_some(true),
                    parent: None,
                }),
                hover: None,
                stop: None,
            };
            let row = (self.late != Some(index)).then_some(row);
            let steps = row.is_none();
            Made {
                row,
                // Each of a plain list's, for the walk by Tab to go on from any.
                stop: !self.tree,
                steps,
            }
        }

        /// Brings the rows into the empty places, as the frame does.
        fn fill(&self, harness: &mut List) {
            let texts = Texts::new();
            for index in places(harness) {
                let made = self.row(index);
                let now = (made.row.as_ref(), made.stop, made.steps);
                if harness.get_widget(ROWS).inner().lacks(index, now) {
                    let row = long_row(&texts, index, &made, &mut Vec::<(WidgetId, Bound)>::new());
                    harness.edit_widget(ROWS, |mut rows| Rows::fill(&mut rows, index, row, made));
                }
            }
        }
    }

    /// The list in a scroll that tells it, as the drawer's does, its rows in their places.
    fn scrolled(shown: &Shown, count: u32, height: f64) -> List {
        let list = PanelRows {
            keys: Vec::new(),
            moved: None,
            panel: "a.list".to_string(),
            id: "all".to_string(),
            count,
            height,
            apart: false,
            show: None,
            rows: Vec::new(),
        };
        let rows = NewWidget::new(Rows::new(&list, String::new())).with_tag(ROWS);
        let id = rows.id();
        let mut params = TestHarnessParams::default();
        params.window_size = VIEW.into();
        let root = NewWidget::new(Scroll::new(rows)).with_tag(BOX);
        let mut harness = TestHarness::create_with(default_property_set(), root, params);
        let told: Told =
            |mut rows, view, offset| Rows::told(&mut rows.downcast::<Rows>(), view, offset);
        harness.edit_widget(BOX, |mut scroll| {
            Scroll::tell(&mut scroll, Some((id, told)));
        });
        shown.fill(&mut harness);
        harness
    }

    fn places(harness: &List) -> Vec<u32> {
        (harness.get_widget(ROWS).inner().places.keys().copied()).collect()
    }

    /// The row in the place `index`.
    fn row(harness: &List, index: u32) -> WidgetId {
        let rows = harness.get_widget(ROWS);
        let place = rows.inner().places[&index].0.id();
        harness.get_widget_with_id(place).children()[0].id()
    }

    /// The upper and the lower edge of a widget in the view.
    fn edges(harness: &List, widget: WidgetId) -> (f64, f64) {
        let widget = harness.get_widget_with_id(widget);
        let box_ = widget.ctx().border_box();
        let rect = widget.ctx().window_transform().transform_rect_bbox(box_);
        (rect.y0, rect.y1)
    }

    fn to(harness: &mut List, y: f64) {
        harness.edit_widget(BOX, |mut scroll| Scroll::to(&mut scroll, y));
    }

    fn wheel(harness: &mut List, y: f64) {
        harness.mouse_wheel(Vec2::new(0.0, y));
    }

    /// of 500,000 rows those in view have places, and one on each side; the last one
    /// ends where the list does.
    #[test]
    fn places_for_the_rows_in_view() {
        let shown = Shown {
            tree: false,
            selected: None,
            late: None,
        };
        let mut harness = scrolled(&shown, COUNT, HIGH);
        let list = f64::from(COUNT) * HIGH;
        let view = f64::from(VIEW.1);
        for y in [0.0, list / 2.0 + 7.0, list] {
            to(&mut harness, y);
            shown.fill(&mut harness);
            let made = places(&harness);
            let (first, last) = (made[0], made[made.len() - 1]);
            assert_eq!(made, (first..=last).collect::<Vec<_>>(), "at {y}");
            let sees = |index: &u32| {
                let (top, bottom) = edges(&harness, row(&harness, *index));
                bottom > 0.0 && top < view
            };
            let seen: Vec<u32> = made.iter().copied().filter(sees).collect();
            let (from, to) = (seen[0], seen[seen.len() - 1]);
            let beside = from.saturating_sub(1)..=(to + 1).min(COUNT - 1);
            assert_eq!(first..=last, beside, "at {y}");
            assert!(edges(&harness, row(&harness, from)).0 <= 0.0, "at {y}");
            assert!(edges(&harness, row(&harness, to)).1 >= view, "at {y}");
        }
        let end = edges(&harness, row(&harness, COUNT - 1)).1;
        assert_eq!(end, view, "the last row ends with the list");
    }

    /// 2: the focused row and its neighbors stay in a list scrolled to its end, and Tab goes on.
    #[test]
    fn the_focus_outlives_a_scroll() {
        let shown = Shown {
            tree: false,
            selected: None,
            late: None,
        };
        let mut harness = scrolled(&shown, COUNT, HIGH);
        let focused = row(&harness, 3);
        // The scroll itself, then the rows from the first.
        while harness.focused_widget_id() != Some(focused) {
            harness.press_tab_key(false);
        }
        let end = Key::Named(NamedKey::End);
        harness.process_text_event(TextEvent::key_down(end));
        shown.fill(&mut harness);
        let made = places(&harness);
        assert_eq!(made[..3], [2, 3, 4]);
        assert!(made[3] > COUNT - 30 && made.contains(&(COUNT - 1)));
        assert_eq!(harness.focused_widget_id(), Some(focused));
        harness.press_tab_key(false);
        assert_eq!(harness.focused_widget_id(), Some(row(&harness, 4)));
    }

    /// 3: a screen reader brings the row under the view into it, and the next places are made; the
    /// nodes tell the size of the set and the place in it, and a late one that it is busy.
    #[test]
    fn a_screen_reader_goes_on_down_the_list() {
        let shown = Shown {
            tree: true,
            selected: None,
            late: Some(5),
        };
        let mut harness = scrolled(&shown, COUNT, HIGH);
        let made = places(&harness);
        let last = made[made.len() - 1];
        let under = row(&harness, last);
        assert!(edges(&harness, under).0 >= f64::from(VIEW.1), "under it");
        harness.process_access_event(ActionRequest {
            action: Action::ScrollIntoView,
            target_tree: TreeId::ROOT,
            target_node: under.into(),
            data: None,
        });
        shown.fill(&mut harness);
        assert!(places(&harness).contains(&(last + 1)));

        harness.redraw();
        let ids = [5, 6].map(|index| row(&harness, index));
        let list = harness.get_widget(ROWS).id();
        let tree = harness.access_tree().state();
        let node = |id: WidgetId| {
            let node = tree.node_by_tree_local_id(id.into(), TreeId::ROOT);
            node.expect("its node")
        };
        assert_eq!(node(list).role(), Role::Tree);
        assert_eq!(node(list).size_of_set(), Some(COUNT as usize));
        let told = ids.map(|id| (node(id).position_in_set(), node(id).is_busy()));
        assert_eq!(told, [(Some(5), true), (Some(6), false)]);
    }

    /// 4: a button pressed in a row acts at its release, though the row was far out of view meanwhile.
    #[test]
    fn a_press_outlives_a_scroll() {
        let shown = Shown {
            tree: true,
            selected: None,
            late: None,
        };
        let mut harness = scrolled(&shown, COUNT, HIGH);
        let (top, bottom) = edges(&harness, row(&harness, 3));
        // The triangle of a row at the first level.
        harness.mouse_move((8.0, (top + bottom) / 2.0));
        harness.mouse_button_press(Some(PointerButton::Primary));
        for by in [-100.0 * HIGH, 100.0 * HIGH] {
            wheel(&mut harness, by);
            shown.fill(&mut harness);
        }
        harness.mouse_button_release(Some(PointerButton::Primary));
        let mut acts = std::iter::from_fn(|| harness.pop_action_erased());
        assert!(acts.any(|(act, _)| act.downcast::<Pressed>().is_ok()));
    }

    /// rows 32 high at three levels, one selected, one late, the bar in the middle.
    #[test]
    fn rows_late_and_tall() {
        let (count, height) = (101, 32.0);
        let shown = Shown {
            tree: true,
            selected: Some(48),
            late: Some(50),
        };
        let mut harness = scrolled(&shown, count, height);
        to(
            &mut harness,
            (f64::from(count) * height - f64::from(VIEW.1)) / 2.0,
        );
        shown.fill(&mut harness);
        assert_render_snapshot!(harness, "rows_late_and_tall");
    }

    /// scrolled up, its new places blank yet, the row being read is the first whole
    /// in view whose key is known, else the first in view with one. the rows held keep their
    /// widgets at their new indexes, and the scroll goes with them.
    #[test]
    fn the_row_being_read_has_a_key() {
        let shown = Shown {
            tree: false,
            selected: None,
            late: None,
        };
        let learned = |scrolled_to: f64| {
            let mut harness = scrolled(&shown, COUNT, HIGH);
            to(&mut harness, scrolled_to);
            shown.fill(&mut harness);
            let made = places(&harness);
            let keys = made.iter().map(|at| (*at, Some(u64::from(*at) + 7)));
            let keys = keys.collect();
            harness.edit_widget(ROWS, |mut rows| Rows::learn(&mut rows, keys));
            (harness, made[0])
        };
        let read = |harness: &List| {
            let held = harness.get_widget(ROWS).inner().held(None, None, true);
            held.expect("a list with keys").read
        };
        let middle = 1_000.0 * HIGH;
        let (mut harness, first) = learned(middle);
        for (above, what) in [(5.0 * HIGH, "whole"), (f64::from(VIEW.1) - 10.0, "cut")] {
            to(&mut harness, f64::from(first) * HIGH - above);
            assert!(places(&harness)[0] < first, "{what}: blank ones above it");
            assert_eq!(read(&harness), Some(first), "{what}");
        }

        let (mut harness, first) = learned(middle + 7.0);
        let stood = |harness: &List, index| {
            let row = row(harness, index);
            (row, edges(harness, row))
        };
        let before = stood(&harness, first + 3);
        let list = PanelRows {
            panel: "a.list".to_string(),
            id: "all".to_string(),
            count: COUNT + 40,
            height: HIGH,
            apart: false,
            show: None,
            rows: Vec::new(),
            keys: Vec::new(),
            moved: None,
        };
        harness.edit_widget(BOX, |mut scroll| Scroll::moves(&mut scroll, 40.0 * HIGH));
        harness.edit_widget(ROWS, |mut rows| {
            Rows::follow(&mut rows, &list, |was| Some(was + 40));
        });
        assert_eq!(stood(&harness, first + 43), before);
        harness.redraw();
        let tree = harness.access_tree().state();
        let node = tree.node_by_tree_local_id(before.0.into(), TreeId::ROOT);
        let node = node.expect("its node");
        assert_eq!(node.position_in_set(), Some(first as usize + 43));
    }
}
