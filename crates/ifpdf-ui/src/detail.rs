//! A line of what an open row or a hint says of a thing (`Content::Detail`): its name, its value
//! beside it, each wrapped. The lines of one list share the column of the names.

use std::sync::{Arc, OnceLock};

use crate::look;
use crate::look::size::{GAP_SMALL, ICON, by_text};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, BrushIndex, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx,
    PropertiesRef, RegisterCtx, StyleSet, Widget, WidgetId, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::parley::{FontContext, LayoutContext};
use masonry::widgets::Label;
use tracing::{Span, trace_span};

use super::elided::lay_text;

/// Before the names: under the text of the row they tell of, which stands after an icon.
const INDENT: f64 = ICON + GAP_SMALL;
/// What a value keeps at the least where the line has twice that; else a half.
const VALUE: f64 = by_text(40.0);
/// Between a name and its value.
const GAP: f64 = GAP_SMALL;
/// Over and under a line.
const PAD: f64 = 1.0;
/// The widest the names' column gets; a longer name goes on in the next line.
const MOST: f64 = by_text(120.0);

/// The lines of one list, for the column of their names: as wide as the widest name, from `least`
/// or the widest word of the names, for a name goes on in the next line between words alone,
/// to [`MOST`], but never so wide that it breaks a value that stands whole beside the
/// narrowest.
pub struct Lines {
    texts: Vec<[String; 2]>,
    least: f64,
    /// The widths of the names and the values on one line, once measured.
    widths: OnceLock<Vec<[f64; 2]>>,
    /// The width of the widest word of the names, once measured.
    word: OnceLock<f64>,
}

impl Lines {
    pub fn new(texts: Vec<[String; 2]>, least: f64) -> Arc<Lines> {
        Arc::new(Lines {
            texts,
            least,
            widths: OnceLock::new(),
            word: OnceLock::new(),
        })
    }

    /// The narrowest column of the names.
    fn least(&self, font: &mut FontContext, layout: &mut LayoutContext<BrushIndex>) -> f64 {
        let word = self.word.get_or_init(|| {
            // At a plain space: a no-break one, white space too, parts no words.
            let words = (self.texts.iter()).flat_map(|[name, _]| name.split(' '));
            let styles = styles();
            words
                .map(|word| f64::from(lay_text(font, layout, &styles, word, None).width()))
                .fold(0.0, f64::max)
                .ceil()
        });
        word.min(MOST).max(self.least)
    }

    /// The column of the names in lines `width` wide.
    fn column(
        &self,
        (font, layout): (&mut FontContext, &mut LayoutContext<BrushIndex>),
        width: f64,
    ) -> f64 {
        let least = self.least(font, layout);
        let widths = self.widths.get_or_init(|| {
            let styles = styles();
            let mut wide =
                |text: &String| f64::from(lay_text(font, layout, &styles, text, None).width());
            (self.texts.iter())
                .map(|[name, value]| [wide(name).ceil(), wide(value)])
                .collect()
        });
        let names = widths.iter().map(|[name, _]| *name);
        let room = width - INDENT - GAP;
        let whole = widths.iter().map(|[_, value]| *value);
        let whole = whole.filter(|value| least + value <= room);
        (names.fold(least, f64::max).min(MOST))
            .min(room - whole.fold(0.0, f64::max))
            .max(least)
            // In a drawer at its least width the value keeps a part of the line.
            .min((room - VALUE).max(room / 2.0).max(0.0))
    }
}

/// The styles of a masonry `Label`.
fn styles() -> StyleSet {
    let mut styles = StyleSet::new(look::size::TEXT);
    look::text_styles(&mut styles);
    styles
}

pub struct Detail {
    name: WidgetPod<Label>,
    value: WidgetPod<Label>,
    lines: Arc<Lines>,
}

impl Detail {
    pub fn new(name: NewWidget<Label>, value: NewWidget<Label>, lines: Arc<Lines>) -> Self {
        Detail {
            name: name.to_pod(),
            value: value.to_pod(),
            lines,
        }
    }

    /// The width of the line with its value on one line.
    fn whole(&mut self, ctx: &mut MeasureCtx<'_>) -> f64 {
        let name = self.lines.column(ctx.text_contexts(), f64::INFINITY);
        let (auto, none) = (LenDef::MaxContent, LayoutSize::NONE);
        let value = ctx.compute_length(&mut self.value, auto, none, Axis::Horizontal, None);
        INDENT + name + GAP + value.get()
    }
}

/// The columns of a line `width` wide and the heights of its name and its value in them.
macro_rules! places {
    ($detail:expr, $ctx:expr, $width:expr) => {{
        let name = $detail.lines.column($ctx.text_contexts(), $width);
        let value = ($width - INDENT - name - GAP).max(0.0);
        let mut tall = |pod: &mut WidgetPod<Label>, width: f64| {
            let (auto, none) = (LenDef::MaxContent, LayoutSize::NONE);
            $ctx.compute_length(pod, auto, none, Axis::Vertical, Some(width.px()))
                .get()
        };
        [
            Size::new(name, tall(&mut $detail.name, name)),
            Size::new(value, tall(&mut $detail.value, value)),
        ]
    }};
}

impl Widget for Detail {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.name);
        ctx.register_child(&mut self.value);
    }

    /// All the width there is, that the lines of a list have one column.
    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Vertical, _) => {
                let width = cross_length.map_or_else(|| self.whole(ctx), Length::get);
                let [name, value] = places!(self, ctx, width);
                (name.height.max(value.height) + 2.0 * PAD).px()
            }
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, LenReq::MinContent) => {
                let (font, layout) = ctx.text_contexts();
                (INDENT + self.lines.least(font, layout) + GAP).px()
            }
            (Axis::Horizontal, LenReq::MaxContent) => self.whole(ctx).px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let [name, value] = places!(self, ctx, size.width);
        ctx.run_layout(&mut self.name, name);
        ctx.place_child(&mut self.name, Point::new(INDENT, PAD));
        ctx.run_layout(&mut self.value, value);
        ctx.place_child(&mut self.value, Point::new(INDENT + name.width + GAP, PAD));
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.name.id(), self.value.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Detail", id = id.trace())
    }
}
