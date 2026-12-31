//! A row of a panel's items: 24 high, one of words that wrap
//! as high as they, the panel's width; the selection background when selected, the items at half
//! opacity when dimmed (the panel's background at half opacity over them), a hairline under a
//! list's summary row, the focus ring where Tab brought the focus to it. A left click on its free
//! area and a right click anywhere on it, its items included (events bubble to it from the items
//! that leave them), are its actions; the frame decides by the platform whether a Control-click
//! counts as a right click. And the values of the ink meter's pop-up: an area's percent and covered
//! area, a column for each point.
//! And an ink's block of Ink Details.

use std::cell::{Cell, RefCell};

use ifpdf_view_commands::{Invocation, Mods};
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
use masonry::properties::ContentColor;
use masonry::theme;
use masonry::widgets::{Label, SizedBox};
use tracing::{Span, trace_span};

use super::elided::Elided;
use super::icon::{CURRENT, presses};
use super::line::given;
use super::strip;
use crate::keys::mods;
use crate::widgets::ring;

/// The row's height, logical pixels.
pub(crate) const ROW: f64 = ifpdf_view_commands::ROW_HEIGHT;
/// The side panel's background, laid at half opacity over a dimmed row's items.
const DIM: Color = Color::from_rgba8(0x29, 0x29, 0x29, 0x80);
const HAIRLINE: Color = Color::from_rgb8(0x4a, 0x4a, 0x4a);

/// What a row tells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RowAct {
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
pub(crate) enum Step {
    Down,
    Up,
    Right,
    Left,
}

/// A click on a row: the button and whether Control was held; by the keyboard or a screen reader a
/// plain one, told from the pointer's by `key`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RowClick {
    pub secondary: bool,
    pub control: bool,
    /// The second press of a double click, or a later one.
    pub again: bool,
    /// The second press of a pair: the second, the fourth.
    pub even: bool,
    /// By Enter, Space or a screen reader's press.
    pub key: bool,
    /// On the row's free area or its words, not on a control in it, off or not.
    pub title: bool,
}

impl RowClick {
    /// By a key or a screen reader.
    fn by_key() -> RowClick {
        RowClick {
            key: true,
            ..RowClick::default()
        }
    }

    /// The press `e` of the left or the right button; none by another.
    fn of(e: &PointerButtonEvent) -> Option<RowClick> {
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
            title: false,
        })
    }
}

/// The second press of a double click on a row whose command showed a place, taken by the root of a
/// window with rows before a widget sees it: the first press may have made the list anew, so
/// that another row or a button stands under the pointer now. And the presses of a series whose first
/// took its control from under the pointer: they run nothing. Shared by the root and what the window
/// keeps beside its widgets.
#[derive(Default)]
pub(crate) struct SecondPress {
    /// What the row pressed last runs; none once anything else is pressed.
    row: RefCell<Option<Invocation>>,
    /// Whether that showed the place the window was brought to last, as of the last refresh.
    leads: Cell<bool>,
    /// The press now under way is one: the root lets no widget be found under it.
    taken: Cell<bool>,
    /// The control of a panel that acted last in this series of presses, and the title of a pop-up over
    /// the page, by its thing's page and corners.
    control: Cell<Option<WidgetId>>,
    title: Cell<Option<Title>>,
    /// It is no longer under the pointer: the presses of its series run nothing.
    misses: Cell<bool>,
}

/// A thing over the page whose pop-up's title was pressed: its page and its corners.
pub(crate) type Title = (usize, [[f64; 2]; 4]);

/// Such a press, of the row that runs this.
#[derive(Debug)]
pub(crate) struct PressedAgain(pub Invocation);

impl SecondPress {
    /// A row that runs `run` was clicked.
    pub(crate) fn clicked(&self, run: Option<&Invocation>) {
        self.row.replace(run.cloned());
    }

    /// The control `widget` acted.
    pub(crate) fn acted(&self, widget: WidgetId) {
        self.control.set(Some(widget));
    }

    /// The title of a pop-up over the page was pressed.
    pub(crate) fn titled(&self, title: Title) {
        self.title.set(Some(title));
    }

    /// The control that acted, to be looked for after a refresh.
    pub(crate) fn control(&self) -> Option<WidgetId> {
        self.control.get()
    }

    pub(crate) fn title(&self) -> Option<Title> {
        self.title.get()
    }

    /// After a refresh: the control that acted is `now`, or not under the pointer any more.
    pub(crate) fn stands(&self, now: Option<WidgetId>) {
        self.control.set(now);
        if now.is_none() {
            self.misses.set(true);
        }
    }

    /// The title pressed is not under the pointer any more.
    pub(crate) fn untitled(&self) {
        self.title.set(None);
        self.misses.set(true);
    }

    /// A refresh: `by` showed the place the window was brought to last.
    pub(crate) fn brought(&self, by: Option<&Invocation>) {
        self.leads
            .set(by.is_some() && self.row.borrow().as_ref() == by);
    }

    /// The root sees `event` before it goes to a widget. A press with Control goes there: it may be a
    /// right click.
    pub(crate) fn capture(&self, event: &PointerEvent) -> Option<PressedAgain> {
        self.taken.set(false);
        let PointerEvent::Down(down) = event else {
            return None;
        };
        let second = RowClick::of(down).is_some_and(|click| click.again && !click.control);
        if second && self.leads.get() {
            self.taken.set(true);
            return self.row.borrow().clone().map(PressedAgain);
        }
        self.row.take();
        self.leads.set(false);
        if down.state.count > 1 {
            self.taken.set(self.misses.get());
        } else {
            self.misses.set(false);
            self.control.set(None);
            self.title.set(None);
        }
        None
    }

    /// Whether the search for the widget under the pointer is that of a press taken: once a press, for
    /// the hover is searched for the same way after it.
    pub(crate) fn hides(&self) -> bool {
        self.taken.take()
    }
}

/// A row's click held back and said again, by the root of a window with fields: a row acts
/// on the press, and the toolkit takes the focus from a field only after the press, so the number
/// typed there would come after the row's command. Said again in the same event, it comes after the
/// number, as a button's. `clicked` is the row until then: the part it is in stays as shown.
pub(crate) fn hold_click(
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

pub(crate) struct InkRow {
    child: WidgetPod<dyn Widget>,
    selected: bool,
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
}

/// Over and under a row's wrapped text: one line of it stands as in a row of [`ROW`].
const TEXT_PAD: f64 = 3.0;

impl InkRow {
    pub(crate) fn new(
        child: NewWidget<dyn Widget>,
        selected: bool,
        dimmed: bool,
        summary: bool,
        tooltip: Option<String>,
    ) -> Self {
        InkRow {
            child: child.to_pod(),
            selected,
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
        }
    }

    /// An empty row of a long list, its items late; where its rows take the
    /// keys the arrows go on from it.
    pub(crate) fn late(steps: bool) -> Self {
        let empty = NewWidget::new(SizedBox::empty()).erased();
        InkRow {
            late: true,
            steps,
            ..InkRow::new(empty, false, false, false, None)
        }
    }

    /// The row is the `index`th of a list, from 0.
    pub(crate) fn stand(&mut self, index: u32) {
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
    pub(crate) fn ask_menu(this: &mut WidgetMut<'_, Self>) {
        let row = this.ctx.border_box();
        let row = this.ctx.window_transform().transform_rect_bbox(row);
        let selected = this.widget.selected;
        this.ctx
            .submit_action::<RowAct>(RowAct::Menu(row, selected));
    }

    /// The widgets whose words name the row.
    pub(crate) fn words(&self) -> &[WidgetId] {
        &self.named
    }

    /// The row is named by the words of these widgets for a screen reader.
    pub(crate) fn named(mut self, by: Vec<WidgetId>) -> Self {
        self.named = by;
        self
    }

    /// A press on one of these is one on the row itself, as on its free area: its words and what holds
    /// them. A control lets its press go on to the row too, a disabled one with nothing done.
    pub(crate) fn title(mut self, title: Vec<WidgetId>) -> Self {
        self.title = title;
        self
    }

    /// The row takes the keys: a stop of Tab, Enter, Space and a screen reader's press do there what a
    /// click does, or in a tree what its row's keys do.
    pub(crate) fn keys(mut self, keys: bool) -> Self {
        self.keys = keys;
        self
    }

    /// Whether Tab comes to a row that takes the keys. The toolkit asks once, as the row is added.
    pub(crate) fn stop(mut self, stop: bool) -> Self {
        self.stop = stop;
        self
    }

    /// The row is one of a flat list, the arrows going over the rows and over its `inner` buttons.
    pub(crate) fn list(mut self, inner: Vec<WidgetId>) -> Self {
        self.steps = true;
        self.inner = Some(inner);
        self
    }

    /// The row grows with its text, [`ROW`] high at least.
    pub(crate) fn grows(mut self, grows: bool) -> Self {
        self.grows = grows;
        self
    }

    /// The row tells the pointer's coming onto it and going off it.
    pub(crate) fn hover(mut self, hover: bool) -> Self {
        self.hover = hover;
        self
    }

    /// The row as a tree item of `level` (from 1), expanded or not, for a screen reader.
    pub(crate) fn tree(mut self, tree: Option<(u32, Option<bool>)>) -> Self {
        self.steps = tree.is_some();
        self.tree = tree;
        self
    }
}

impl Widget for InkRow {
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
            ctx.submit_action::<RowAct>(RowAct::Click(click));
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
        let plain = !self.steps || mods(key.modifiers) == Mods::default();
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
                ctx.submit_action::<RowAct>(RowAct::Click(RowClick::by_key()));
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
            Action::Click if self.keys => RowAct::Click(RowClick::by_key()),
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
            let y = area.y1 - 0.5;
            painter
                .stroke(
                    Line::new((area.x0, y), (area.x1, y)),
                    &Stroke::new(1.0),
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
        // Windows lets a reader choose an item only where this is said, true or false.
        if self.selected || self.tree.is_some() && self.keys {
            node.set_selected(self.selected);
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
        trace_span!("InkRow", id = id.trace())
    }
}

/// The text under a row: a left press on it is a click on the row. No control of
/// its own for a screen reader: that is the row.
pub(crate) struct UnderRow {
    text: WidgetPod<dyn Widget>,
}

impl UnderRow {
    pub(crate) fn new(text: NewWidget<dyn Widget>) -> Self {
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

/// A hairline across the panel, 9 high, the line in its
/// middle.
pub(crate) struct Rule;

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
            Axis::Vertical => 9.0.px(),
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
        painter.stroke(line, &Stroke::new(1.0), HAIRLINE).draw();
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

/// A value of a held area: its percent right-aligned in a slot of at least `PERCENT`
/// and the covered area right-aligned in a slot of at least `AREA`, `GAP` before it: each slot as
/// wide as its text needs, so the name is cut before them. A new reading sets its texts in place.
///
pub(crate) struct Meter {
    area: WidgetPod<Elided>,
    text: WidgetPod<Elided>,
    shown: (String, Option<String>),
}

/// The percent's place, logical pixels.
const PERCENT: f64 = 56.0;
/// The covered area's place, logical pixels.
const AREA: f64 = 70.0;
/// Between the covered area and the percent, logical pixels.
const GAP: f64 = 6.0;
/// The texts' room from the row's right end, logical pixels.
const INSET: f64 = 12.0;

impl Meter {
    pub(crate) fn new(text: String, area: Option<String>) -> Self {
        Meter {
            area: NewWidget::new(Elided::told(area.clone().unwrap_or_default()).open()).to_pod(),
            text: NewWidget::new(Elided::told(text.clone()).open()).to_pod(),
            shown: (text, area),
        }
    }

    /// The value's width, given the natural widths of the covered area and the percent.
    fn width(&self, area: f64, text: f64) -> f64 {
        let percent = percent_slot(text) + INSET;
        match &self.shown.1 {
            None => percent,
            Some(_) => AREA.max(area) + GAP + percent,
        }
    }

    /// Sets the texts in place; the row keeps its widgets.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, text: String, area: Option<String>) {
        if this.widget.shown.0 == text && this.widget.shown.1 == area {
            return;
        }
        if this.widget.shown.0 != text {
            Elided::set_text(&mut this.ctx.get_mut(&mut this.widget.text), text.clone());
        }
        if this.widget.shown.1 != area {
            let shown = area.clone().unwrap_or_default();
            Elided::set_text(&mut this.ctx.get_mut(&mut this.widget.area), shown);
        }
        this.widget.shown = (text, area);
        // The slots follow the texts' widths.
        this.ctx.request_layout();
        this.ctx.request_accessibility_update();
    }
}

/// The percent's slot: at least `PERCENT`, as wide as its text needs.
fn percent_slot(text: f64) -> f64 {
    PERCENT.max(text)
}

/// A label's natural width, in a measure or a layout.
macro_rules! natural {
    ($ctx:expr, $pod:expr) => {
        $ctx.compute_length(
            $pod,
            LenDef::MaxContent,
            LayoutSize::NONE,
            Axis::Horizontal,
            None,
        )
        .get()
    };
}

impl Widget for Meter {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.area);
        ctx.register_child(&mut self.text);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match axis {
            // In a narrow place the slots go to their texts, then the area is cut.
            Axis::Horizontal if len_req == LenReq::MinContent => {
                let (least, none) = (LenDef::MinContent, LayoutSize::NONE);
                let area = match &self.shown.1 {
                    Some(_) => {
                        let area = ctx.compute_length(&mut self.area, least, none, axis, None);
                        area.get() + GAP
                    }
                    None => 0.0,
                };
                (area + natural!(ctx, &mut self.text) + INSET).px()
            }
            Axis::Horizontal => {
                let area = natural!(ctx, &mut self.area);
                let text = natural!(ctx, &mut self.text);
                let whole = self.width(area, text).px();
                match len_req {
                    LenReq::FitContent(space) => whole.min(space),
                    _ => whole,
                }
            }
            Axis::Vertical => ROW.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let right = size.width - INSET;
        let [area, text] = [&mut self.area, &mut self.text].map(|pod| natural!(ctx, pod));
        let slot = match self.width(area, text) <= size.width + 0.01 {
            true => percent_slot(text),
            false => text,
        };
        let place = |ctx: &mut LayoutCtx<'_>, pod: &mut WidgetPod<Elided>, right: f64| {
            let width = natural!(ctx, pod).min(right.max(0.0));
            let height = ctx
                .compute_length(
                    pod,
                    LenDef::MaxContent,
                    LayoutSize::NONE,
                    Axis::Vertical,
                    Some(width.px()),
                )
                .get();
            ctx.run_layout(pod, Size::new(width, height));
            ctx.place_child(pod, Point::new(right - width, (size.height - height) / 2.0));
        };
        place(ctx, &mut self.text, right);
        place(ctx, &mut self.area, right - slot - GAP);
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        _painter: &mut Painter<'_>,
    ) {
    }

    fn accessibility_role(&self) -> Role {
        Role::Meter
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        let (text, area) = &self.shown;
        let label = match area {
            Some(area) if text.is_empty() => area.clone(),
            Some(area) => format!("{area} {text}"),
            None => text.clone(),
        };
        if !label.is_empty() {
            node.set_label(label);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.push(self.area.id());
        ids.push(self.text.id());
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Meter", id = id.trace())
    }
}

/// A row's values in columns: each right-aligned in a column [`CELL`] wide, wider
/// where its text needs it, the last one `INSET` from the row's right end. A moving point sets
/// its texts in place.
pub(crate) struct Cells {
    cells: Vec<WidgetPod<Label>>,
    shown: Vec<String>,
    /// The first column is the Inkspector's Original: dim, and every column wider.
    original: bool,
}

/// A value's column, logical pixels.
const CELL: f64 = 52.0;
/// The least room between two values, logical pixels.
const CELL_GAP: f64 = 4.0;

/// The column of a value `text` wide, `least` at least.
fn cell_width(text: f64, least: f64) -> f64 {
    least.max(text + CELL_GAP)
}

/// The color of the column `index`.
fn cell_color(index: usize, original: bool) -> ContentColor {
    ContentColor::new(if original && index == 0 {
        crate::content::SECONDARY
    } else {
        theme::TEXT_COLOR
    })
}

impl Cells {
    pub(crate) fn new(texts: Vec<String>, original: bool) -> Self {
        let cell = |(index, text): (usize, &String)| {
            let label = NewWidget::new(Label::new(text.clone()));
            label.with_props(cell_color(index, original)).to_pod()
        };
        Cells {
            cells: texts.iter().enumerate().map(cell).collect(),
            shown: texts,
            original,
        }
    }

    /// The least column.
    fn least(&self) -> f64 {
        if self.original {
            ifpdf_view_commands::CELL_ORIGINAL
        } else {
            CELL
        }
    }

    /// Sets the texts in place, as many as there are columns; the row keeps its widgets.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, texts: Vec<String>, original: bool) {
        if this.widget.original != original {
            this.widget.original = original;
            if let Some(first) = this.widget.cells.first_mut() {
                this.ctx.get_mut(first).insert_prop(cell_color(0, original));
            }
            this.ctx.request_layout();
        }
        let cells = this.widget.cells.iter_mut().zip(&mut this.widget.shown);
        let mut changed = false;
        for ((cell, shown), text) in cells.zip(texts) {
            if *shown != text {
                Label::set_text(&mut this.ctx.get_mut(cell), text.clone());
                *shown = text;
                changed = true;
            }
        }
        if changed {
            // The columns follow the texts' widths.
            this.ctx.request_layout();
            this.ctx.request_accessibility_update();
        }
    }
}

impl Widget for Cells {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for cell in &mut self.cells {
            ctx.register_child(cell);
        }
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match axis {
            Axis::Horizontal => {
                let least = self.least();
                let columns = self.cells.iter_mut();
                let width: f64 = columns
                    .map(|cell| cell_width(natural!(ctx, cell), least))
                    .sum();
                (width + INSET).px()
            }
            Axis::Vertical => ROW.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let least = self.least();
        let mut right = size.width - INSET;
        for cell in self.cells.iter_mut().rev() {
            let width = natural!(ctx, cell);
            let height = ctx
                .compute_length(
                    cell,
                    LenDef::MaxContent,
                    LayoutSize::NONE,
                    Axis::Vertical,
                    Some(width.px()),
                )
                .get();
            ctx.run_layout(cell, Size::new(width, height));
            ctx.place_child(
                cell,
                Point::new(right - width, (size.height - height) / 2.0),
            );
            right -= cell_width(width, least);
        }
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        _painter: &mut Painter<'_>,
    ) {
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    /// The values one after another: a row is named by them too.
    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        let shown = self.shown.iter().map(String::as_str);
        let label = Vec::from_iter(shown.filter(|text| !text.is_empty())).join(" ");
        if !label.is_empty() {
            node.set_label(label);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        self.cells.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Cells", id = id.trace())
    }
}

/// A line of a block of [`Facts`]: a name, none for a remark, and its value; a table's heads; a
/// table's row, one cell taking the whole width.
pub(crate) enum FactRow<T> {
    Line(Option<T>, T),
    Heads(Vec<T>),
    Row(Vec<T>),
}

/// Between a name and its value, and between two columns of a table.
const FACT_GAP: f64 = 4.0;
/// Over and under a line, as a [`Content::Detail`](ifpdf_view_commands::Content::Detail)'s.
const FACT_PAD: f64 = 1.0;
/// Between a table's hairline and its row's text, and over a table's heads and the line after
/// it.
const TABLE_GAP: f64 = 4.0;

/// A block of facts: the head on a line
/// of [`ROW`], then the lines, each name in the block's column, as wide as the widest name and
/// never under `least`, the value [`FACT_GAP`] after it; where the room beside the column is
/// under `least`, each name on a row of its own across the block and its value under it. A
/// remark has no name: its value in the value's column, or from the left edge where values go
/// under their names. A table in three columns, the first that of the names where the values
/// fit, each column at least as wide as its widest value, a hairline over each row. Asks for all
/// the width there is.
pub(crate) struct Facts {
    head: WidgetPod<dyn Widget>,
    lines: Vec<FactRow<WidgetPod<Label>>>,
    least: f64,
    /// The hairlines over a table's rows, and their run, from the last layout.
    rules: Vec<f64>,
    width: f64,
}

/// Where a block's labels go, in the order of [`Facts::labels`]: the origin, width and height
/// of each; the hairlines' heights; the block's height.
struct FactPlan {
    places: Vec<(f64, f64, f64, f64)>,
    rules: Vec<f64>,
    height: f64,
    width: f64,
}

impl Facts {
    pub(crate) fn new(
        head: NewWidget<dyn Widget>,
        lines: Vec<FactRow<NewWidget<Label>>>,
        least: f64,
    ) -> Self {
        let pods =
            |cells: Vec<NewWidget<Label>>| cells.into_iter().map(NewWidget::to_pod).collect();
        Facts {
            head: head.to_pod(),
            lines: (lines.into_iter())
                .map(|line| match line {
                    FactRow::Line(name, value) => {
                        FactRow::Line(name.map(NewWidget::to_pod), value.to_pod())
                    }
                    FactRow::Heads(cells) => FactRow::Heads(pods(cells)),
                    FactRow::Row(cells) => FactRow::Row(pods(cells)),
                })
                .collect(),
            least,
            rules: Vec::new(),
            width: 0.0,
        }
    }

    /// The labels in the order of the lines.
    fn labels(&mut self) -> impl Iterator<Item = &mut WidgetPod<Label>> {
        self.lines.iter_mut().flat_map(|line| match line {
            FactRow::Line(name, value) => name.iter_mut().chain([value]).collect::<Vec<_>>(),
            FactRow::Heads(cells) | FactRow::Row(cells) => cells.iter_mut().collect(),
        })
    }

    /// The places at `width`; `size` gives a label's natural width for `None`, its height at a
    /// width else.
    fn plan(
        &mut self,
        width: f64,
        size: &mut dyn FnMut(&mut WidgetPod<Label>, Option<f64>) -> f64,
    ) -> FactPlan {
        let mut column = self.least;
        let mut needs = [0.0_f64; 3];
        let mut heads = [0.0_f64; 3];
        for line in &mut self.lines {
            let (cells, needs) = match line {
                FactRow::Line(name, _) => {
                    if let Some(name) = name {
                        column = column.max(size(name, None));
                    }
                    continue;
                }
                FactRow::Row(cells) if cells.len() > 1 => (cells, &mut needs),
                FactRow::Heads(cells) => (cells, &mut heads),
                FactRow::Row(_) => continue,
            };
            for (need, cell) in needs.iter_mut().zip(cells.iter_mut()) {
                *need = need.max(size(cell, None));
            }
        }
        // The table's columns: the first that of the names where the values fit whole, the
        // heads too where they fit, else they wrap.
        let aligned = column + FACT_GAP;
        let [w0, w1, w2] = needs;
        let [h0, h1, h2] = heads;
        let whole = [w0.max(h0), w1.max(h1), w2.max(h2)];
        if aligned + whole[1] + FACT_GAP + whole[2] <= width {
            needs = whole;
        }
        // Wider together than the block, the widest of them wrap inside a word.
        let needs = given(&needs, &[0.0; 3], (width - 2.0 * FACT_GAP).max(0.0));
        let [need0, need1, need2] = needs[..] else {
            unreachable!("three columns");
        };
        let second = if aligned + need1 + FACT_GAP + need2 <= width {
            aligned
        } else {
            (width - need1 - FACT_GAP - need2)
                .min(aligned)
                .max(need0 + FACT_GAP)
        };
        let least = second + need1 + FACT_GAP;
        let third = (second + (width - second) / 2.0)
            .min(width - need2)
            .max(least);
        let columns = [
            (0.0, second - FACT_GAP),
            (second, third - FACT_GAP),
            (third, width),
        ];
        let mut plan = FactPlan {
            places: Vec::new(),
            rules: Vec::new(),
            height: 0.0,
            width,
        };
        // Values under their names where the room beside the column is under the least column.
        let under = width - column - FACT_GAP < self.least;
        let mut y = ROW;
        let mut after_table = false;
        for line in &mut self.lines {
            let row = matches!(line, FactRow::Row(_));
            match line {
                FactRow::Line(name, value) => {
                    if after_table {
                        y += TABLE_GAP;
                        after_table = false;
                    }
                    y += FACT_PAD;
                    if under {
                        if let Some(name) = name {
                            let name = size(name, Some(width));
                            plan.places.push((0.0, y, width, name));
                            y += name;
                        }
                        let value = size(value, Some(width));
                        plan.places.push((0.0, y, width, value));
                        y += value + FACT_PAD;
                    } else {
                        let across = (width - column - FACT_GAP).max(0.0);
                        let name = name.as_mut().map_or(0.0, |name| {
                            let tall = size(name, Some(column));
                            plan.places.push((0.0, y, column, tall));
                            tall
                        });
                        let value = size(value, Some(across));
                        plan.places.push((column + FACT_GAP, y, across, value));
                        y += name.max(value) + FACT_PAD;
                    }
                }
                FactRow::Heads(cells) | FactRow::Row(cells) => {
                    y += TABLE_GAP;
                    if row {
                        plan.rules.push(y - TABLE_GAP / 2.0);
                    }
                    let mut tallest: f64 = 0.0;
                    let whole = cells.len() == 1;
                    for (at, cell) in cells.iter_mut().enumerate() {
                        let column = columns.get(at).copied();
                        let (x, end) = column.filter(|_| !whole).unwrap_or((0.0, width));
                        let across = (end - x).max(0.0);
                        let tall = size(cell, Some(across));
                        tallest = tallest.max(tall);
                        plan.places.push((x, y, across, tall));
                    }
                    y += tallest;
                    after_table = true;
                }
            }
        }
        plan.height = y + FACT_PAD;
        plan
    }
}

/// A label's natural width for `None`, its height at a width else.
macro_rules! fact_size {
    ($ctx:expr) => {
        &mut |pod: &mut WidgetPod<Label>, width: Option<f64>| match width {
            None => natural!($ctx, pod),
            Some(width) => $ctx
                .compute_length(
                    pod,
                    LenDef::MaxContent,
                    LayoutSize::NONE,
                    Axis::Vertical,
                    Some(width.px()),
                )
                .get(),
        }
    };
}

impl Widget for Facts {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.head);
        for label in self.labels() {
            ctx.register_child(label);
        }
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
            (Axis::Vertical, _) => {
                let width = cross_length.map_or(0.0, Length::get);
                self.plan(width, fact_size!(ctx)).height.px()
            }
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.head, Size::new(size.width, ROW));
        ctx.place_child(&mut self.head, Point::ZERO);
        let plan = self.plan(size.width, fact_size!(ctx));
        let places = plan.places.iter();
        for (label, (x, y, width, height)) in self.labels().zip(places) {
            ctx.run_layout(label, Size::new(*width, *height));
            ctx.place_child(label, Point::new(*x, *y));
        }
        self.rules = plan.rules;
        self.width = plan.width;
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        for y in &self.rules {
            let y = y.floor() + 0.5;
            let line = Line::new(Point::new(0.0, y), Point::new(self.width, y));
            painter.stroke(line, &Stroke::new(1.0), HAIRLINE).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        _node: &mut Node,
    ) {
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.push(self.head.id());
        for line in &self.lines {
            match line {
                FactRow::Line(name, value) => {
                    ids.extend(name.as_ref().map(WidgetPod::id));
                    ids.push(value.id());
                }
                FactRow::Heads(cells) | FactRow::Row(cells) => {
                    for cell in cells {
                        ids.push(cell.id());
                    }
                }
            }
        }
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Facts", id = id.trace())
    }
}
