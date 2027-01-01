//! The buttons under an open row that leads to places:
//! Previous, the count and Next, the zoom button at the left, the worded ones at the right edge, and at
//! the right edge of the first line, always, the icon button Copy, the worded ones before it.
//! Where the line is short the worded ones go to a second one together, at the right edge still, and on
//! to further lines where that one is full. The count has the width of its widest value, so that Next stays
//! under a resting pointer from "9 of 28" to "10 of 28".
//!
//! In a narrow panel the icon buttons keep one line: the row's indent goes first, then the gaps, and
//! then the count's place gives way to the clear edges of its neighbors.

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
use crate::look::size::{ICON, ROW};

/// The side of an icon button and the height of a line.
const LINE: f64 = ROW;
/// What the count may take of the clear edges of Previous and Next together: half of what their
/// icons leave.
const EDGES: f64 = (LINE - ICON) / 2.0;

/// The turn: Previous, the count and Next, with the texts none of the count's is wider than.
pub struct TurnButtons {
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

pub struct Places {
    /// From the left, where the line has room for it.
    indent: f64,
    turn: Option<Turn>,
    zoom: WidgetPod<IconButton>,
    right: Vec<WidgetPod<dyn Widget>>,
    copy: Option<WidgetPod<IconButton>>,
}

impl Places {
    pub fn new(
        indent: f64,
        turn: Option<TurnButtons>,
        zoom: NewWidget<IconButton>,
        right: Vec<NewWidget<dyn Widget>>,
        copy: Option<NewWidget<IconButton>>,
    ) -> Places {
        Places {
            indent,
            turn: turn.map(|turn| Turn {
                previous: turn.previous.to_pod(),
                count: turn.count.to_pod(),
                widest: turn.widest,
                next: turn.next.to_pod(),
            }),
            zoom: zoom.to_pod(),
            right: right.into_iter().map(NewWidget::to_pod).collect(),
            copy: copy.map(NewWidget::to_pod),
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

    /// What Copy takes of the first line, its gap with it.
    fn end(&self) -> f64 {
        self.copy.as_ref().map_or(0.0, |_| GAP + LINE)
    }

    /// The indent, the gap and the count's place of the first line, `width` wide with the indent,
    /// where the count would be `count` wide.
    fn fitted(&self, count: f64, width: f64) -> (f64, f64, f64) {
        let gaps = 3.0 * f64::from(u8::from(self.turn.is_some()))
            + f64::from(u8::from(self.copy.is_some()));
        let free = width - self.left(count) - self.end();
        let indent = free.clamp(0.0, self.indent);
        if free >= 0.0 || gaps == 0.0 {
            return (indent, GAP, count);
        }
        let gap = (GAP + (free / gaps).floor()).max(0.0);
        let over = (-free - (GAP - gap) * gaps).max(0.0);
        (indent, gap, (count - over).max(0.0))
    }
}

/// The lines of the worded buttons, each `widths` wide, in `width`, the first line having `left` at its
/// left and `end` at its right: whether the worded ones are on it, and the buttons of each line.
fn lines(widths: &[f64], left: f64, end: f64, width: f64) -> (bool, Vec<Vec<usize>>) {
    let all: f64 = widths.iter().map(|own| GAP + own).sum();
    if left + all + end <= width {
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
        if let Some(copy) = &mut self.copy {
            ctx.register_child(copy);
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
        let end = self.end();
        let widths = whole!(self, ctx);
        if axis == Axis::Horizontal {
            return match len_req {
                // The buttons alone: a narrow list is not made wider for the count (`fitted`).
                LenReq::MinContent => {
                    let buttons = if self.turn.is_some() { 3.0 } else { 1.0 };
                    (buttons * LINE + if self.copy.is_some() { LINE } else { 0.0 }).px()
                }
                LenReq::MaxContent => {
                    let all = widths.iter().map(|own| GAP + own).sum::<f64>();
                    (self.indent + left + all + end).px()
                }
                LenReq::FitContent(space) => space,
            };
        }
        let width = cross_length.map_or(f64::INFINITY, |width| width.get());
        let (beside, lines) = lines(&widths, left, end, width - self.indent);
        let under = lines.len() - usize::from(beside);
        (LINE + under as f64 * (GAP + LINE)).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let count = self.count(ctx);
        let left = self.left(count);
        let end = self.end();
        let widths = whole!(self, ctx);
        let (beside, lines) = lines(&widths, left, end, size.width - self.indent);
        let (indent, gap, place) = self.fitted(count, size.width);

        let square = Size::new(LINE, LINE);
        let mut x = indent;
        if let Some(turn) = &mut self.turn {
            ctx.run_layout(&mut turn.previous, square);
            ctx.place_child(&mut turn.previous, Point::new(x, 0.0));
            x += LINE + gap;
            let own = |axis, ctx: &mut LayoutCtx<'_>, pod: &mut WidgetPod<Elided>| {
                let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
                ctx.compute_length(pod, whole, none, axis, None).get()
            };
            let wide = own(Axis::Horizontal, ctx, &mut turn.count).min(place + EDGES);
            let high = own(Axis::Vertical, ctx, &mut turn.count);
            ctx.run_layout(&mut turn.count, Size::new(wide, high));
            let at = Point::new(
                x + ((place - wide) / 2.0).round(),
                ((LINE - high) / 2.0).round(),
            );
            ctx.place_child(&mut turn.count, at);
            x += place + gap;
            ctx.run_layout(&mut turn.next, square);
            ctx.place_child(&mut turn.next, Point::new(x, 0.0));
            x += LINE + gap;
        }
        ctx.run_layout(&mut self.zoom, square);
        ctx.place_child(&mut self.zoom, Point::new(x, 0.0));
        if let Some(copy) = &mut self.copy {
            ctx.run_layout(copy, square);
            ctx.place_child(copy, Point::new(size.width - LINE, 0.0));
        }

        for (index, line) in lines.iter().enumerate() {
            let y = (index + usize::from(!beside)) as f64 * (LINE + GAP);
            let wide = |at: &usize| widths.get(*at).copied().unwrap_or(0.0).min(size.width);
            let gaps = GAP * line.len().saturating_sub(1) as f64;
            // Copy takes its place of the first line alone.
            let edge = size.width - if beside { end } else { 0.0 };
            let mut x = edge - gaps - line.iter().map(wide).sum::<f64>();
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
            .chain(self.copy.iter().map(WidgetPod::id))
            .collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Places", id = id.trace())
    }
}
