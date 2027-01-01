//! The mark of an ink's kind right of its name: a box of
//! 24 × 24 in the row, the mark 16 × 16 in it at (2, 4), 1-px lines in the row's text color.
//! Opaque: an outlined square 10 × 10 at (0, 6), a filled one at (6, 0) over it; Semi-opaque:
//! the same, the upper one filled at half strength and outlined; Technical: a
//! square 14 × 14 at (1, 1) outlined in dashes 3 on, 2 off; Varnish: that square outlined, filled
//! with the text color at 25 %, a band 3 wide in the panel's background from its lower left to
//! its upper right corner (the sheen); Normal: nothing. Its tooltip is its accessible
//! description, as a row's.

use ifpdf_ui::look;
use ifpdf_view_commands::ShownKind;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, PaintCtx, PropertiesRef, RegisterCtx, Widget,
    WidgetId,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Rect, Size, Stroke, Vec2};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use super::icon::INK;

/// The mark's box in the row, and the mark's place in the box.
const BOX: f64 = look::size::ROW;
const AT: Vec2 = Vec2::new(2.0, look::size::middle(BOX, 16.0));
/// The side panel's background: the varnish's sheen.
const PANEL: Color = look::color::GROUND;

pub(crate) struct KindMark {
    kind: ShownKind,
    tooltip: String,
}

impl KindMark {
    pub(crate) fn new(kind: ShownKind, tooltip: String) -> Self {
        KindMark { kind, tooltip }
    }
}

impl Widget for KindMark {
    type Action = ();

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        BOX.px()
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        // A 1-px line on the pixel grid: the rectangle's edges at half pixels.
        let square = |x: f64, y: f64, side: f64| Rect::new(x, y, x + side, y + side) + AT;
        let line = |rect: Rect| rect.inset(-0.5);
        let one = Stroke::new(1.0);
        match self.kind {
            ShownKind::Normal => {}
            ShownKind::Opaque => {
                painter
                    .stroke(line(square(0.0, 6.0, 10.0)), &one, INK)
                    .draw();
                painter.fill(square(6.0, 0.0, 10.0), INK).draw();
            }
            ShownKind::SemiOpaque => {
                painter
                    .stroke(line(square(0.0, 6.0, 10.0)), &one, INK)
                    .draw();
                let upper = square(6.0, 0.0, 10.0);
                painter.fill(upper, INK.with_alpha(0.5)).draw();
                painter.stroke(line(upper), &one, INK).draw();
            }
            ShownKind::Technical => {
                let dashed = Stroke::new(1.0).with_dashes(0.0, [3.0, 2.0]);
                painter
                    .stroke(line(square(1.0, 1.0, 14.0)), &dashed, INK)
                    .draw();
            }
            ShownKind::Varnish => {
                let area = square(1.0, 1.0, 14.0);
                painter.fill(area, INK.with_alpha(0.25)).draw();
                let sheen = Line::new((area.x0, area.y1), (area.x1, area.y0));
                painter.stroke(sheen, &Stroke::new(3.0), PANEL).draw();
                painter.stroke(line(area), &one, INK).draw();
            }
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Image
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        node.set_description(self.tooltip.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("KindMark", id = id.trace())
    }
}
