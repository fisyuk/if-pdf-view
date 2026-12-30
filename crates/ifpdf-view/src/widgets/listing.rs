//! The column around a panel's rows: what the toolkit's `Flex` does for it, items
//! one under another with one gap, and besides a node for a screen reader around each run of
//! neighboring rows of one kind, a list or a tree. A list item must stand in a list and a tree item in a
//! tree, and a list needs one item at least (https://www.w3.org/TR/wai-aria-1.2/#mustContain); a panel
//! may mix both kinds. A text does not end a run: it stands in it at its place.
//!
//! A run is a widget of its own ([`Run`]), for the toolkit takes an action asked of a node with no widget
//! for an error. It is a child of the column after its items, laid over its rows, and its node takes
//! their nodes from the column's.

use std::ops::Range;

use masonry::accesskit::{Action, Node, NodeId, Role};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction,
    PaintCtx, PropertiesMut, PropertiesRef, RegisterCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use tracing::{Span, trace_span};

use super::ink_row::InkRow;

/// What an item is to the column: who builds it says it, for a wrapper around it hides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A flat row, the [`InkRow`] of this id.
    Row(WidgetId),
    /// A row of a tree.
    Branch,
    /// A text, which belongs to the rows around it.
    Text,
    /// Anything else: a heading, a control, a list of its own.
    Other,
}

/// An item of the column.
pub(crate) struct Item {
    pub widget: NewWidget<dyn Widget>,
    pub kind: Kind,
}

/// How the column lays its items out: across its whole width or each at its own, and the gap between.
#[derive(Clone, Copy)]
pub(crate) struct Lay {
    pub stretch: bool,
    pub gap: Length,
}

pub(crate) struct Listing {
    items: Vec<(WidgetPod<dyn Widget>, Kind)>,
    runs: Vec<Placed>,
    lay: Lay,
    /// The least top of each item, 0 of one without: the place of the lines that went stays blank while
    /// the pointer is over the panel, never over a row the control held is or stands under.
    /// Empty where there is none.
    least: Vec<f64>,
    /// The top and the height of each item at the last layout.
    stand: Vec<(f64, f64)>,
    /// What its runs are called: the title of the panel, the tab or the tool.
    name: String,
    /// Whether its rows know their places: told after the layout that follows a change, for a row made
    /// by the change is in the tree only then.
    told: bool,
}

/// A run and the items it stands around.
struct Placed {
    run: WidgetPod<Run>,
    shown: Shown,
    over: Range<usize>,
    /// Made by the change under way: the tree does not have it yet.
    new: bool,
}

/// What a run says to a screen reader.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    tree: bool,
    /// Its items, the texts among them, and how many are no texts.
    ids: Vec<WidgetId>,
    rows: usize,
}

/// The runs of items of these kinds: whether of a tree, and from the first row to the last one, the
/// texts after it too. A text before the first row is the column's.
fn runs(kinds: &[Kind]) -> Vec<(bool, Range<usize>)> {
    let mut runs: Vec<(bool, Range<usize>)> = Vec::new();
    let mut open = false;
    for (at, kind) in kinds.iter().enumerate() {
        let tree = match kind {
            Kind::Row(_) => false,
            Kind::Branch => true,
            Kind::Text => {
                if let Some((_, run)) = runs.last_mut().filter(|_| open) {
                    run.end = at + 1;
                }
                continue;
            }
            Kind::Other => {
                open = false;
                continue;
            }
        };
        match runs.last_mut().filter(|(of, _)| open && *of == tree) {
            Some((_, run)) => run.end = at + 1,
            None => runs.push((tree, at..at + 1)),
        }
        open = true;
    }
    runs
}

impl Listing {
    pub(crate) fn new(name: String, lay: Lay, items: Vec<Item>) -> Listing {
        let mut listing = Listing {
            items: pods(items),
            runs: Vec::new(),
            lay,
            least: Vec::new(),
            stand: Vec::new(),
            name,
            told: false,
        };
        listing.regroup();
        listing
    }

    /// Puts each item in the place of the one at its index.
    pub(crate) fn replace(this: &mut WidgetMut<'_, Self>, items: Vec<(usize, Item)>) {
        if items.is_empty() {
            return;
        }
        for (at, item) in items {
            if let Some(slot) = this.widget.items.get_mut(at) {
                let (old, _) = std::mem::replace(slot, (item.widget.to_pod(), item.kind));
                this.ctx.remove_child(old);
            }
        }
        Self::changed(this);
    }

    /// Puts `items` in the place of all of them.
    pub(crate) fn set_all(this: &mut WidgetMut<'_, Self>, items: Vec<Item>) {
        for (old, _) in std::mem::replace(&mut this.widget.items, pods(items)) {
            this.ctx.remove_child(old);
        }
        this.widget.least.clear();
        Self::changed(this);
    }

    /// The item at the index.
    pub(crate) fn item_mut<'t>(
        this: &'t mut WidgetMut<'_, Self>,
        at: usize,
    ) -> Option<WidgetMut<'t, dyn Widget>> {
        let (item, _) = this.widget.items.get_mut(at)?;
        Some(this.ctx.get_mut(item))
    }

    /// Its items stand no higher than these, each from the list's top; what is over an item then is
    /// blank, and no widget.
    pub(crate) fn hold(this: &mut WidgetMut<'_, Self>, least: Vec<f64>) {
        if this.widget.least != least {
            this.widget.least = least;
            this.ctx.request_layout();
        }
    }

    /// The top of each item and its height, from the list's top, as of the last layout.
    pub(crate) fn stand(&self) -> &[(f64, f64)] {
        &self.stand
    }

    /// The blanks over its items, each by its top and its height.
    pub(crate) fn blanks(&self) -> Vec<[f64; 2]> {
        let mut under = 0.0;
        let blanks = self.stand.iter().map(|(top, high)| {
            let blank = [under, top - under];
            under = top + high + self.lay.gap.get();
            blank
        });
        blanks.filter(|[_, high]| *high > 0.0).collect()
    }

    /// Its runs are called `name` now.
    pub(crate) fn set_name(this: &mut WidgetMut<'_, Self>, name: &str) {
        if this.widget.name == name {
            return;
        }
        this.widget.name = name.to_string();
        for placed in &mut this.widget.runs {
            let mut run = this.ctx.get_mut(&mut placed.run);
            run.widget.name = name.to_string();
            run.ctx.request_accessibility_update();
        }
    }

    fn changed(this: &mut WidgetMut<'_, Self>) {
        for gone in this.widget.regroup() {
            this.ctx.remove_child(gone.run);
        }
        // Each asks for its node anew, or a new item would come in the update without its parent.
        for placed in this.widget.runs.iter_mut().filter(|placed| !placed.new) {
            let mut run = this.ctx.get_mut(&mut placed.run);
            run.widget.shown = placed.shown.clone();
            run.ctx.request_accessibility_update();
        }
        this.widget.told = false;
        this.ctx.children_changed();
        this.ctx.request_accessibility_update();
    }

    /// Finds the runs of the items as they are now and gives those that are gone. One that shares an
    /// item's place with one of its kind before is the same, or a reader would lose its place in it.
    fn regroup(&mut self) -> Vec<Placed> {
        let kinds: Vec<Kind> = self.items.iter().map(|(_, kind)| *kind).collect();
        let mut before = std::mem::take(&mut self.runs);
        for (tree, over) in runs(&kinds) {
            let items = self.items.get(over.clone()).unwrap_or_default();
            let shown = Shown {
                tree,
                ids: items.iter().map(|(item, _)| item.id()).collect(),
                rows: items.iter().filter(|(_, kind)| *kind != Kind::Text).count(),
            };
            let same = |was: &Placed| {
                was.shown.tree == tree && was.over.start < over.end && over.start < was.over.end
            };
            let at = before.iter().position(same);
            let new = at.is_none();
            let run = match at {
                Some(at) => before.remove(at).run,
                None => {
                    let (shown, name) = (shown.clone(), self.name.clone());
                    NewWidget::new(Run { shown, name }).to_pod()
                }
            };
            self.runs.push(Placed {
                run,
                shown,
                over,
                new,
            });
        }
        before
    }

    /// Each flat row and its place in its list, the texts not counted.
    fn places(&self) -> Vec<(WidgetId, u32)> {
        let mut places = Vec::new();
        for placed in &self.runs {
            let items = self.items.get(placed.over.clone()).unwrap_or_default();
            let rows = items.iter().filter_map(|(_, kind)| match kind {
                Kind::Row(row) => Some(*row),
                _ => None,
            });
            places.extend(rows.zip(0..));
        }
        places
    }
}

fn pods(items: Vec<Item>) -> Vec<(WidgetPod<dyn Widget>, Kind)> {
    let items = items.into_iter();
    items
        .map(|item| (item.widget.to_pod(), item.kind))
        .collect()
}

impl Widget for Listing {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for (item, _) in &mut self.items {
            ctx.register_child(item);
        }
        for placed in &mut self.runs {
            placed.new = false;
            ctx.register_child(&mut placed.run);
        }
    }

    /// As the toolkit's column measures: an item as high as it asks at the column's width, the column as
    /// wide as its widest item, and never under what it is offered.
    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let (req, least) = match len_req {
            LenReq::FitContent(space) => (LenReq::MinContent, space),
            other => (other, Length::ZERO),
        };
        let (auto, context) = (
            LenDef::MaxContent,
            LayoutSize::maybe(axis.cross(), cross_length),
        );
        let items = self.items.iter_mut();
        let length = match axis {
            Axis::Vertical => {
                let high = items.map(|(item, _)| {
                    let high = ctx.compute_length(item, auto, context, axis, cross_length);
                    high.get()
                });
                let high: Vec<f64> = high.collect();
                let last = self.tops(&high).last().copied().zip(high.last());
                last.map_or(0.0, |(top, high)| top + high)
            }
            Axis::Horizontal => items
                .map(|(item, _)| {
                    let high = cross_length
                        .map(|_| ctx.compute_length(item, auto, context, Axis::Vertical, None));
                    ctx.compute_length(item, req.into(), context, axis, high)
                        .get()
                })
                .fold(0.0, f64::max),
        };
        least.max(length.px())
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let width = size.width.px();
        let across = match self.lay.stretch {
            true => LenDef::Fixed(width),
            false => LenDef::FitContent(width),
        };
        let mut boxes = Vec::new();
        let mut lines: Option<(f64, f64)> = None;
        let (auto, context) = (LenDef::MaxContent, size.into());
        let highs = self
            .items
            .iter_mut()
            .map(|(item, _)| ctx.compute_length(item, auto, context, Axis::Vertical, Some(width)));
        let highs: Vec<Length> = highs.collect();
        let high: Vec<f64> = highs.iter().map(|high| high.get()).collect();
        let tops = self.tops(&high);
        self.stand = tops.iter().copied().zip(high).collect();
        for (((item, _), high), top) in self.items.iter_mut().zip(highs).zip(tops) {
            let wide = ctx.compute_length(item, across, context, Axis::Horizontal, Some(high));
            let own = Size::new(wide.get(), high.get());
            ctx.run_layout(item, own);
            let origin = Point::new(0.0, top);
            ctx.place_child(item, origin);
            boxes.push(Rect::from_origin_size(origin, own));
            let (first, last) = ctx.child_aligned_baselines(item);
            let first = lines.map_or(top + first, |(first, _)| first);
            lines = Some((first, top + last));
        }
        for placed in &mut self.runs {
            let over = boxes.get(placed.over.clone()).unwrap_or_default();
            let over = over.iter().copied().reduce(|a, b| a.union(b));
            let over = over.unwrap_or_default();
            ctx.run_layout(&mut placed.run, over.size());
            ctx.place_child(&mut placed.run, over.origin());
        }
        match lines {
            Some((first, last)) => ctx.set_baselines(first, last),
            None => ctx.clear_baselines(),
        }
        if !std::mem::replace(&mut self.told, true) {
            for (row, place) in self.places() {
                ctx.mutate_later(row, move |mut row| {
                    InkRow::set_stand(&mut row.downcast(), place);
                });
            }
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    /// The items in a run are the run's, for a node has one parent.
    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        let mut ids: Vec<NodeId> = Vec::new();
        for (at, (item, _)) in self.items.iter().enumerate() {
            match self.runs.iter().find(|placed| placed.over.contains(&at)) {
                Some(placed) if placed.over.start == at => ids.push(placed.run.id().into()),
                Some(_) => {}
                None => ids.push(item.id().into()),
            }
        }
        node.set_children(ids);
    }

    fn children_ids(&self) -> ChildrenIds {
        let items = self.items.iter().map(|(item, _)| item.id());
        items
            .chain(self.runs.iter().map(|placed| placed.run.id()))
            .collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Listing", id = id.trace())
    }
}

impl Listing {
    /// The tops of items so `high`: each under the one before it, or at its own least top.
    fn tops(&self, high: &[f64]) -> Vec<f64> {
        let mut under = 0.0;
        let tops = high.iter().enumerate().map(|(at, high)| {
            let top = f64::max(under, self.least.get(at).copied().unwrap_or_default());
            under = top + high + self.lay.gap.get();
            top
        });
        tops.collect()
    }
}

/// The node of a widget laid over its siblings, which took theirs under it: they stand where their
/// own parent put them, so its place goes into its box alone.
pub(crate) fn over(node: &mut Node) {
    if let (Some(place), Some(own)) = (node.transform().copied(), node.bounds()) {
        node.set_bounds(place.transform_rect_bbox(own));
        node.clear_transform();
    }
}

/// The node around a run of rows, laid over them: it paints nothing and takes no pointer and no focus.
struct Run {
    shown: Shown,
    name: String,
}

impl Widget for Run {
    type Action = NoAction;

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    /// Every action asked of it goes no further. Linux asks to scroll to it unasked.
    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _: &mut PropertiesMut<'_>,
        _: &AccessEvent,
    ) {
        ctx.set_handled();
    }

    fn register_children(&mut self, _: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        _: Axis,
        _: LenReq,
        _: Option<Length>,
    ) -> Length {
        Length::ZERO
    }

    fn layout(&mut self, _: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, _: Size) {}

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        match self.shown.tree {
            true => Role::Tree,
            false => Role::List,
        }
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        if !self.shown.tree {
            node.set_size_of_set(self.shown.rows);
        }
        node.set_children(Vec::from_iter(self.shown.ids.iter().map(|id| (*id).into())));
        over(node);
        // A scroll offers it to what stands right under it: to the rows from here.
        node.add_child_action(Action::ScrollIntoView);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Run", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use masonry::accesskit::{ActionRequest, TreeId};
    use masonry::core::{StyleProperty, WidgetTag};
    use masonry::kurbo::Vec2;
    use masonry::widgets::{Label, SizedBox};
    use masonry_testing::{TestHarness, TestHarnessParams};

    use super::*;
    use crate::testing::default_property_set;
    use crate::widgets::scroll::Scroll;

    const LIST: WidgetTag<Listing> = WidgetTag::named("the list");
    const HIGH: f64 = 24.0;

    type Harness = TestHarness<Scroll<Listing>>;

    fn box_of(text: &str) -> NewWidget<dyn Widget> {
        let label = Label::new(text.to_string()).with_style(StyleProperty::FontSize(10.0));
        NewWidget::new(SizedBox::new(NewWidget::new(label)).height(HIGH.px())).erased()
    }

    /// A row in a wrapper, as a row nearer to the one above stands.
    fn row(tree: Option<(u32, Option<bool>)>) -> Item {
        let row = InkRow::new(box_of("Row"), false, false, false, None);
        let row = NewWidget::new(row.tree(tree).keys(true).stop(false));
        let kind = match tree {
            Some(_) => Kind::Branch,
            None => Kind::Row(row.id()),
        };
        let widget = NewWidget::new(SizedBox::new(row)).erased();
        Item { widget, kind }
    }

    fn other(kind: Kind) -> Item {
        let widget = box_of("Other");
        Item { widget, kind }
    }

    /// The nodes of the runs in their order: the id, the role, the size it says, and the ids of its
    /// items. The box of each is that of its items.
    fn told(harness: &mut Harness) -> Vec<(WidgetId, Role, Option<usize>, Vec<WidgetId>)> {
        harness.redraw();
        let runs: Vec<WidgetId> = {
            let list = harness.get_widget(LIST);
            list.inner().runs.iter().map(|run| run.run.id()).collect()
        };
        let state = harness.access_tree().state();
        let node = |id: WidgetId| {
            let node = state.node_by_tree_local_id(id.into(), TreeId::ROOT);
            node.expect("a node")
        };
        let list = harness.get_widget(LIST);
        let ids = list.inner().items.iter().map(|(item, _)| item.id());
        let ids = Vec::from_iter(ids);
        let told = runs.into_iter().map(|run| {
            let run_node = node(run);
            let held = |id: &WidgetId| node(*id).parent().map(|it| it.id()) == Some(run_node.id());
            let held: Vec<WidgetId> = ids.iter().copied().filter(held).collect();
            let boxes = held.iter().filter_map(|id| node(*id).bounding_box());
            let around = boxes.reduce(|a, b| a.union(b));
            assert_eq!(run_node.bounding_box(), around, "the box of its rows");
            assert_eq!(run_node.label().as_deref(), Some("Panel"));
            (run, run_node.role(), run_node.size_of_set(), held)
        });
        told.collect()
    }

    /// What each flat row says of its place, in order.
    fn places(harness: &mut Harness) -> Vec<Option<usize>> {
        harness.redraw();
        let list = harness.get_widget(LIST);
        let rows = list
            .inner()
            .items
            .iter()
            .filter_map(|(_, kind)| match kind {
                Kind::Row(row) => Some(*row),
                _ => None,
            });
        let state = harness.access_tree().state();
        let place = |row: WidgetId| {
            let node = state.node_by_tree_local_id(row.into(), TreeId::ROOT);
            node.expect("a node").position_in_set()
        };
        rows.map(place).collect()
    }

    /// neighboring rows of a kind are one list or one tree, a text between them in it.
    #[test]
    fn runs_of_rows() {
        let items = vec![
            row(None),
            other(Kind::Text),
            row(None),
            other(Kind::Other),
            row(None),
            row(Some((1, None))),
            row(Some((1, None))),
        ];
        let ids: Vec<WidgetId> = items.iter().map(|item| item.widget.id()).collect();
        let lay = Lay {
            stretch: true,
            gap: 2.0.px(),
        };
        let list = NewWidget::new(Listing::new("Panel".to_string(), lay, items)).with_tag(LIST);
        let mut params = TestHarnessParams::default();
        params.window_size = (200, 60).into();
        let root = NewWidget::new(Scroll::new(list));
        let mut harness: Harness = TestHarness::create_with(default_property_set(), root, params);

        let before = told(&mut harness);
        let shape = |told: &[(WidgetId, Role, Option<usize>, Vec<WidgetId>)]| {
            let of = told
                .iter()
                .map(|(_, role, size, ids)| (*role, *size, ids.clone()));
            of.collect::<Vec<_>>()
        };
        let expected = [
            (Role::List, Some(2), ids[..3].to_vec()),
            (Role::List, Some(1), vec![ids[4]]),
            (Role::Tree, None, ids[5..].to_vec()),
        ];
        assert_eq!(shape(&before), expected);
        assert_eq!(places(&mut harness), [Some(0), Some(1), Some(0)]);

        // Asked of the tree, which is under the view: nothing moves, and a row's own is taken after.
        let ask = |harness: &mut Harness, action: Action, id: WidgetId| {
            harness.process_access_event(ActionRequest {
                action,
                target_tree: TreeId::ROOT,
                target_node: id.into(),
                data: None,
            });
            harness.redraw();
        };
        let top = |harness: &Harness| -> Vec2 {
            let list = harness.get_widget(LIST);
            list.ctx().window_transform().translation()
        };
        let (stood, focus) = (top(&harness), harness.focused_widget_id());
        for action in [Action::ScrollIntoView, Action::Focus] {
            ask(&mut harness, action, before[2].0);
            assert_eq!(top(&harness), stood, "{action:?}");
            assert_eq!(harness.focused_widget_id(), focus, "{action:?}");
        }
        ask(&mut harness, Action::ScrollIntoView, ids[6]);
        assert!(top(&harness).y < stood.y, "the row's own");

        // A row of the same kind in the place of one: the same nodes around.
        let new = row(None);
        let new_id = new.widget.id();
        harness.edit_widget(LIST, |mut list| Listing::replace(&mut list, vec![(0, new)]));
        let after = told(&mut harness);
        let runs = |told: &[(WidgetId, Role, Option<usize>, Vec<WidgetId>)]| {
            told.iter().map(|(id, ..)| *id).collect::<Vec<_>>()
        };
        assert_eq!(runs(&after), runs(&before));
        assert_eq!(after[0].3, [new_id, ids[1], ids[2]]);
        assert_eq!(places(&mut harness), [Some(0), Some(1), Some(0)]);

        // A heading in the place of the text: the row after it, not built anew, is the first of one.
        let heading = other(Kind::Other);
        harness.edit_widget(LIST, |mut list| {
            Listing::replace(&mut list, vec![(1, heading)])
        });
        let split = shape(&told(&mut harness));
        let expected = [
            (Role::List, Some(1), vec![new_id]),
            (Role::List, Some(1), vec![ids[2]]),
            (Role::List, Some(1), vec![ids[4]]),
            (Role::Tree, None, ids[5..].to_vec()),
        ];
        assert_eq!(split, expected);
        assert_eq!(places(&mut harness), [Some(0); 3]);
    }
}
