//! The name of a list's row and, under it, a line that says more: two lines of text high, with one line
//! too, which then stands at the middle, so that the rows of one list are alike.

use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx, PropertiesRef,
    RegisterCtx, Widget, WidgetId, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use tracing::{Span, trace_span};

use crate::elided::Elided;
use crate::look::size::TEXT_LINE;

/// How high it is.
pub const HIGH: f64 = 2.0 * TEXT_LINE;

pub struct TwoLines {
    name: WidgetPod<Elided>,
    more: Option<WidgetPod<Elided>>,
}

impl TwoLines {
    pub fn new(name: NewWidget<Elided>, more: Option<NewWidget<Elided>>) -> TwoLines {
        TwoLines {
            name: name.to_pod(),
            more: more.map(NewWidget::to_pod),
        }
    }

    fn lines(&mut self) -> impl Iterator<Item = &mut WidgetPod<Elided>> {
        std::iter::once(&mut self.name).chain(&mut self.more)
    }
}

impl Widget for TwoLines {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for line in self.lines() {
            ctx.register_child(line);
        }
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        if axis == Axis::Vertical {
            return HIGH.px();
        }
        let (auto, none) = (LenDef::from(len_req), LayoutSize::NONE);
        let wide = self.lines().map(|line| {
            let own = ctx.compute_length(line, auto, none, axis, None);
            own.get()
        });
        wide.fold(0.0, f64::max).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let count = self.lines().count() as f64;
        let top = ((size.height - count * TEXT_LINE) / 2.0).max(0.0).round();
        for (at, line) in self.lines().enumerate() {
            ctx.run_layout(line, Size::new(size.width, TEXT_LINE));
            ctx.place_child(line, Point::new(0.0, top + at as f64 * TEXT_LINE));
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        let more = self.more.iter().map(WidgetPod::id);
        std::iter::once(self.name.id()).chain(more).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("TwoLines", id = id.trace())
    }
}
