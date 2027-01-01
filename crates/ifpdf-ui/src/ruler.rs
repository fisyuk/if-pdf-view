//! The line of Settings › View that a ruler is held to: a
//! hairline across, an end mark at each end with their centers `length` logical pixels apart, and
//! the length's caption under its middle. It starts at the column of the form's values, or stands
//! in the form's middle.

use crate::look;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, PaintCtx, PropertiesRef, RegisterCtx,
    Widget, WidgetId, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use super::elided::Elided;

/// The marks' height, the line's and the marks' width, and the gap above the caption.
const MARK: f64 = 12.0;
const STROKE: f64 = look::size::LINE.get();
const GAP: f64 = look::size::GAP_SMALL;
/// The line's color: the form's text.
const LINE: Color = look::color::SCALE;

pub struct Ruler {
    /// The centers of the end marks apart, logical pixels.
    length: f64,
    /// Where the column of the values starts, and the room for a line it is asked for.
    column: f64,
    room: f64,
    /// The line's left edge at the last layout.
    at: f64,
    caption: WidgetPod<Elided>,
}

impl Ruler {
    pub fn new(length: f64, column: f64, room: f64, caption: NewWidget<Elided>) -> Ruler {
        Ruler {
            length: if length.is_finite() {
                length.max(0.0)
            } else {
                0.0
            },
            column,
            room,
            at: 0.0,
            caption: caption.to_pod(),
        }
    }

    /// The end marks' centers from the widget's left edge, logical pixels.
    pub fn marks(&self) -> [f64; 2] {
        let first = self.at + STROKE / 2.0;
        [first, first + self.length]
    }
}

impl Widget for Ruler {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.caption);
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
            Axis::Horizontal => match len_req {
                LenReq::FitContent(space) => space.get().max(self.length + STROKE).px(),
                _ => (self.length + STROKE).px(),
            },
            Axis::Vertical => {
                let caption = ctx.compute_length(
                    &mut self.caption,
                    LenDef::MaxContent,
                    LayoutSize::NONE,
                    Axis::Vertical,
                    None,
                );
                (MARK + GAP + caption.get()).px()
            }
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        self.at = if self.column + self.room + STROKE <= size.width {
            self.column
        } else {
            ((size.width - self.length - STROKE) / 2.0).max(0.0)
        };
        let pod = &mut self.caption;
        let width = ctx
            .compute_length(
                pod,
                LenDef::MaxContent,
                LayoutSize::NONE,
                Axis::Horizontal,
                None,
            )
            .get()
            .min(size.width);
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
        let middle = self.at + (STROKE + self.length) / 2.0;
        let left = (middle - width / 2.0).min(size.width - width).max(0.0);
        ctx.place_child(pod, Point::new(left, MARK + GAP));
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let stroke = Stroke::new(STROKE);
        let [left, right] = self.marks();
        let y = MARK / 2.0;
        let line = Line::new(Point::new(left, y), Point::new(right, y));
        painter.stroke(line, &stroke, LINE).draw();
        for x in [left, right] {
            let mark = Line::new(Point::new(x, 0.0), Point::new(x, MARK));
            painter.stroke(mark, &stroke, LINE).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Image
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        _node: &mut Node,
    ) {
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.caption.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Ruler", id = id.trace())
    }
}
