//! Two widgets on one line: the first at its own width at the
//! left, the second to the right edge, or of a close pair [`CLOSE`] after the first and of two
//! beside each other [`GAP`] after it, the lower of the two at the middle of the other; where the
//! second would be cut or come nearer than [`GAP`], it stands [`GAP`] under the first, each as wide
//! as the line. A first with a least width gives way down to that before the second goes under it.
//!

use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx, PropertiesRef,
    RegisterCtx, Widget, WidgetId, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use tracing::{Span, trace_span};

use crate::look::size::{GAP_LARGE, GAP_SMALL};

/// Between the two, across and down.
pub const GAP: f64 = GAP_SMALL;
/// Between the two of a close pair on one line: a button and the words about it, a label and
/// its value.
const CLOSE: f64 = GAP_LARGE;

pub struct Pair {
    first: WidgetPod<dyn Widget>,
    second: WidgetPod<dyn Widget>,
    /// Where the second stands after the first on one line; `None`: at the right edge.
    after: Option<f64>,
    /// The width down to which the first gives way on one line, if it does.
    least: Option<f64>,
}

/// The widths the two take where nothing cuts them.
macro_rules! whole {
    ($pair:expr, $ctx:expr) => {
        [&mut $pair.first, &mut $pair.second].map(|pod| {
            let whole = LenDef::MaxContent;
            let width = $ctx.compute_length(pod, whole, LayoutSize::NONE, Axis::Horizontal, None);
            width.get()
        })
    };
}

impl Pair {
    pub fn new(first: NewWidget<dyn Widget>, second: NewWidget<dyn Widget>) -> Pair {
        Pair {
            first: first.to_pod(),
            second: second.to_pod(),
            after: None,
            least: None,
        }
    }

    /// The first gives way to the second on one line down to `least`, cut there.
    pub fn least(self, least: f64) -> Pair {
        Pair {
            least: Some(least),
            ..self
        }
    }

    /// The second [`CLOSE`] after the first, both in the middle of the line.
    pub fn close(self) -> Pair {
        Pair {
            after: Some(CLOSE),
            ..self
        }
    }

    /// The second [`GAP`] after the first, as buttons side by side stand.
    pub fn beside(self) -> Pair {
        Pair {
            after: Some(GAP),
            ..self
        }
    }

    /// The least between the two on one line.
    fn gap(&self) -> f64 {
        self.after.unwrap_or(GAP)
    }

    /// Whether the two, `first` and `second` wide where nothing cuts them, stand on one line of
    /// `width`.
    fn one(&self, first: f64, second: f64, width: f64) -> bool {
        first.min(self.least.unwrap_or(first)) + self.gap() + second <= width
    }
}

impl Widget for Pair {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.first);
        ctx.register_child(&mut self.second);
    }

    /// All the width there is: the second stands by the right edge.
    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        // The least of the two, not all they take: a choice's long value widens no list the pair
        // stands in.
        if (axis, len_req) == (Axis::Horizontal, LenReq::MinContent) {
            let [first, second] = [&mut self.first, &mut self.second].map(|pod| {
                ctx.compute_length(pod, LenDef::MinContent, LayoutSize::NONE, axis, None)
                    .get()
            });
            return first.max(second).px();
        }
        let [first, second] = whole!(self, ctx);
        if axis == Axis::Horizontal {
            return match len_req {
                LenReq::FitContent(space) => space,
                _ => (first + self.gap() + second).px(),
            };
        }
        let width = cross_length.map_or(f64::INFINITY, |width| width.get());
        let [a, b] = [&mut self.first, &mut self.second].map(|pod| {
            let (auto, none) = (LenDef::MaxContent, LayoutSize::NONE);
            ctx.compute_length(pod, auto, none, axis, cross_length)
                .get()
        });
        if self.one(first, second, width) {
            a.max(b).px()
        } else {
            (a + GAP + b).px()
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let [first, second] = whole!(self, ctx);
        let (gap, after) = (self.gap(), self.after);
        let one = self.one(first, second, size.width);
        let first = match one {
            true => first.min(size.width - gap - second),
            false => first,
        };
        let mut y = 0.0;
        for (pod, width, right) in [
            (&mut self.first, first, false),
            (&mut self.second, second, true),
        ] {
            let room = if one { width } else { size.width };
            // Its own height at the width it stands in, as `measure` takes it: fitted into the
            // pair's whole height a widget would take all of it, and the second one would stand
            // under that.
            let (auto, none) = (LenDef::MaxContent, LayoutSize::NONE);
            let height = ctx.compute_length(pod, auto, none, Axis::Vertical, Some(room.px()));
            let height = height.get();
            ctx.run_layout(pod, Size::new(room, height));
            let x = match (one && right, after) {
                (true, Some(_)) => first + gap,
                (true, None) => size.width - width,
                (false, _) => 0.0,
            };
            // On one line the lower of the two stands at the middle of the other.
            let top = if one {
                ((size.height - height) / 2.0).max(0.0).round()
            } else {
                y
            };
            ctx.place_child(pod, Point::new(x, top));
            if !one {
                y += height + GAP;
            }
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.first.id(), self.second.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Pair", id = id.trace())
    }
}
