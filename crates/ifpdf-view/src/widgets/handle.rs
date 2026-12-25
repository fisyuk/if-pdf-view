//! The draggable boundary of a panel: 4 logical pixels wide, a hairline in it. It says where the
//! pointer that pressed it goes; the frame moves it, so it holds no width and no place of its own.

use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, CursorIcon, EventCtx, LayoutCtx, MeasureCtx, PaintCtx, PointerButton,
    PointerEvent, PropertiesMut, PropertiesRef, QueryCtx, RegisterCtx, Widget, WidgetId,
};
use masonry::dpi::PhysicalPosition;
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use tracing::{Span, trace_span};

use crate::frame::{BOUNDARY, HAIRLINE};

/// What the pointer does with the boundary, with its x in the window: the boundary moves under it,
/// so a distance in the boundary's own coordinates would be wrong. The frame takes every one but a
/// [`Dragged::Released`] that leaves a new width: that one goes on to the window, once a drag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Dragged {
    Pressed(f64),
    Moved(f64),
    Released(f64),
    /// The system took the pointer away: the drag leaves nothing.
    Canceled,
}

/// The boundary; `line` is the hairline's x in it.
pub(crate) struct Handle {
    line: f64,
}

impl Handle {
    /// A boundary 4 wide.
    pub(crate) fn new(line: f64) -> Self {
        Handle { line }
    }
}

impl Widget for Handle {
    type Action = Dragged;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let x =
            |ctx: &EventCtx<'_>, at: PhysicalPosition<f64>| ctx.to_window(ctx.local_position(at)).x;
        let said = match event {
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                ctx.capture_pointer();
                Dragged::Pressed(x(ctx, e.state.position))
            }
            _ if !ctx.is_pointer_capture_target() => return,
            // Let go where no window heard of it: the toolkit still holds the pointer for the boundary.
            PointerEvent::Move(e) if !e.current.buttons.contains(PointerButton::Primary) => {
                ctx.release_pointer();
                Dragged::Canceled
            }
            PointerEvent::Move(e) => Dragged::Moved(x(ctx, e.current.position)),
            PointerEvent::Up(e) => Dragged::Released(x(ctx, e.state.position)),
            PointerEvent::Cancel(_) => Dragged::Canceled,
            _ => return,
        };
        ctx.submit_action::<Dragged>(said);
        ctx.set_handled();
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Horizontal, _) => BOUNDARY.px(),
            (Axis::Vertical, LenReq::FitContent(space)) => space,
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let height = ctx.content_box().height();
        let line = Line::new((self.line, 0.0), (self.line, height));
        painter.stroke(line, &Stroke::new(1.0), HAIRLINE).draw();
    }

    fn get_cursor(&self, _ctx: &QueryCtx<'_>, _pos: Point) -> CursorIcon {
        CursorIcon::EwResize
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
        trace_span!("Handle", id = id.trace())
    }
}
