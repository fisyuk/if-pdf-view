//! A row of any list, first of a panel's items: 24 high, one of words that wrap
//! as high as they, the panel's width; the selection background when selected, the items at half
//! opacity when dimmed (the panel's background at half opacity over them), a hairline under a
//! list's summary row, the focus ring where Tab brought the focus to it. A left click on its free
//! area and a right click anywhere on it, its items included (events bubble to it from the items
//! that leave them), are its actions; the frame decides by the platform whether a Control-click
//! counts as a right click.

use std::cell::Cell;

use crate::look;
use crate::look::size::{GAP_SMALL, TEXT_LINE, middle};
use crate::press;
use masonry::accesskit::{Action, Node, Role};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ActionCtx, ChildrenIds, ErasedAction, EventCtx, LayoutCtx, MeasureCtx,
    NewWidget, PaintCtx, PointerButton, PointerButtonEvent, PointerEvent, PropertiesMut,
    PropertiesRef, RegisterCtx, TextEvent, Update, UpdateCtx, Widget, WidgetId, WidgetMut,
    WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::peniko::Color;
use masonry::widgets::SizedBox;
use tracing::{Span, trace_span};

use super::icon::{CURRENT, presses};
use super::ring;
use super::strip;

/// The row's height, logical pixels.
pub const ROW: f64 = look::size::ROW;
/// The width of a hairline.
const LINE: f64 = look::size::LINE.get();
/// The side panel's background, laid at half opacity over a dimmed row's items.
const DIM: Color = look::color::FADE;
const HAIRLINE: Color = look::color::HAIRLINE;

/// What a row tells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowAct {
    Click(RowClick),
    /// A row that tells its hover: `true` as the pointer comes onto it,
    /// `false` as it goes off.
    Hover(bool),
    /// It took the focus.
    Focused,
    /// A row that tells its hover lost the focus.
    Left,
    /// An arrow at a row of a tree, up or down at one of a flat list.
    Step(Step),
    /// The menu key: the row's box in the window, and whether the row is selected.
    Menu(Rect, bool),
}

/// What an arrow asks in a tree or a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Down,
    Up,
    Right,
    Left,
}

/// A click on a row: the button and whether Control was held; by the keyboard or a screen reader a
/// plain one, told from the pointer's by `key`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowClick {
    pub secondary: bool,
    pub control: bool,
    /// The second press of a double click, or a later one.
    pub again: bool,
    /// The second press of a pair: the second, the fourth.
    pub even: bool,
    /// By Enter, Space or a screen reader's press.
    pub key: bool,
    /// By Enter alone of these.
    pub enter: bool,
    /// On the row's free area or its words, not on a control in it, off or not.
    pub title: bool,
}

impl RowClick {
    /// By a key, Enter or another, or a screen reader.
    fn by_key(enter: bool) -> RowClick {
        RowClick {
            key: true,
            enter,
            ..RowClick::default()
        }
    }

    /// The press `e` of the left or the right button; none by another.
    pub fn of(e: &PointerButtonEvent) -> Option<RowClick> {
        let secondary = match e.button {
            Some(PointerButton::Secondary) => true,
            Some(PointerButton::Primary) => false,
            _ => return None,
        };
        Some(RowClick {
            secondary,
            control: e.state.modifiers.ctrl(),
            again: !secondary && e.state.count > 1,
            even: !secondary && e.state.count.is_multiple_of(2),
            key: false,
            enter: false,
            title: false,
        })
    }
}

/// A row's click held back and said again, by the root of a window with fields: a row acts
/// on the press, and the toolkit takes the focus from a field only after the press, so the number
/// typed there would come after the row's command. Said again in the same event, it comes after the
/// number, as a button's. `clicked` is the row until then: the part it is in stays as shown.
pub fn hold_click(
    clicked: &Cell<Option<WidgetId>>,
    ctx: &mut ActionCtx<'_>,
    action: &ErasedAction,
    source: WidgetId,
) {
    if let Some(&act @ RowAct::Click(_)) = action.downcast_ref::<RowAct>()
        && clicked.get().is_none()
    {
        clicked.set(Some(source));
        ctx.mutate_later(source, move |mut row| {
            row.ctx.submit_action::<RowAct>(act);
        });
        ctx.set_handled();
    }
}

pub struct ListRow {
    child: WidgetPod<dyn Widget>,
    selected: bool,
    /// Where the row can be chosen, what a reader says of the chosen one where the system does not.
    chosen: Option<String>,
    dimmed: bool,
    summary: bool,
    tooltip: Option<String>,
    /// The row's level from 1 and expansion as a tree item.
    tree: Option<(u32, Option<bool>)>,
    /// Whether the row tells its hover, and whether the pointer is on it.
    hover: bool,
    hovered: bool,
    /// Whether the row is as high as its wrapped text asks.
    grows: bool,
    /// Whether it takes the focus by Tab, and Enter or Space there is a click.
    keys: bool,
    /// Whether Tab comes to it: of a tree's rows, or a list's, to one alone.
    stop: bool,
    /// Whether it takes the arrows: a tree's row, one of a flat list, a late one of a long list.
    steps: bool,
    /// Of a flat list's row its own icon buttons and swatches, which Right and Left go over.
    inner: Option<Vec<WidgetId>>,
    /// Its place in the list it stands in, from 0, and whether it is late in a long one:
    /// empty, its items to come.
    index: Option<u32>,
    late: bool,
    /// The widgets whose words are its name for a screen reader, each there as long as the row: a name
    /// written down here would go stale, for a value is set in place.
    named: Vec<WidgetId>,
    /// What in it is no control: a press there is one on the row itself.
    title: Vec<WidgetId>,
    /// The controls in it a left press on which is nothing to the row: those that are off, and a
    /// box with its words in a row with a command of its own.
    off: Vec<WidgetId>,
}

/// Over and under a row's wrapped text: one line of it stands as in a row of [`ROW`].
const TEXT_PAD: f64 = middle(look::size::ROW, TEXT_LINE);

impl ListRow {
    pub fn new(
        child: NewWidget<dyn Widget>,
        selected: bool,
        dimmed: bool,
        summary: bool,
        tooltip: Option<String>,
    ) -> Self {
        ListRow {
            child: child.to_pod(),
            selected,
            chosen: None,
            dimmed,
            summary,
            tooltip,
            tree: None,
            hover: false,
            hovered: false,
            grows: false,
            keys: false,
            stop: true,
            steps: false,
            inner: None,
            index: None,
            late: false,
            named: Vec::new(),
            title: Vec::new(),
            off: Vec::new(),
        }
    }

    /// An empty row of a long list, its items late; where its rows take the
    /// keys the arrows go on from it.
    pub fn late(steps: bool) -> Self {
        let empty = NewWidget::new(SizedBox::empty()).erased();
        ListRow {
            late: true,
            steps,
            ..ListRow::new(empty, false, false, false, None)
        }
    }

    /// The row is the `index`th of a list, from 0.
    pub fn stand(&mut self, index: u32) {
        self.index = Some(index);
    }

    /// The same of a row that stands there already, or whose list moved it.
    pub(crate) fn set_stand(this: &mut WidgetMut<'_, Self>, index: u32) {
        if this.widget.index != Some(index) {
            this.widget.index = Some(index);
            this.ctx.request_accessibility_update();
        }
    }

    /// The menu key found the focus here: asks for the row's menu, at the row where it stands now.
    pub fn ask_menu(this: &mut WidgetMut<'_, Self>) {
        let row = this.ctx.border_box();
        let row = this.ctx.window_transform().transform_rect_bbox(row);
        let selected = this.widget.selected;
        this.ctx
            .submit_action::<RowAct>(RowAct::Menu(row, selected));
    }

    /// The widgets whose words name the row.
    pub fn words(&self) -> &[WidgetId] {
        &self.named
    }

    /// The row is named by the words of these widgets for a screen reader.
    pub fn named(mut self, by: Vec<WidgetId>) -> Self {
        self.named = by;
        self
    }

    /// A press on one of these is one on the row itself, as on its free area: its words and what holds
    /// them. A control lets its press go on to the row too, a disabled one with nothing done.
    pub fn title(mut self, title: Vec<WidgetId>) -> Self {
        self.title = title;
        self
    }

    /// The controls in it a left press on which is nothing to the row.
    pub fn off(mut self, off: Vec<WidgetId>) -> Self {
        self.off = off;
        self
    }

    /// The row takes the keys: a stop of Tab, Enter, Space and a screen reader's press do there what a
    /// click does, or in a tree what its row's keys do.
    pub fn keys(mut self, keys: bool) -> Self {
        self.keys = keys;
        self
    }

    /// Whether Tab comes to a row that takes the keys. The toolkit asks once, as the row is added.
    pub fn stop(mut self, stop: bool) -> Self {
        self.stop = stop;
        self
    }

    /// The row is one of a flat list, the arrows going over the rows and over its `inner` buttons.
    pub fn list(mut self, inner: Vec<WidgetId>) -> Self {
        self.steps = true;
        self.inner = Some(inner);
        self
    }

    /// The row can be chosen, and says of itself whether it is; the chosen one in these `words` where the
    /// system's reader says nothing of a row by itself.
    pub fn chosen(mut self, words: Option<String>) -> Self {
        self.chosen = words;
        self
    }

    /// The row grows with its text, [`ROW`] high at least.
    pub fn grows(mut self, grows: bool) -> Self {
        self.grows = grows;
        self
    }

    /// The row tells the pointer's coming onto it and going off it.
    pub fn hover(mut self, hover: bool) -> Self {
        self.hover = hover;
        self
    }

    /// The row as a tree item of `level` (from 1), expanded or not, for a screen reader.
    pub fn tree(mut self, tree: Option<(u32, Option<bool>)>) -> Self {
        self.steps = tree.is_some();
        self.tree = tree;
        self
    }
}

impl Widget for ListRow {
    type Action = RowAct;

    fn accepts_focus(&self) -> bool {
        self.keys && self.stop
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if let PointerEvent::Down(e) = event
            && let Some(mut click) = RowClick::of(e)
        {
            let target = ctx.target();
            click.title = [ctx.widget_id(), self.child.id()].contains(&target)
                || self.title.contains(&target);
            // The keys stay with the document after a click, as after a button's in a column.
            if ctx.is_focus_target() {
                ctx.resign_focus();
            }
            if click.secondary || !self.off.contains(&target) {
                ctx.submit_action::<RowAct>(RowAct::Click(click));
            }
            // A primary press goes on to a sortable list: it may start a drag.
            if click.secondary {
                ctx.set_handled();
            }
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        // Its own keys alone and the arrows of its own buttons: a field's in the row bubble to it too.
        // Pressed at the key's release, as a button is.
        let TextEvent::Keyboard(key) = event else {
            return;
        };
        // The keys of a tree or a list are taken with no modifier alone.
        let plain = !self.steps || press::plain(key.modifiers);
        let own = ctx.is_focus_target();
        let inner = self.inner.as_deref().unwrap_or_default();
        if !(own || inner.contains(&ctx.target())) || !plain {
            return;
        }
        if self.inner.is_some() {
            let over = [&[ctx.widget_id()], inner].concat();
            if strip::step(ctx, event, Axis::Horizontal, &over) {
                return;
            }
        }
        let step = match key.key {
            Key::Named(NamedKey::ArrowDown) => Some(Step::Down),
            Key::Named(NamedKey::ArrowUp) => Some(Step::Up),
            Key::Named(NamedKey::ArrowRight) => Some(Step::Right),
            Key::Named(NamedKey::ArrowLeft) => Some(Step::Left),
            _ => None,
        };
        if let Some(step) = step.filter(|_| self.steps) {
            // At the press, a held one too; at the end as well, so that nothing scrolls.
            if key.state.is_down() {
                ctx.submit_action::<RowAct>(RowAct::Step(step));
            }
            ctx.set_handled();
        } else if own && presses(key) {
            if key.state.is_up() {
                let enter = key.key == Key::Named(NamedKey::Enter);
                ctx.submit_action::<RowAct>(RowAct::Click(RowClick::by_key(enter)));
            }
            ctx.set_handled();
        }
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if ctx.target() != ctx.widget_id() {
            return;
        }
        let open = self.tree.and_then(|(_, open)| open);
        let act = match event.action {
            Action::Click if self.keys => RowAct::Click(RowClick::by_key(false)),
            // Windows sends both whichever the node offers: a branch that is so already stays.
            Action::Expand if open == Some(false) => RowAct::Step(Step::Right),
            Action::Collapse if open == Some(true) => RowAct::Step(Step::Left),
            _ => return,
        };
        ctx.submit_action::<RowAct>(act);
        ctx.set_handled();
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if let Update::FocusChanged(on) = event {
            ctx.request_render();
            if *on {
                ctx.submit_action::<RowAct>(RowAct::Focused);
            } else if self.hover {
                ctx.submit_action::<RowAct>(RowAct::Left);
            }
        }
        // The toolkit tells `ChildHoveredChanged` before it keeps the new state: its value is
        // the row's; `HoveredChanged` comes after it is kept.
        let hovered = match event {
            Update::ChildHoveredChanged(on) => *on,
            Update::HoveredChanged(_) => ctx.has_hovered(),
            _ => return,
        };
        if self.hover && hovered != self.hovered {
            self.hovered = hovered;
            ctx.submit_action::<RowAct>(RowAct::Hover(self.hovered));
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.child);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Vertical, _) if self.grows => {
                let (auto, none) = (LenDef::MaxContent, LayoutSize::NONE);
                let text = ctx.compute_length(&mut self.child, auto, none, axis, cross_length);
                match text.get() {
                    // A mark or a control of a row's own height needs nothing over and under it.
                    line if line <= ROW => ROW.px(),
                    lines => (lines + 2.0 * TEXT_PAD).px(),
                }
            }
            (Axis::Vertical, _) => ROW.px(),
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.child, size);
        ctx.place_child(&mut self.child, Point::ZERO);
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        if self.selected {
            painter.fill(ctx.content_box(), CURRENT).draw();
        }
    }

    fn post_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let area = ctx.content_box();
        if self.dimmed {
            painter.fill(area, DIM).draw();
        }
        if self.summary {
            let y = area.y1 - LINE / 2.0;
            painter
                .stroke(
                    Line::new((area.x0, y), (area.x1, y)),
                    &Stroke::new(LINE),
                    HAIRLINE,
                )
                .draw();
        }
        // Inside the row, which its column cuts at the sides.
        if ctx.is_focus_target() {
            ring::draw(painter, area);
        }
    }

    fn accessibility_role(&self) -> Role {
        if self.tree.is_some() {
            Role::TreeItem
        } else if self.index.is_some() {
            Role::ListItem
        } else if self.keys && !self.named.is_empty() {
            // No list is around it, which a list item must have
            // (https://www.w3.org/TR/wai-aria-1.2/#listitem).
            Role::Group
        } else {
            Role::GenericContainer
        }
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        // Windows lets a reader choose an item only where this is said, true or false. On macOS
        // a list's row that is not the chosen one says nothing: the reader coming to it would press it.
        let mac = cfg!(target_os = "macos");
        let says = self.chosen.is_some() && !mac || self.tree.is_some() && self.keys;
        if self.selected || says {
            node.set_selected(self.selected);
        }
        if let Some(words) = self.chosen.as_ref().filter(|_| self.selected && mac) {
            node.set_role_description(words.clone());
        }
        if !self.named.is_empty() {
            node.set_labelled_by(self.named.iter().map(|id| (*id).into()).collect::<Vec<_>>());
        }
        if self.keys {
            node.add_action(Action::Click);
        }
        if self.tree.is_some() || self.inner.is_some() {
            // The toolkit offers it at the stop of Tab alone.
            node.add_action(Action::Focus);
        }
        if let Some((level, expanded)) = self.tree {
            // The node counts from 0, the content from 1.
            node.set_level(level.saturating_sub(1) as usize);
            if let Some(expanded) = expanded {
                node.set_expanded(expanded);
                node.add_action(if expanded {
                    Action::Collapse
                } else {
                    Action::Expand
                });
            }
        }
        if let Some(tooltip) = &self.tooltip {
            node.set_description(tooltip.clone());
        }
        if let Some(index) = self.index {
            node.set_position_in_set(index as usize);
        }
        if self.late {
            node.set_busy();
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.push(self.child.id());
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("ListRow", id = id.trace())
    }
}

/// The text under a row: a left press on it is a click on the row. No control of
/// its own for a screen reader: that is the row.
pub struct UnderRow {
    text: WidgetPod<dyn Widget>,
}

impl UnderRow {
    pub fn new(text: NewWidget<dyn Widget>) -> Self {
        UnderRow {
            text: text.to_pod(),
        }
    }
}

impl Widget for UnderRow {
    type Action = RowAct;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if let PointerEvent::Down(e) = event
            && e.button == Some(PointerButton::Primary)
            && let Some(click) = RowClick::of(e)
        {
            ctx.submit_action::<RowAct>(RowAct::Click(click));
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.text);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let (auto, none) = (LenDef::from(len_req), LayoutSize::NONE);
        ctx.compute_length(&mut self.text, auto, none, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.text, size);
        ctx.place_child(&mut self.text, Point::ORIGIN);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.text.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("UnderRow", id = id.trace())
    }
}

/// A hairline across the panel, the line in the
/// middle of its height.
pub struct Rule;

impl Widget for Rule {
    type Action = ();

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match axis {
            Axis::Horizontal => match len_req {
                LenReq::FitContent(space) => space,
                _ => 0.0.px(),
            },
            Axis::Vertical => (2.0 * GAP_SMALL + LINE).px(),
        }
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let width = ctx.content_box().width();
        let y = ctx.content_box().height() / 2.0;
        let line = Line::new(Point::new(0.0, y), Point::new(width, y));
        painter.stroke(line, &Stroke::new(LINE), HAIRLINE).draw();
    }

    fn accessibility_role(&self) -> Role {
        Role::Splitter
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        _node: &mut Node,
    ) {
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Rule", id = id.trace())
    }
}
