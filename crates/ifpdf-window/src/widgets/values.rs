//! A value of the ink meter's pop-up: an area's percent and covered area. The columns of the
//! points are of `ifpdf_ui::facts`.

use ifpdf_ui::look::size::{GAP_LARGE, by_text};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, PaintCtx, PropertiesRef, RegisterCtx,
    Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use tracing::{Span, trace_span};

use super::elided::Elided;
use super::list_row::ROW;

/// A value of a held area: its percent right-aligned in a slot of at least `PERCENT`
/// and the covered area right-aligned in a slot of at least `AREA`, `GAP` before it: each slot as
/// wide as its text needs, so the name is cut before them. A new reading sets its texts in place.
///
pub(crate) struct Meter {
    area: WidgetPod<Elided>,
    text: WidgetPod<Elided>,
    shown: (String, Option<String>),
}

/// The percent's place, logical pixels.
const PERCENT: f64 = by_text(56.0);
/// The covered area's place, logical pixels.
const AREA: f64 = by_text(70.0);
/// Between the covered area and the percent, logical pixels.
const GAP: f64 = 6.0;
/// The texts' room from the row's right end, logical pixels.
const INSET: f64 = GAP_LARGE;

impl Meter {
    pub(crate) fn new(text: String, area: Option<String>) -> Self {
        Meter {
            area: NewWidget::new(Elided::told(area.clone().unwrap_or_default()).open()).to_pod(),
            text: NewWidget::new(Elided::told(text.clone()).open()).to_pod(),
            shown: (text, area),
        }
    }

    /// The value's width, given the natural widths of the covered area and the percent.
    fn width(&self, area: f64, text: f64) -> f64 {
        let percent = percent_slot(text) + INSET;
        match &self.shown.1 {
            None => percent,
            Some(_) => AREA.max(area) + GAP + percent,
        }
    }

    /// Sets the texts in place; the row keeps its widgets.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, text: String, area: Option<String>) {
        if this.widget.shown.0 == text && this.widget.shown.1 == area {
            return;
        }
        if this.widget.shown.0 != text {
            Elided::set_text(&mut this.ctx.get_mut(&mut this.widget.text), text.clone());
        }
        if this.widget.shown.1 != area {
            let shown = area.clone().unwrap_or_default();
            Elided::set_text(&mut this.ctx.get_mut(&mut this.widget.area), shown);
        }
        this.widget.shown = (text, area);
        // The slots follow the texts' widths.
        this.ctx.request_layout();
        this.ctx.request_accessibility_update();
    }
}

/// The percent's slot: at least `PERCENT`, as wide as its text needs.
fn percent_slot(text: f64) -> f64 {
    PERCENT.max(text)
}

/// A label's natural width, in a measure or a layout.
macro_rules! natural {
    ($ctx:expr, $pod:expr) => {
        $ctx.compute_length(
            $pod,
            LenDef::MaxContent,
            LayoutSize::NONE,
            Axis::Horizontal,
            None,
        )
        .get()
    };
}

impl Widget for Meter {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.area);
        ctx.register_child(&mut self.text);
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
            // In a narrow place the slots go to their texts, then the area is cut.
            Axis::Horizontal if len_req == LenReq::MinContent => {
                let (least, none) = (LenDef::MinContent, LayoutSize::NONE);
                let area = match &self.shown.1 {
                    Some(_) => {
                        let area = ctx.compute_length(&mut self.area, least, none, axis, None);
                        area.get() + GAP
                    }
                    None => 0.0,
                };
                (area + natural!(ctx, &mut self.text) + INSET).px()
            }
            Axis::Horizontal => {
                let area = natural!(ctx, &mut self.area);
                let text = natural!(ctx, &mut self.text);
                let whole = self.width(area, text).px();
                match len_req {
                    LenReq::FitContent(space) => whole.min(space),
                    _ => whole,
                }
            }
            Axis::Vertical => ROW.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let right = size.width - INSET;
        let [area, text] = [&mut self.area, &mut self.text].map(|pod| natural!(ctx, pod));
        let slot = match self.width(area, text) <= size.width + 0.01 {
            true => percent_slot(text),
            false => text,
        };
        let place = |ctx: &mut LayoutCtx<'_>, pod: &mut WidgetPod<Elided>, right: f64| {
            let width = natural!(ctx, pod).min(right.max(0.0));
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
            ctx.place_child(pod, Point::new(right - width, (size.height - height) / 2.0));
        };
        place(ctx, &mut self.text, right);
        place(ctx, &mut self.area, right - slot - GAP);
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        _painter: &mut Painter<'_>,
    ) {
    }

    fn accessibility_role(&self) -> Role {
        Role::Meter
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        let (text, area) = &self.shown;
        let label = match area {
            Some(area) if text.is_empty() => area.clone(),
            Some(area) => format!("{area} {text}"),
            None => text.clone(),
        };
        if !label.is_empty() {
            node.set_label(label);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.push(self.area.id());
        ids.push(self.text.id());
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Meter", id = id.trace())
    }
}
