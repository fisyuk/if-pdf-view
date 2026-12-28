//! The scrolling box of a column (the Pages drawer, the side panel, the application's windows and
//! the Report window's description) with its own bar. The toolkit's `Portal` draws its bar
//! over the content, white, and the bar covers the right edge of every row. Here the content is
//! narrower by the bar's strip and a gap while the bar is shown, the bar is a tone of the panel's
//! own, and nothing of the content lies under it.
//!
//! The bar is shown when the content is higher than the box at the box's full width; the
//! content is then laid out narrower and may come out higher (a row wraps) or a little lower
//! (the Navigator's picture keeps its proportions), so the decision is made once, by the
//! height at the full width, and the two widths do not chase each other.

use masonry::accesskit::{Action, ActionData, Node, Role, ScrollUnit};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ActionCtx, ChildrenIds, ComposeCtx, ErasedAction, EventCtx,
    FromDynWidget, LayoutCtx, MeasureCtx, NewWidget, PaintCtx, PointerButton, PointerEvent,
    PointerScrollEvent, PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Update, UpdateCtx,
    Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::dpi::{LogicalPosition, PhysicalPosition};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size, Vec2};
use masonry::layout::{AsUnit, LenDef, LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use crate::frame::HAIRLINE;
use crate::widgets::ring;
use crate::widgets::text_edit::Caret;

/// The strip the bar takes at the box's right edge, and the gap between it and the content.
pub(crate) const BAR: f64 = 8.0;
const GAP: f64 = 2.0;
/// The width the content gives up while the bar is shown.
pub(crate) const ROOM: f64 = BAR + GAP;
/// The thumb at rest: 1 in from the strip's edges; under the pointer or dragged it fills the
/// strip.
const REST: f64 = BAR - 2.0;
/// The space above and below the thumb, and its least length.
const INSET: f64 = 2.0;
const LEAST: f64 = 24.0;
/// A line of the wheel, an arrow key and a screen reader's step.
const LINE: f64 = 120.0;
/// A drag past the box's upper or lower edge, or a zone inside it, scrolls the column so fast,
/// logical pixels a second, and so much faster for each pixel past it (`help_window.rs`,
/// `sortable.rs`).
pub(crate) const PULL: f64 = 200.0;
pub(crate) const PULL_MORE: f64 = 10.0;
/// The longest time one step of that scroll makes up for, seconds.
pub(crate) const PULL_STEP: f64 = 0.05;
/// The thumb under the pointer and while dragged; at rest it is the dividers' tone.
const LIGHT: Color = Color::from_rgb8(0x6e, 0x6e, 0x6e);

/// A column scrolled up and down, its width the box's less the bar's room while the bar shows.
pub(crate) struct Scroll<W: Widget + ?Sized> {
    child: WidgetPod<W>,
    /// The content's greatest width, in however wide a box.
    most: f64,
    /// The bar lies over the content's own right padding, which gives up no room.
    over: bool,
    /// The pointer is in an overlaid bar's strip, where the content is what it hovers.
    near: bool,
    /// How far the content's top is above the box's top.
    offset: f64,
    /// The box's size and the content's height at the last layout.
    view: Size,
    content: f64,
    /// Whether the bar is shown, as of the last layout.
    shown: bool,
    /// The line of the caret in a text of many lines, in the content's coordinates, until the scroll
    /// has gone to it (`Scroll::on_action`).
    line: Option<(f64, f64)>,
    /// Where in the thumb the pointer took hold, while it drags.
    grab: Option<f64>,
    /// The widget inside told of every scroll and layout.
    tell: Option<(WidgetId, Told)>,
    /// The list inside whose row is dragged, told beside it.
    dragged: Option<(WidgetId, Told)>,
}

/// What a scroll tells the widget inside: its own box in the window and its offset.
pub(crate) type Told = fn(WidgetMut<'_, dyn Widget>, Rect, f64);

impl<W: Widget + ?Sized> Scroll<W> {
    pub(crate) fn new(child: NewWidget<W>) -> Self {
        Scroll {
            child: child.to_pod(),
            most: f64::INFINITY,
            over: false,
            near: false,
            offset: 0.0,
            view: Size::ZERO,
            content: 0.0,
            shown: false,
            line: None,
            grab: None,
            tell: None,
            dragged: None,
        }
    }

    /// The content no wider than `width`, at the box's left edge.
    pub(crate) fn at_most(mut self, width: f64) -> Self {
        self.most = width;
        self
    }

    /// How far the content's top is above the box's top.
    pub(crate) fn offset(&self) -> f64 {
        self.offset
    }

    /// Whether the pointer is in an overlaid bar's strip.
    #[cfg(test)]
    pub(crate) fn near(&self) -> bool {
        self.near
    }

    /// How far the content may be scrolled.
    fn range(&self) -> f64 {
        (self.content - self.view.height).max(0.0)
    }

    /// Scrolls to `offset` within the range; whether it moved.
    fn set(&mut self, offset: f64) -> bool {
        let offset = offset.clamp(0.0, self.range());
        let moved = (offset - self.offset).abs() > 1e-9;
        self.offset = offset;
        moved
    }

    /// The thumb's strip in the box's coordinates; none while the bar is not shown.
    pub(crate) fn thumb(&self) -> Option<Rect> {
        if !self.shown {
            return None;
        }
        let track = (self.view.height - 2.0 * INSET).max(0.0);
        let ratio = (self.view.height / self.content).clamp(0.0, 1.0);
        let length = (track * ratio).max(LEAST.min(track));
        let range = self.range();
        let progress = if range > 0.0 {
            self.offset / range
        } else {
            0.0
        };
        let top = INSET + progress * (track - length);
        Some(Rect::new(
            self.view.width - BAR,
            top,
            self.view.width,
            top + length,
        ))
    }

    /// Scrolls so that the thumb's grabbed point is at `y` in the box.
    fn drag(&mut self, y: f64) -> bool {
        let Some(grab) = self.grab else { return false };
        let Some(thumb) = self.thumb() else {
            return false;
        };
        let track = (self.view.height - 2.0 * INSET).max(0.0);
        let free = track - thumb.height();
        if free <= 0.0 {
            return false;
        }
        let progress = ((y - grab - INSET) / free).clamp(0.0, 1.0);
        self.set(progress * self.range())
    }

    /// Moves by `delta` and tells the toolkit; whether it moved.
    fn pan(&mut self, ctx: &mut EventCtx<'_>, delta: f64) -> bool {
        let moved = self.set(self.offset + delta);
        if moved {
            ctx.request_compose();
            ctx.request_render();
        }
        moved
    }
}

impl<W: Widget + FromDynWidget + ?Sized> Scroll<W> {
    /// The content keeps its width under the bar, which its right padding holds, where `over`:
    /// its right edge is then the same whether it scrolls or not.
    pub(crate) fn overlay(this: &mut WidgetMut<'_, Self>, over: bool) {
        if this.widget.over != over {
            this.widget.over = over;
            this.ctx.request_layout();
        }
    }

    /// Scrolls to the top.
    pub(crate) fn to_top(this: &mut WidgetMut<'_, Self>) {
        Scroll::to(this, 0.0);
    }

    /// Has `tell` told, now and after every scroll and layout: the toolkit composes no widget again
    /// for the scroll of the one it stands in.
    pub(crate) fn tell(this: &mut WidgetMut<'_, Self>, tell: Option<(WidgetId, Told)>) {
        this.widget.tell = tell;
        this.ctx.request_compose();
    }

    /// Has the list `list` told too, now and after every scroll and layout, while a row of it is
    /// dragged.
    pub(crate) fn follow(this: &mut WidgetMut<'_, Self>, list: WidgetId, told: Told) {
        this.widget.dragged = Some((list, told));
        this.ctx.request_compose();
    }

    /// The drag in `list` has ended.
    pub(crate) fn leave(this: &mut WidgetMut<'_, Self>, list: WidgetId) {
        this.widget.dragged.take_if(|(of, _)| *of == list);
    }

    /// Scrolls down by `by`, as far as the content lets.
    pub(crate) fn by(this: &mut WidgetMut<'_, Self>, by: f64) {
        let y = this.widget.offset + by;
        Scroll::to(this, y);
    }

    /// Scrolls so that the content's `y` stands at the top, or as near as the content's end lets.
    pub(crate) fn to(this: &mut WidgetMut<'_, Self>, y: f64) {
        if this.widget.set(y) {
            this.ctx.request_compose();
            this.ctx.request_render();
        }
    }
}

impl<W: Widget + FromDynWidget + ?Sized> Widget for Scroll<W> {
    type Action = masonry::core::NoAction;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if let PointerEvent::Move(update) = event
            && self.over
        {
            let at = ctx.local_position(update.current.position);
            let near = self.thumb().is_some_and(|thumb| {
                Rect::new(thumb.x0, 0.0, thumb.x1, self.view.height).contains(at)
            });
            if self.near != near {
                self.near = near;
                ctx.request_render();
            }
        }
        match event {
            PointerEvent::Scroll(PointerScrollEvent { delta, .. }) => {
                let scale = ctx.scale_factor();
                let line = PhysicalPosition {
                    x: LINE * scale,
                    y: LINE * scale,
                };
                let page = PhysicalPosition {
                    x: self.view.width * scale,
                    y: self.view.height * scale,
                };
                let LogicalPosition { y, .. } =
                    delta.to_pixel_delta(line, page).to_logical::<f64>(scale);
                if self.pan(ctx, -y) {
                    ctx.set_handled();
                }
            }
            // A press in the bar's strip takes the thumb where it is held, or brings it under
            // the pointer. Over an overlaid bar the press is the content's and comes up from it.
            PointerEvent::Down(down)
                if down.button == Some(PointerButton::Primary)
                    && (self.over || ctx.target() == ctx.widget_id()) =>
            {
                let at = ctx.local_position(down.state.position);
                if let Some(thumb) = self.thumb()
                    && at.x >= thumb.x0
                {
                    ctx.capture_pointer();
                    let held = thumb.y0 <= at.y && at.y < thumb.y1;
                    self.grab = Some(if held {
                        at.y - thumb.y0
                    } else {
                        thumb.height() / 2.0
                    });
                    if self.drag(at.y) {
                        ctx.request_compose();
                    }
                    ctx.request_render();
                    ctx.set_handled();
                }
            }
            PointerEvent::Move(update) if self.grab.is_some() => {
                let at = ctx.local_position(update.current.position);
                if self.drag(at.y) {
                    ctx.request_compose();
                    ctx.request_render();
                }
                ctx.set_handled();
            }
            PointerEvent::Up(_) | PointerEvent::Cancel(_) if self.grab.take().is_some() => {
                ctx.request_render();
            }
            _ => {}
        }
    }

    /// The text in the box says where its caret stands. The scroll asks for itself, so that one around
    /// it brings the whole box into view, and goes to the line as that request comes to it: the toolkit
    /// carries one rectangle up the tree and does not count what the scrolls on its way have moved.
    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        _source: WidgetId,
    ) {
        if let Some(caret) = action.downcast_ref::<Caret>() {
            let own = |y: f64| ctx.to_local(Point::new(caret.line.x0, y)).y + self.offset;
            self.line = Some((own(caret.line.y0), own(caret.line.y1)));
            ctx.request_scroll_to_this();
            ctx.set_handled();
        }
    }

    /// The keys a widget inside did not take scroll the column.
    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let TextEvent::Keyboard(key) = event else {
            return;
        };
        if !key.state.is_down() {
            return;
        }
        let Key::Named(named) = &key.key else { return };
        let moved = match named {
            NamedKey::PageDown => self.pan(ctx, self.view.height),
            NamedKey::PageUp => self.pan(ctx, -self.view.height),
            NamedKey::ArrowDown => self.pan(ctx, LINE),
            NamedKey::ArrowUp => self.pan(ctx, -LINE),
            NamedKey::Home => self.pan(ctx, -self.offset),
            NamedKey::End => self.pan(ctx, self.range() - self.offset),
            _ => false,
        };
        if moved {
            ctx.set_handled();
        }
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        let step = match event.data {
            Some(ActionData::ScrollUnit(ScrollUnit::Page)) => self.view.height,
            _ => LINE,
        };
        let delta = match event.action {
            Action::ScrollUp => -step,
            Action::ScrollDown => step,
            _ => return,
        };
        if self.pan(ctx, delta) {
            ctx.set_handled();
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::HoveredChanged(_) | Update::ActiveChanged(_) | Update::FocusChanged(_) => {
                ctx.request_render();
            }
            // No move tells that the pointer has left the box.
            Update::ChildHoveredChanged(false) if self.near => {
                self.near = false;
                ctx.request_render();
            }
            // A widget inside took the focus: bring it into view (its rectangle is in the
            // content's coordinates), its ring too.
            Update::RequestPanToChild(target) => {
                let around = (
                    (target.y0 - ring::ROOM).max(0.0),
                    (target.y1 + ring::ROOM).min(self.content),
                );
                let (top, bottom) = self.line.take().unwrap_or(around);
                let (start, view) = (self.offset, self.view.height);
                let held = (top <= start && start + view <= bottom)
                    || (start <= top && bottom <= start + view);
                if !held {
                    let length = view.min(bottom - top);
                    let to = if start >= top {
                        bottom - length
                    } else {
                        top + length - view
                    };
                    if self.set(to) {
                        ctx.request_compose();
                        ctx.request_render();
                    }
                }
            }
            _ => {}
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.child);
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
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let mut height = |ctx: &mut LayoutCtx<'_>, width: f64| {
            let cross = Some(width.px());
            let auto = LenDef::MaxContent;
            let length =
                ctx.compute_length(&mut self.child, auto, size.into(), Axis::Vertical, cross);
            length.get()
        };
        let wide = size.width.min(self.most);
        let full = height(ctx, wide);
        let shown = full > size.height;
        let (width, content) = if shown && !self.over {
            let width = (size.width - ROOM).max(0.0).min(self.most);
            // Narrower, a row may wrap and the content come out higher, or come out a little
            // lower (a picture keeps its proportions). `shown` was decided by `full`; the
            // `.max(full)` keeps the range from ending short of what made the bar show.
            (width, height(ctx, width).max(full))
        } else {
            (wide, full.max(size.height))
        };
        ctx.run_layout(&mut self.child, Size::new(width, content));
        ctx.place_child(&mut self.child, Point::ZERO);
        ctx.set_clip_path(size.to_rect());
        self.view = size;
        self.content = content;
        self.shown = shown;
        self.set(self.offset);
    }

    fn compose(&mut self, ctx: &mut ComposeCtx<'_>) {
        ctx.set_child_scroll_translation(&mut self.child, Vec2::new(0.0, -self.offset));
        let view = ctx
            .window_transform()
            .transform_rect_bbox(self.view.to_rect());
        let offset = self.offset;
        for (widget, told) in self.tell.into_iter().chain(self.dragged) {
            ctx.mutate_later(widget, move |widget| told(widget, view, offset));
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    /// The thumb over the content, a row's ground under an overlaid bar; under it the ring, where the
    /// box itself has the focus.
    fn post_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        if ctx.is_focus_target() {
            ring::draw(painter, self.view.to_rect());
        }
        let Some(strip) = self.thumb() else { return };
        let light = self.grab.is_some() || self.near || ctx.is_hovered();
        let width = if light { BAR } else { REST };
        let right = if light { strip.x1 } else { strip.x1 - 1.0 };
        let thumb = Rect::new(right - width, strip.y0, right, strip.y1);
        let color = if light { LIGHT } else { HAIRLINE };
        painter
            .fill(thumb.to_rounded_rect(width / 2.0), color)
            .draw();
    }

    fn accessibility_role(&self) -> Role {
        Role::ScrollView
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        node.set_clips_children();
        let range = self.range();
        if range > 1e-12 {
            node.set_scroll_y_min(0.0);
            node.set_scroll_y_max(range);
            node.set_scroll_y(self.offset);
            if self.offset > 1e-12 {
                node.add_action(Action::ScrollUp);
            }
            if self.offset + 1e-12 < range {
                node.add_action(Action::ScrollDown);
            }
        }
        node.set_orientation(masonry::accesskit::Orientation::Vertical);
        node.add_child_action(Action::ScrollIntoView);
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.push(self.child.id());
        ids
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Scroll", id = id.trace())
    }
}

/// The bar of the box `tag` is shown, and every text and field in the box ends left of it.
#[cfg(test)]
pub(crate) fn clear_of_bar<R: Widget, W: Widget + FromDynWidget>(
    harness: &masonry_testing::TestHarness<R>,
    tag: masonry::core::WidgetTag<Scroll<W>>,
) {
    use masonry::core::WidgetRef;
    use masonry::widgets::Label;

    use crate::widgets::text_edit::TextBox;

    fn right(widget: WidgetRef<'_, dyn Widget>) -> f64 {
        let text = widget.downcast::<Label>().is_some() || widget.downcast::<TextBox>().is_some();
        let own = text.then(|| widget.ctx().bounding_box().x1);
        let under = widget.children().into_iter().map(right);
        under.chain(own).fold(f64::NEG_INFINITY, f64::max)
    }
    let scroll = harness.get_widget(tag);
    let thumb = scroll.inner().thumb().expect("the bar is shown");
    let bar = scroll.ctx().window_transform().transform_rect_bbox(thumb);
    let content = scroll.children().into_iter().map(right);
    let right = content.fold(f64::NEG_INFINITY, f64::max);
    assert!(right.is_finite(), "no text in the box");
    assert!(
        right <= bar.x0,
        "a text ends at {right}, the bar begins at {}",
        bar.x0
    );
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use masonry::accesskit::{Node, Role};
    use masonry::core::{
        AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx,
        PropertiesRef, RegisterCtx, Widget, WidgetTag,
    };
    use masonry::imaging::Painter;
    use masonry::kurbo::{Axis, Size};
    use masonry::layout::{AsUnit, LenReq, Length};
    use masonry::theme::default_property_set;
    use masonry_testing::{TestHarness, TestHarnessParams};

    use super::{ROOM, Scroll};

    /// A row that wraps: `tall` high at `wide` or more across, `taller` below, counting its
    /// layouts.
    struct Row {
        wide: f64,
        tall: f64,
        taller: f64,
        layouts: Rc<Cell<usize>>,
    }

    impl Widget for Row {
        type Action = NoAction;

        fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

        fn measure(
            &mut self,
            _ctx: &mut MeasureCtx<'_>,
            _props: &PropertiesRef<'_>,
            axis: Axis,
            len_req: LenReq,
            cross_length: Option<Length>,
        ) -> Length {
            match (axis, len_req) {
                (Axis::Horizontal, LenReq::FitContent(space)) => space,
                (Axis::Vertical, _) if cross_length.is_some_and(|w| w.get() >= self.wide) => {
                    self.tall.px()
                }
                (Axis::Vertical, _) => self.taller.px(),
                _ => 0.0.px(),
            }
        }

        fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {
            self.layouts.set(self.layouts.get() + 1);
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
    }

    const BOX: WidgetTag<Scroll<Row>> = WidgetTag::named("scroll");
    const ROW: WidgetTag<Row> = WidgetTag::named("row");

    /// The row's size, whether the bar shows, and the row's layouts, in a box `width` ×
    /// `height`.
    fn laid_out(width: u32, height: u32) -> (Size, bool, usize) {
        let layouts = Rc::new(Cell::new(0));
        let row = Row {
            wide: f64::from(width),
            tall: 100.0,
            taller: 120.0,
            layouts: layouts.clone(),
        };
        let scroll = Scroll::new(NewWidget::new(row).with_tag(ROW));
        let mut params = TestHarnessParams::default();
        params.window_size = (width, height).into();
        let harness = TestHarness::create_with(
            default_property_set(),
            NewWidget::new(scroll).with_tag(BOX),
            params,
        );
        let size = harness.get_widget(ROW).ctx().border_box().size();
        let shown = harness.get_widget(BOX).inner().thumb().is_some();
        (size, shown, layouts.get())
    }

    /// a content that fits at the full width by one pixel shows no bar and
    /// keeps the full width; one pixel more shows it, the content narrower by the room and, a
    /// row wrapping, higher, and the bar stays: the layout settles in one pass.
    #[test]
    fn the_bar_shows_by_the_height_at_the_full_width() {
        let (size, shown, layouts) = laid_out(200, 100);
        assert_eq!((size, shown, layouts), (Size::new(200.0, 100.0), false, 1));

        let (size, shown, layouts) = laid_out(200, 99);
        assert_eq!(size, Size::new(200.0 - ROOM, 120.0), "narrower and higher");
        assert!(shown, "the bar stays");
        assert_eq!(layouts, 1, "one pass");

        let (size, shown, _) = laid_out(200, 150);
        assert_eq!(
            (size, shown),
            (Size::new(200.0, 150.0), false),
            "room to spare"
        );
    }
}
