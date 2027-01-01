//! The center of a window: one to three files side by side in equal panes.
//! Each pane has a body, the empty view or the page; two or
//! more have a head too, with the file's name, Maximize and Close Pane. With one pane the body has the
//! whole center and nothing else is there. A body belongs to its place, not to a document.

use ifpdf_ui::elided::Elided;
use ifpdf_ui::icon::{CURRENT, HOVER, IconButton, Keys, Pressed};
use ifpdf_ui::look::{color, size};
use ifpdf_ui::tab_row::{CLOSE, LINE};
use ifpdf_ui::tip::Side;
use ifpdf_view_commands::Icon;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ActionCtx, ChildrenIds, CollectionWidget, ErasedAction, EventCtx, LayoutCtx,
    MeasureCtx, NewWidget, PaintCtx, PointerButton, PointerEvent, PropertiesMut, PropertiesRef,
    RegisterCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size};
use masonry::layout::{LenReq, Length, SizeDef};
use masonry::peniko::Color;
use masonry::widgets::IndexedStack;
use tracing::{Span, trace_span};

use crate::body::Body;
use crate::surface::Surface;

/// The ground of a head and of the gap between two panes, the width of the gap and the line in it.
const BAR: Color = color::BAR;
const BOUNDARY: f64 = size::BOUNDARY;
const HAIRLINE: Color = color::HAIRLINE;
/// The height of a pane's head.
pub(crate) const HEAD: f64 = size::HEADER;
/// A button of a head and its icon.
const BUTTON: f64 = size::BUTTON;
const ICON: f64 = size::ICON;
/// Before the name, and between it and the buttons.
const EDGE: f64 = size::PANEL_MARGIN;
const GAP: f64 = size::GAP_SMALL;
const MAXIMIZE: Icon = Icon("M5 5H19V19H5Z");

/// The left edge and the width of each of `count` panes in a center this wide: whole logical pixels,
/// [`BOUNDARY`] between two, and what does not divide to the last.
pub(crate) fn parts(width: f64, count: usize) -> Vec<(f64, f64)> {
    if count < 2 {
        return vec![(0.0, width)];
    }
    let gaps = BOUNDARY * (count - 1) as f64;
    let each = ((width - gaps) / count as f64).floor().max(0.0);
    let part = |at: usize| {
        let left = at as f64 * (each + BOUNDARY);
        let last = at + 1 == count;
        (left, if last { (width - left).max(0.0) } else { each })
    };
    (0..count).map(part).collect()
}

/// A pane's head as the frame shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeadShown {
    /// The file's name as its tab has it: the pane's name for a screen reader too.
    pub name: String,
    /// The tab's tooltip.
    pub tip: Option<String>,
    pub active: bool,
    /// The names of the two buttons.
    pub alone: String,
    pub close: String,
}

/// What a head asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadAct {
    /// A press on it: the pane becomes the active one.
    Active,
    /// Maximize: this pane alone.
    Alone,
    Close,
}

/// What the head of the pane `at`, from the left, asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneAct {
    pub at: usize,
    pub act: HeadAct,
}

/// A pane's head.
pub(crate) struct Head {
    name: WidgetPod<Elided>,
    alone: WidgetPod<IconButton>,
    close: WidgetPod<IconButton>,
    shown: HeadShown,
}

fn name_of(shown: &HeadShown) -> NewWidget<Elided> {
    NewWidget::new(Elided::new(shown.name.clone()).tip(shown.tip.clone()))
}

impl Head {
    fn new() -> Head {
        let button = |icon| {
            let button = IconButton::new(icon, "", false, BUTTON, ICON);
            NewWidget::new(button.keys(Keys::Stop).tip(Side::Under)).to_pod()
        };
        Head {
            name: name_of(&HeadShown::default()).to_pod(),
            alone: button(MAXIMIZE.0),
            close: button(CLOSE),
            shown: HeadShown::default(),
        }
    }

    fn set(this: &mut WidgetMut<'_, Head>, shown: &HeadShown) {
        if this.widget.shown == *shown {
            return;
        }
        let was = std::mem::replace(&mut this.widget.shown, shown.clone());
        if (&was.name, &was.tip) != (&shown.name, &shown.tip) {
            let old = std::mem::replace(&mut this.widget.name, name_of(shown).to_pod());
            this.ctx.remove_child(old);
            this.ctx.children_changed();
        }
        for (button, title) in [
            (&mut this.widget.alone, &shown.alone),
            (&mut this.widget.close, &shown.close),
        ] {
            IconButton::set(&mut this.ctx.get_mut(button), title.clone(), true);
        }
        this.ctx.request_layout();
        this.ctx.request_render();
        this.ctx.request_accessibility_update();
    }
}

impl Widget for Head {
    type Action = HeadAct;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if let PointerEvent::Down(down) = event
            && matches!(down.button, None | Some(PointerButton::Primary))
        {
            ctx.submit_action::<HeadAct>(HeadAct::Active);
            ctx.set_handled();
        }
    }

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        source: WidgetId,
    ) {
        if !action.is::<Pressed>() {
            return;
        }
        ctx.submit_action::<HeadAct>(if source == self.close.id() {
            HeadAct::Close
        } else {
            HeadAct::Alone
        });
        ctx.set_handled();
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.name);
        ctx.register_child(&mut self.alone);
        ctx.register_child(&mut self.close);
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
            (Axis::Vertical, _) => Length::px(HEAD),
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => Length::ZERO,
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let middle = |height: f64| ((size.height - height) / 2.0).round();
        let mut x = size.width - GAP;
        for button in [&mut self.close, &mut self.alone] {
            x -= BUTTON;
            ctx.run_layout(button, Size::new(BUTTON, BUTTON));
            ctx.place_child(button, Point::new(x, middle(BUTTON)));
        }
        let room = Size::new((x - EDGE - GAP).max(0.0), size.height);
        let name = ctx.compute_size(&mut self.name, SizeDef::MAX, room.into());
        let name = Size::new(name.width.min(room.width), name.height);
        ctx.run_layout(&mut self.name, name);
        ctx.place_child(&mut self.name, Point::new(EDGE, middle(name.height)));
    }

    /// The active one looks as the tab shown, its line at the top.
    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let area = ctx.content_box();
        let ground = if self.shown.active { HOVER } else { BAR };
        painter.fill(area, ground).draw();
        if self.shown.active {
            let line = Rect::new(area.x0, area.y0, area.x1, area.y0 + LINE);
            painter.fill(line, CURRENT).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Group
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.shown.name.clone());
        node.set_selected(self.shown.active);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.name.id(), self.alone.id(), self.close.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Head", id = id.trace())
    }
}

/// The panes of the center.
pub struct Panes {
    bodies: Vec<(WidgetPod<IndexedStack>, Body)>,
    /// One for each body where there are two or more, else none.
    heads: Vec<WidgetPod<Head>>,
    /// Where what lies over the page ends: the heads stand right under it (P.9).
    free: f64,
    /// The size it was last laid out at.
    size: Size,
}

/// The place of each of `count` bodies in a center of `size`: under a head where there are two or
/// more.
pub fn bodies_at(size: Size, count: usize) -> Vec<Rect> {
    let top = if count > 1 {
        HEAD.min(size.height)
    } else {
        0.0
    };
    let body = |(x, width)| Rect::new(x, top, x + width, size.height);
    parts(size.width, count).into_iter().map(body).collect()
}

impl Panes {
    pub(crate) fn new(body: NewWidget<IndexedStack>, ids: Body) -> Panes {
        Panes {
            bodies: vec![(body.to_pod(), ids)],
            heads: Vec::new(),
            free: 0.0,
            size: Size::ZERO,
        }
    }

    /// The size it was last laid out at; none before.
    pub fn laid(&self) -> Option<Size> {
        (self.size.area() > 0.0).then_some(self.size)
    }

    /// The widgets of each body, from the left.
    pub fn bodies(&self) -> Vec<Body> {
        self.bodies.iter().map(|(_, ids)| ids.clone()).collect()
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn heads(&self) -> Vec<WidgetId> {
        self.heads.iter().map(WidgetPod::id).collect()
    }

    /// Another pane at the right. Its surface is reached once it is in the tree: [`Panes::tell_surfaces`]
    /// goes in an edit of its own.
    pub fn add(this: &mut WidgetMut<'_, Panes>, body: NewWidget<IndexedStack>, ids: Body) {
        this.widget.bodies.push((body.to_pod(), ids));
        Panes::changed(this);
    }

    /// The pane at the right goes; the first one stays.
    pub fn drop_last(this: &mut WidgetMut<'_, Panes>) {
        if this.widget.bodies.len() > 1
            && let Some((body, _)) = this.widget.bodies.pop()
        {
            this.ctx.remove_child(body);
            Panes::changed(this);
        }
    }

    fn changed(this: &mut WidgetMut<'_, Panes>) {
        let heads = match this.widget.bodies.len() {
            1 => 0,
            many => many,
        };
        while this.widget.heads.len() > heads {
            if let Some(head) = this.widget.heads.pop() {
                this.ctx.remove_child(head);
            }
        }
        while this.widget.heads.len() < heads {
            (this.widget.heads).push(NewWidget::new(Head::new()).to_pod());
        }
        this.ctx.children_changed();
        this.ctx.request_layout();
        this.ctx.request_render();
    }

    /// The heads, from the left.
    pub fn set_heads(this: &mut WidgetMut<'_, Panes>, shown: &[HeadShown]) {
        for (head, shown) in this.widget.heads.iter_mut().zip(shown) {
            Head::set(&mut this.ctx.get_mut(head), shown);
        }
    }

    /// Where what lies over the page ends, from the top of the center: the heads stand there, and
    /// each surface has its free part from there on.
    pub fn set_free_top(this: &mut WidgetMut<'_, Panes>, free: f64) {
        if this.widget.free != free {
            this.widget.free = free;
            if !this.widget.heads.is_empty() {
                this.ctx.request_layout();
            }
        }
        Panes::tell_surfaces(this);
    }

    /// Gives every surface the free part of what it has.
    pub fn tell_surfaces(this: &mut WidgetMut<'_, Panes>) {
        let free = this.widget.free;
        Panes::surfaces(this, |surface| Surface::set_free_top(surface, free));
    }

    /// The center moved in the window ([`Surface::moved`]).
    pub fn moved(this: &mut WidgetMut<'_, Panes>) {
        Panes::surfaces(this, Surface::moved);
    }

    fn surfaces(this: &mut WidgetMut<'_, Panes>, tell: impl Fn(&mut WidgetMut<'_, Surface>)) {
        for (body, _) in &mut this.widget.bodies {
            let mut stack = this.ctx.get_mut(body);
            tell(&mut IndexedStack::get_mut(&mut stack, 1).downcast());
        }
    }
}

impl Widget for Panes {
    type Action = PaneAct;

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        source: WidgetId,
    ) {
        let at = self.heads.iter().position(|head| head.id() == source);
        if let Some((at, act)) = at.zip(action.downcast_ref::<HeadAct>().copied()) {
            ctx.submit_action::<PaneAct>(PaneAct { at, act });
            ctx.set_handled();
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for (body, _) in &mut self.bodies {
            ctx.register_child(body);
        }
        for head in &mut self.heads {
            ctx.register_child(head);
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
        match len_req {
            LenReq::FitContent(space) => space,
            _ => Length::ZERO,
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        self.size = size;
        let places = bodies_at(size, self.bodies.len());
        for ((body, _), place) in self.bodies.iter_mut().zip(&places) {
            ctx.run_layout(body, place.size());
            ctx.place_child(body, place.origin());
        }
        for (head, place) in self.heads.iter_mut().zip(&places) {
            ctx.run_layout(head, Size::new(place.width(), HEAD));
            ctx.place_child(head, Point::new(place.x0, self.free));
        }
    }

    /// The gaps: the ground of a bar with a hairline in the middle.
    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let area = ctx.content_box();
        for (x, _) in parts(area.width(), self.bodies.len()).iter().skip(1) {
            let gap = Rect::new(x - BOUNDARY, 0.0, *x, area.height());
            painter.fill(gap, BAR).draw();
            let middle = x - BOUNDARY / 2.0;
            let half = size::LINE.get() / 2.0;
            let line = Rect::new(middle - half, 0.0, middle + half, area.height());
            painter.fill(line, HAIRLINE).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    /// The heads last: they lie over the pages.
    fn children_ids(&self) -> ChildrenIds {
        let bodies = self.bodies.iter().map(|(body, _)| body.id());
        let ids: Vec<WidgetId> = bodies.chain(self.heads.iter().map(WidgetPod::id)).collect();
        ChildrenIds::from_slice(&ids)
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Panes", id = id.trace())
    }
}
