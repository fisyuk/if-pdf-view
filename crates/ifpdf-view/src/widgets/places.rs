//! The buttons under an open row that leads to places:
//! Previous, the count and Next, the zoom button at the left, the worded ones at the right edge. Where
//! the line is short the worded ones go to a second one together, at the right edge still, and on to
//! further lines where that one is full. The count has the width of its widest value, so that Next stays
//! under a resting pointer from "9 of 28" to "10 of 28".

use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx, PropertiesRef,
    RegisterCtx, Widget, WidgetId, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use tracing::{Span, trace_span};

use super::elided::{Elided, TextCtx, widest};
use super::icon::IconButton;
use super::pair::GAP;

/// The side of an icon button and the height of a line.
const LINE: f64 = 24.0;

/// The turn: Previous, the count and Next, with the texts none of the count's is wider than.
pub(crate) struct TurnButtons {
    pub previous: NewWidget<IconButton>,
    pub count: NewWidget<Elided>,
    pub widest: Vec<String>,
    pub next: NewWidget<IconButton>,
}

struct Turn {
    previous: WidgetPod<IconButton>,
    count: WidgetPod<Elided>,
    widest: Vec<String>,
    next: WidgetPod<IconButton>,
}

pub(crate) struct Places {
    turn: Option<Turn>,
    zoom: WidgetPod<IconButton>,
    right: Vec<WidgetPod<dyn Widget>>,
}

impl Places {
    pub(crate) fn new(
        turn: Option<TurnButtons>,
        zoom: NewWidget<IconButton>,
        right: Vec<NewWidget<dyn Widget>>,
    ) -> Places {
        Places {
            turn: turn.map(|turn| Turn {
                previous: turn.previous.to_pod(),
                count: turn.count.to_pod(),
                widest: turn.widest,
                next: turn.next.to_pod(),
            }),
            zoom: zoom.to_pod(),
            right: right.into_iter().map(NewWidget::to_pod).collect(),
        }
    }

    /// The width of the count's place; 0 with one place.
    fn count(&self, ctx: &mut impl TextCtx) -> f64 {
        (self.turn.as_ref()).map_or(0.0, |turn| widest(ctx, &turn.widest).ceil())
    }

    /// The width of what stands at the left, the count's place `count` wide.
    fn left(&self, count: f64) -> f64 {
        match self.turn {
            Some(_) => 3.0 * (LINE + GAP) + count,
            None => LINE,
        }
    }
}

/// The lines of the worded buttons, each `widths` wide, in `width` beside what stands `left` wide:
/// whether the first line is the left one's, and the buttons of each line.
fn lines(widths: &[f64], left: f64, width: f64) -> (bool, Vec<Vec<usize>>) {
    let all: f64 = widths.iter().map(|own| GAP + own).sum();
    if left + all <= width {
        return (true, vec![(0..widths.len()).collect()]);
    }
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut taken = f64::INFINITY;
    for (index, own) in widths.iter().enumerate() {
        match lines.last_mut() {
            Some(line) if taken + GAP + own <= width => {
                line.push(index);
                taken += GAP + own;
            }
            _ => {
                lines.push(vec![index]);
                taken = *own;
            }
        }
    }
    (false, lines)
}

/// The widths the worded buttons take where nothing cuts them.
macro_rules! whole {
    ($places:expr, $ctx:expr) => {
        ($places.right.iter_mut())
            .map(|pod| {
                let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
                $ctx.compute_length(pod, whole, none, Axis::Horizontal, None)
                    .get()
            })
            .collect::<Vec<f64>>()
    };
}

impl Widget for Places {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        if let Some(turn) = &mut self.turn {
            ctx.register_child(&mut turn.previous);
            ctx.register_child(&mut turn.count);
            ctx.register_child(&mut turn.next);
        }
        ctx.register_child(&mut self.zoom);
        for button in &mut self.right {
            ctx.register_child(button);
        }
    }

    /// All the width there is: the worded buttons stand by the right edge.
    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let count = self.count(ctx);
        let left = self.left(count);
        let widths = whole!(self, ctx);
        if axis == Axis::Horizontal {
            return match len_req {
                LenReq::MinContent => left.px(),
                LenReq::MaxContent => (left + widths.iter().map(|own| GAP + own).sum::<f64>()).px(),
                LenReq::FitContent(space) => space,
            };
        }
        let width = cross_length.map_or(f64::INFINITY, |width| width.get());
        let (beside, lines) = lines(&widths, left, width);
        let under = lines.len() - usize::from(beside);
        (LINE + under as f64 * (GAP + LINE)).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let count = self.count(ctx);
        let left = self.left(count);
        let widths = whole!(self, ctx);
        let (beside, lines) = lines(&widths, left, size.width);

        let square = Size::new(LINE, LINE);
        let mut x = 0.0;
        if let Some(turn) = &mut self.turn {
            ctx.run_layout(&mut turn.previous, square);
            ctx.place_child(&mut turn.previous, Point::ZERO);
            x += LINE + GAP;
            let own = |axis, ctx: &mut LayoutCtx<'_>, pod: &mut WidgetPod<Elided>| {
                let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
                ctx.compute_length(pod, whole, none, axis, None).get()
            };
            let wide = own(Axis::Horizontal, ctx, &mut turn.count).min(count);
            let high = own(Axis::Vertical, ctx, &mut turn.count);
            ctx.run_layout(&mut turn.count, Size::new(wide, high));
            let at = Point::new(
                x + ((count - wide) / 2.0).round(),
                ((LINE - high) / 2.0).round(),
            );
            ctx.place_child(&mut turn.count, at);
            x += count + GAP;
            ctx.run_layout(&mut turn.next, square);
            ctx.place_child(&mut turn.next, Point::new(x, 0.0));
            x += LINE + GAP;
        }
        ctx.run_layout(&mut self.zoom, square);
        ctx.place_child(&mut self.zoom, Point::new(x, 0.0));

        for (index, line) in lines.iter().enumerate() {
            let y = (index + usize::from(!beside)) as f64 * (LINE + GAP);
            let wide = |at: &usize| widths.get(*at).copied().unwrap_or(0.0).min(size.width);
            let gaps = GAP * line.len().saturating_sub(1) as f64;
            let mut x = size.width - gaps - line.iter().map(wide).sum::<f64>();
            for at in line {
                if let Some(button) = self.right.get_mut(*at) {
                    ctx.run_layout(button, Size::new(wide(at), LINE));
                    ctx.place_child(button, Point::new(x, y));
                    x += wide(at) + GAP;
                }
            }
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        let turn = (self.turn.iter())
            .flat_map(|turn| [turn.previous.id(), turn.count.id(), turn.next.id()]);
        (turn.chain([self.zoom.id()]))
            .chain(self.right.iter().map(WidgetPod::id))
            .collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Places", id = id.trace())
    }
}
