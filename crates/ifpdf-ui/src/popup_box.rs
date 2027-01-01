//! The lines of a tool's box, back to back across its width, one list of rows among them:
//! where the box is higher than its place, this list's rows give way
//! from its end and one line says how many; every other line stays whole. As inert to the pointer as
//! the surface's other boxes: what it holds is seen, and the pointer goes to the page under it.

use std::ops::Range;

use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx, PropertiesRef,
    RegisterCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use tracing::{Span, trace_span};

use super::elided::Elided;

/// What two sums of the same heights may differ by.
const NEAR: f64 = 0.01;

/// The node of a widget laid over its siblings, which took theirs under it: they stand where their
/// own parent put them, so its place goes into its box alone.
pub fn over(node: &mut Node) {
    if let (Some(place), Some(own)) = (node.transform().copied(), node.bounds()) {
        node.set_bounds(place.transform_rect_bbox(own));
        node.clear_transform();
    }
}

pub struct PopupBox {
    lines: Vec<WidgetPod<dyn Widget>>,
    /// The lines that give way, from the last one.
    giving: Range<usize>,
    /// The line under them that says how many are left out, stashed while none is.
    more: WidgetPod<Elided>,
    /// Its words for one left out, for two and so on, and the number it says; 0: nothing yet.
    words: Vec<String>,
    said: usize,
}

/// The heights of the lines and of the line that says how many are left out.
struct Heights {
    lines: Vec<f64>,
    more: f64,
}

impl Heights {
    /// How many of the lines `giving` are left out in `space`, and the height of the rest.
    fn left_out(&self, giving: &Range<usize>, space: f64) -> (usize, f64) {
        let whole: f64 = self.lines.iter().sum();
        if whole <= space + NEAR || giving.is_empty() {
            return (0, whole);
        }
        let mut height = whole + self.more;
        let mut out = 0;
        for line in self.lines.iter().take(giving.end).skip(giving.start).rev() {
            height -= line;
            out += 1;
            if height <= space + NEAR {
                break;
            }
        }
        (out, height)
    }
}

impl Default for PopupBox {
    fn default() -> PopupBox {
        PopupBox::new()
    }
}

impl PopupBox {
    pub fn new() -> PopupBox {
        PopupBox {
            lines: Vec::new(),
            giving: 0..0,
            more: NewWidget::new(Elided::new("")).to_pod(),
            words: Vec::new(),
            said: 0,
        }
    }

    /// Other lines: those of `giving` give way, and `words` say for one left out, for two and so on
    /// how many are.
    pub fn set(
        this: &mut WidgetMut<'_, Self>,
        lines: Vec<NewWidget<dyn Widget>>,
        giving: Range<usize>,
        words: Vec<String>,
    ) {
        let lines = lines.into_iter().map(NewWidget::to_pod).collect();
        for line in std::mem::replace(&mut this.widget.lines, lines) {
            this.ctx.remove_child(line);
        }
        let more = NewWidget::new(Elided::new("")).to_pod();
        let more = std::mem::replace(&mut this.widget.more, more);
        this.ctx.remove_child(more);
        this.widget.giving = giving;
        this.widget.words = words;
        this.widget.said = 0;
        this.ctx.children_changed();
        this.ctx.request_layout();
    }

    /// The ids of its lines, those that give way, and the line that says how many are left out.
    #[cfg(any(test, feature = "testing"))]
    pub fn parts(&self) -> (Vec<WidgetId>, Range<usize>, WidgetId) {
        let lines = self.lines.iter().map(WidgetPod::id).collect();
        (lines, self.giving.clone(), self.more.id())
    }
}

impl Widget for PopupBox {
    type Action = NoAction;

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn propagates_pointer_interaction(&self) -> bool {
        false
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for line in &mut self.lines {
            ctx.register_child(line);
        }
        ctx.register_child(&mut self.more);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let (auto, none) = (LenDef::MaxContent, LayoutSize::NONE);
        let lines = self.lines.iter_mut();
        let lines: Vec<f64> = lines
            .map(|line| {
                ctx.compute_length(line, auto, none, axis, cross_length)
                    .get()
            })
            .collect();
        if axis == Axis::Horizontal {
            return lines.into_iter().fold(0.0, f64::max).px();
        }
        let more = ctx.compute_length(&mut self.more, auto, none, axis, cross_length);
        let heights = Heights {
            lines,
            more: more.get(),
        };
        let space = match len_req {
            LenReq::FitContent(space) => space.get(),
            LenReq::MinContent | LenReq::MaxContent => f64::INFINITY,
        };
        heights.left_out(&self.giving, space).1.px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (auto, none, axis) = (LenDef::MaxContent, LayoutSize::NONE, Axis::Vertical);
        let width = Some(size.width.px());
        let lines = self.lines.iter_mut();
        let lines = lines.map(|line| ctx.compute_length(line, auto, none, axis, width).get());
        let heights = Heights {
            lines: lines.collect(),
            more: ctx
                .compute_length(&mut self.more, auto, none, axis, width)
                .get(),
        };
        let (out, _) = heights.left_out(&self.giving, size.height);
        let left_out = self.giving.end - out..self.giving.end;
        let mut top = 0.0;
        for (index, (line, height)) in self.lines.iter_mut().zip(&heights.lines).enumerate() {
            if out > 0 && index == left_out.end {
                top += heights.more;
            }
            let stashed = left_out.contains(&index);
            // Before its layout: the toolkit lays no stashed widget out.
            ctx.set_stashed(line, stashed);
            if !stashed {
                ctx.run_layout(line, Size::new(size.width, *height));
                ctx.place_child(line, Point::new(0.0, top));
                top += height;
            }
        }
        ctx.set_stashed(&mut self.more, out == 0);
        if out > 0 {
            let top = heights.lines.iter().take(left_out.start).sum();
            ctx.run_layout(&mut self.more, Size::new(size.width, heights.more));
            ctx.place_child(&mut self.more, Point::new(0.0, top));
        }
        if out > 0 && out != self.said {
            self.said = out;
            let words = self.words.get(out - 1).cloned().unwrap_or_default();
            ctx.mutate_child_later(&mut self.more, move |mut more| {
                Elided::set_text(&mut more, words);
            });
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        let lines = self.lines.iter().map(WidgetPod::id);
        let mut ids: Vec<WidgetId> = lines.collect();
        ids.insert(self.giving.end, self.more.id());
        ChildrenIds::from_slice(&ids)
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("PopupBox", id = id.trace())
    }
}
