//! Rows the user reorders by dragging: a column of rows of
//! 24, each named by its key. A primary press on a row (a Control-press goes on: on macOS it is a
//! right click) moved more than 4 px vertically drags it: the row follows the pointer at half
//! opacity, a 2-px line marks the gap nearest the pointer, above the first row the first gap,
//! below the last the last. The release says [`Dropped`], the place the row takes after its
//! removal, and where it was let go; the section's [`DropArea`] lets it go on only when let go
//! inside the section, and the frame only inside the side panel. The same place says nothing.
//! Escape cancels a drag and goes no further; a drag's end gives the focus back. A press on a
//! swatch leaves it the pointer it captured, so its click still opens the picker; its moves and
//! a dragged release come here as they bubble.

use masonry::accesskit::{Node, Role};
use masonry::core::keyboard::{Key, KeyState, NamedKey};
use masonry::core::{
    AccessCtx, ActionCtx, ChildrenIds, ErasedAction, EventCtx, LayoutCtx, MeasureCtx, NewWidget,
    NoAction, PaintCtx, PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx,
    TextEvent, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use super::icon::CURRENT;
use super::ink_row::ROW;

/// The vertical move that makes a press a drag, logical pixels.
pub(crate) const THRESHOLD: f64 = 4.0;
/// The side panel's background at half opacity: laid over the dragged row.
const HALF: Color = Color::from_rgba8(0x29, 0x29, 0x29, 0x80);

/// A row let go at a new place: its key, its place after its removal (1-based), the release
/// point in the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Dropped {
    pub key: String,
    pub to: usize,
    pub at: Point,
}

/// A press on a row: the row, the pointer's local y at the press and its distance from the row's
/// top.
#[derive(Clone, Copy)]
struct Press {
    row: usize,
    y: f64,
    grab: f64,
}

pub(crate) struct Sortable {
    rows: Vec<WidgetPod<dyn Widget>>,
    keys: Vec<String>,
    /// Widgets that capture the pointer themselves (the swatches).
    capturing: Vec<WidgetId>,
    press: Option<Press>,
    /// The pointer's local y while a drag goes on.
    drag: Option<f64>,
    /// An Escape canceled a drag: its release is taken too.
    escaped: bool,
}

/// The place (1-based) a row taken from `from` (0-based) takes when let go at local `y` among
/// `count` rows: the gap nearest `y`, counted after the row's removal.
pub(crate) fn place(from: usize, y: f64, count: usize) -> usize {
    let gap = (y / ROW).round().clamp(0.0, count as f64) as usize;
    if gap <= from { gap + 1 } else { gap }
}

impl Sortable {
    pub(crate) fn new(
        rows: Vec<NewWidget<dyn Widget>>,
        keys: Vec<String>,
        capturing: Vec<WidgetId>,
    ) -> Self {
        Sortable {
            rows: rows.into_iter().map(NewWidget::to_pod).collect(),
            keys,
            capturing,
            press: None,
            drag: None,
            escaped: false,
        }
    }

    /// The press or the drag ended: every row back in its place; whether a drag ran.
    fn stop(&mut self, ctx: &mut EventCtx<'_>) -> bool {
        self.press = None;
        let ran = self.drag.take().is_some();
        if ran {
            ctx.request_layout();
        }
        ran
    }

    /// The press or the drag ended; a drag gives back the focus it took.
    fn end(&mut self, ctx: &mut EventCtx<'_>) {
        if self.stop(ctx) && ctx.has_focus_target() {
            ctx.resign_focus();
        }
    }
}

impl Widget for Sortable {
    type Action = Dropped;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(e)
                if e.button == Some(PointerButton::Primary) && !e.state.modifiers.ctrl() =>
            {
                self.end(ctx);
                let at = ctx.local_position(e.state.position);
                let row = (at.y / ROW).floor();
                if row >= 0.0 && (row as usize) < self.rows.len() {
                    self.press = Some(Press {
                        row: row as usize,
                        y: at.y,
                        grab: at.y - row * ROW,
                    });
                    if !self.capturing.contains(&ctx.target()) {
                        ctx.capture_pointer();
                    }
                }
                ctx.set_handled();
            }
            PointerEvent::Move(e) => {
                let Some(press) = self.press else {
                    return;
                };
                if !e.current.buttons.contains(PointerButton::Primary) {
                    self.end(ctx);
                    return;
                }
                let y = ctx.local_position(e.current.position).y;
                if self.drag.is_none() && (y - press.y).abs() > THRESHOLD {
                    ctx.request_focus();
                }
                if self.drag.is_some() || (y - press.y).abs() > THRESHOLD {
                    self.drag = Some(y);
                    ctx.request_layout();
                    ctx.set_handled();
                }
            }
            PointerEvent::Up(e) => {
                let (Some(press), Some(_)) = (self.press, self.drag) else {
                    self.press = None;
                    return;
                };
                let at = ctx.local_position(e.state.position);
                let to = place(press.row, at.y, self.rows.len());
                if to != press.row + 1
                    && let Some(key) = self.keys.get(press.row)
                {
                    ctx.submit_action::<Dropped>(Dropped {
                        key: key.clone(),
                        to,
                        at: ctx.to_window(at),
                    });
                }
                self.end(ctx);
                ctx.set_handled();
            }
            PointerEvent::Cancel(_) => self.end(ctx),
            _ => {}
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let TextEvent::Keyboard(key) = event else {
            return;
        };
        if key.key != Key::Named(NamedKey::Escape) {
            return;
        }
        // The drag canceled; Escape goes no further (no `view.draw.stop`), its release neither:
        // the focus is given back at the release.
        match key.state {
            KeyState::Down if self.drag.is_some() => {
                self.stop(ctx);
                self.escaped = true;
                ctx.set_handled();
            }
            KeyState::Up if self.escaped => {
                self.escaped = false;
                ctx.resign_focus();
                ctx.set_handled();
            }
            _ => {}
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for row in &mut self.rows {
            ctx.register_child(row);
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
            (Axis::Vertical, _) => (ROW * self.rows.len() as f64).px(),
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let dragged = self.press.filter(|_| self.drag.is_some());
        for (index, row) in self.rows.iter_mut().enumerate() {
            ctx.run_layout(row, Size::new(size.width, ROW));
            let y = match (dragged, self.drag) {
                (Some(press), Some(at)) if press.row == index => at - press.grab,
                _ => ROW * index as f64,
            };
            ctx.place_child(row, Point::new(0.0, y));
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn post_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let (Some(press), Some(at)) = (self.press, self.drag) else {
            return;
        };
        let width = ctx.content_box().width();
        let top = at - press.grab;
        painter
            .fill(Rect::new(0.0, top, width, top + ROW), HALF)
            .draw();
        let gap = (at / ROW).round().clamp(0.0, self.rows.len() as f64) * ROW;
        painter
            .fill(Rect::new(0.0, gap - 1.0, width, gap + 1.0), CURRENT)
            .draw();
    }

    fn accessibility_role(&self) -> Role {
        Role::List
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.extend(self.rows.iter().map(WidgetPod::id));
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Sortable", id = id.trace())
    }
}

/// The section around a sortable list: a
/// [`Dropped`] let go outside it goes no further, so the drag is canceled with no command.
pub(crate) struct DropArea {
    child: WidgetPod<dyn Widget>,
}

impl DropArea {
    pub(crate) fn new(child: NewWidget<impl Widget + ?Sized>) -> Self {
        DropArea {
            child: child.erased().to_pod(),
        }
    }

    pub(crate) fn child_mut<'t>(this: &'t mut WidgetMut<'_, Self>) -> WidgetMut<'t, dyn Widget> {
        this.ctx.get_mut(&mut this.widget.child)
    }
}

impl Widget for DropArea {
    type Action = NoAction;

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        _source: WidgetId,
    ) {
        if let Some(dropped) = action.downcast_ref::<Dropped>()
            && !ctx.border_box().contains(ctx.to_local(dropped.at))
        {
            ctx.set_handled();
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
        _len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        ctx.redirect_measurement(&mut self.child, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.child, size);
        ctx.place_child(&mut self.child, Point::ORIGIN);
        ctx.derive_baselines(&self.child);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.child.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("DropArea", id = id.trace())
    }
}
