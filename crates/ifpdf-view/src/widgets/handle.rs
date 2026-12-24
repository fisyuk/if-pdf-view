//! The draggable boundary of a panel: 4 logical pixels wide, a hairline in it; a drag reports
//! the distance moved at its release.

use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, CursorIcon, EventCtx, LayoutCtx, MeasureCtx, PaintCtx, PointerButton,
    PointerEvent, PropertiesMut, PropertiesRef, QueryCtx, RegisterCtx, Widget, WidgetId,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use tracing::{Span, trace_span};

use crate::frame::{BOUNDARY, HAIRLINE};

/// The boundary was dragged by `0` logical pixels to the right (below 0: to the left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dragged(pub f64);

/// The boundary; `line` is the hairline's x in it.
pub(crate) struct Handle {
    line: f64,
    start: Option<f64>,
    last: f64,
}

impl Handle {
    /// A boundary 4 wide.
    pub(crate) fn new(line: f64) -> Self {
        Handle {
            line,
            start: None,
            last: 0.0,
        }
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
        match event {
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                ctx.capture_pointer();
                let x = ctx.local_position(e.state.position).x;
                self.start = Some(x);
                self.last = x;
                ctx.set_handled();
            }
            PointerEvent::Move(e) if self.start.is_some() => {
                self.last = ctx.local_position(e.current.position).x;
                ctx.set_handled();
            }
            PointerEvent::Up(e) => {
                if let Some(start) = self.start.take() {
                    let x = ctx.local_position(e.state.position).x;
                    ctx.submit_action::<Dragged>(Dragged(x - start));
                    ctx.set_handled();
                }
            }
            PointerEvent::Cancel(_) => self.start = None,
            _ => {}
        }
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
