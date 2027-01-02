//! A one-line label that ends in "…" when its width is short of its text,
//! so a panel's rows keep the
//! panel's width. Its text and styles are a masonry `Label`'s, its color the text color or one of
//! its own. It asks for its whole
//! text's width at most and for the width of "…" at least; laid out narrower than its text it
//! shows the longest start of the text that fits with "…" after it.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::look;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ArcStr, BrushIndex, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, MutateCtx,
    PaintCtx, PropertiesMut, PropertiesRef, RegisterCtx, StyleProperty, StyleSet, Update,
    UpdateCtx, Widget, WidgetId, WidgetMut, render_text,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::parley::{FontContext, FontWeight, Layout, LayoutContext};
use masonry::peniko::Color;
use masonry::{TextAlign, TextAlignOptions};
use tracing::{Span, trace_span};

use super::tip;

/// The mark of an elided end.
const ELLIPSIS: &str = "…";

/// The brush of a part of a text in a color of its own; the rest has brush 0.
const PART: BrushIndex = BrushIndex(1);

/// `text` laid out as a masonry `Label` in `styles` lays it out, its lines broken at `width`.
pub fn lay_text(
    font: &mut FontContext,
    layout: &mut LayoutContext<BrushIndex>,
    styles: &StyleSet,
    text: &str,
    width: Option<f32>,
) -> Layout<BrushIndex> {
    lay_parts(font, layout, styles, text, width, Vec::new())
}

/// The same, the bytes `parts` of `text` painted with the brush [`PART`].
fn lay_parts(
    font: &mut FontContext,
    layout: &mut LayoutContext<BrushIndex>,
    styles: &StyleSet,
    text: &str,
    width: Option<f32>,
    parts: Vec<Range<usize>>,
) -> Layout<BrushIndex> {
    let mut builder = layout.ranged_builder(font, text, 1.0, true);
    for style in styles.inner().values() {
        builder.push_default(style.to_owned());
    }
    for part in parts {
        builder.push(StyleProperty::Brush(PART), part);
    }
    let mut built = Layout::new();
    builder.build_into(&mut built, text);
    built.break_all_lines(width);
    built.align(TextAlign::Start, TextAlignOptions::default());
    built
}

/// A context that lays text out.
pub trait TextCtx {
    fn contexts(&mut self) -> (&mut FontContext, &mut LayoutContext<BrushIndex>);
}

impl TextCtx for EventCtx<'_> {
    fn contexts(&mut self) -> (&mut FontContext, &mut LayoutContext<BrushIndex>) {
        self.text_contexts()
    }
}

impl TextCtx for MeasureCtx<'_> {
    fn contexts(&mut self) -> (&mut FontContext, &mut LayoutContext<BrushIndex>) {
        self.text_contexts()
    }
}

impl TextCtx for LayoutCtx<'_> {
    fn contexts(&mut self) -> (&mut FontContext, &mut LayoutContext<BrushIndex>) {
        self.text_contexts()
    }
}

impl TextCtx for MutateCtx<'_> {
    fn contexts(&mut self) -> (&mut FontContext, &mut LayoutContext<BrushIndex>) {
        self.text_contexts()
    }
}

/// The width of the widest of `texts`, each on one line in the toolkit's normal style; 0 of none.
pub fn widest(ctx: &mut impl TextCtx, texts: impl IntoIterator<Item = impl AsRef<str>>) -> f64 {
    let mut styles = StyleSet::new(look::size::TEXT);
    look::text_styles(&mut styles);
    let (font, layout) = ctx.contexts();
    let widths = texts.into_iter().map(|text| {
        let laid = lay_text(font, layout, &styles, text.as_ref(), None);
        f64::from(laid.width())
    });
    widths.fold(0.0, f64::max)
}

/// The height of `lines` lines of text in the toolkit's normal style.
pub fn high(ctx: &mut impl TextCtx, lines: usize) -> f64 {
    let mut styles = StyleSet::new(look::size::TEXT);
    look::text_styles(&mut styles);
    let (font, layout) = ctx.contexts();
    let breaks = "\n".repeat(lines.saturating_sub(1));
    f64::from(lay_text(font, layout, &styles, &breaks, None).height())
}

/// A label of one text whose whole another one tells ([`Elided::says`], [`Elided::tells`]).
#[derive(Clone)]
pub struct Hint {
    text: String,
    /// Whether it is cut, by its last layout.
    cut: Arc<AtomicBool>,
}

impl Hint {
    pub fn new(text: String) -> Hint {
        let cut = Arc::new(AtomicBool::new(false));
        Hint { text, cut }
    }

    /// The whole text, while it is cut.
    pub fn told(&self) -> Option<&str> {
        self.cut.load(Ordering::Relaxed).then_some(&self.text)
    }
}

pub struct Elided {
    text: ArcStr,
    styles: StyleSet,
    /// The whole text's layout, once built.
    whole: Option<Layout<BrushIndex>>,
    /// The width of "…" alone, once built.
    least: f64,
    /// The shown layout and the width it was made for.
    shown: Option<(f64, Layout<BrushIndex>)>,
    /// The text a resting pointer shows.
    tip: Option<String>,
    /// The text a resting pointer shows is its own whole one, while it is cut.
    told: bool,
    /// It tells at each layout whether it is cut.
    says: Option<Arc<AtomicBool>>,
    /// Those of them that are cut a resting pointer shows whole.
    tells: Vec<Hint>,
    /// Cut in its middle: its end stays.
    middle: bool,
    /// A screen reader is not told of it: what it stands in says it.
    unheard: bool,
    /// Not clipped while it is whole.
    open: bool,
    /// It stands at the right end of its box.
    ended: bool,
    /// What its box leaves before it then.
    before: f64,
    color: Color,
    /// The bytes of the text drawn in a color of their own, and that color.
    parts: (Vec<Range<usize>>, Color),
}

impl Elided {
    pub fn new(text: impl Into<ArcStr>) -> Elided {
        let mut styles = StyleSet::new(look::size::TEXT);
        look::text_styles(&mut styles);
        Elided {
            text: text.into(),
            styles,
            whole: None,
            least: 0.0,
            shown: None,
            tip: None,
            told: false,
            says: None,
            tells: Vec::new(),
            middle: false,
            unheard: false,
            open: false,
            ended: false,
            before: 0.0,
            color: look::color::LABEL,
            parts: (Vec::new(), look::color::LABEL),
        }
    }

    /// Cut in its middle, the halves of one length in characters, with the whole text as its tip.
    pub fn middle(text: impl Into<ArcStr>) -> Elided {
        let text: ArcStr = text.into();
        let tip = Some(text.to_string());
        Elided {
            middle: true,
            ..Elided::new(text).tip(tip)
        }
    }

    /// Under a resting pointer it shows its own whole text, whatever that is then, and only while it
    /// is cut. Chosen as it is made: the toolkit asks once, as the widget is added, whether it takes
    /// the pointer and a tooltip (masonry_core 0.5.0, `src/passes/update.rs`).
    pub fn told(text: impl Into<ArcStr>) -> Elided {
        Elided {
            told: true,
            ..Elided::new(text)
        }
    }

    /// Shows `tip` under a resting pointer; with none the label stays transparent to the
    /// pointer. The toolkit asks only the innermost widget for a tooltip, never the row around
    /// this label.
    pub fn tip(mut self, tip: Option<String>) -> Elided {
        self.tip = tip;
        self
    }

    /// The label of `hint`, transparent to the pointer: while it is cut, another one tells it whole.
    pub fn says(hint: &Hint) -> Elided {
        Elided {
            says: Some(Arc::clone(&hint.cut)),
            ..Elided::new(hint.text.clone())
        }
    }

    /// Under a resting pointer it shows those of `hints` that are cut, each on its line, and nothing
    /// while all of them are whole.
    pub fn tells(mut self, hints: Vec<Hint>) -> Elided {
        self.tells = hints;
        self
    }

    /// In letters of this size.
    pub fn size(mut self, size: f32) -> Elided {
        self.styles.insert(StyleProperty::FontSize(size));
        self
    }

    /// In heavier letters.
    pub fn semi_bold(mut self) -> Elided {
        let weight = StyleProperty::FontWeight(FontWeight::SEMI_BOLD);
        self.styles.insert(weight);
        self
    }

    /// Not clipped at its box while it is whole, as the toolkit's `Label`.
    pub fn open(self) -> Elided {
        Elided { open: true, ..self }
    }

    /// Whether it is cut now.
    #[cfg(any(test, feature = "testing"))]
    pub fn is_cut(&self) -> bool {
        self.shown.is_some()
    }

    /// At the right end of its box.
    pub fn ended(self) -> Elided {
        Elided {
            ended: true,
            ..self
        }
    }

    /// Whether a screen reader is told of it; else what it stands in says it.
    pub fn heard(mut self, heard: bool) -> Elided {
        self.unheard = !heard;
        self
    }

    /// Drawn in `color`. The property `ContentColor` does nothing here: for a widget not in the
    /// toolkit's own set its default is black.
    pub fn color(mut self, color: Color) -> Elided {
        self.color = color;
        self
    }

    /// Drawn in `color` from now.
    pub fn set_color(this: &mut WidgetMut<'_, Self>, color: Color) {
        this.widget.color = color;
        this.ctx.request_render();
    }

    /// Another text: laid out again.
    pub fn set_text(this: &mut WidgetMut<'_, Self>, text: impl Into<ArcStr>) {
        this.widget.text = text.into();
        this.widget.parts.0.clear();
        this.widget.whole = None;
        this.widget.shown = None;
        this.ctx.request_layout();
        this.ctx.request_accessibility_update();
    }

    /// The bytes `parts` of the text drawn in `color`, until another text; a text cut in its middle has
    /// none.
    pub fn set_parts(this: &mut WidgetMut<'_, Self>, parts: Vec<Range<usize>>, color: Color) {
        this.widget.parts = (parts, color);
        this.widget.whole = None;
        this.widget.shown = None;
        this.ctx.request_layout();
    }

    /// The whole text, elided or not.
    pub fn text(&self) -> &ArcStr {
        &self.text
    }

    /// The width of the text as it is drawn, elided or not.
    #[cfg(any(test, feature = "testing"))]
    pub fn drawn_width(&self) -> f64 {
        let shown = self.shown.as_ref().map(|(_, shown)| shown);
        let drawn = shown.or(self.whole.as_ref());
        drawn.map_or(0.0, |drawn| f64::from(drawn.width()))
    }

    fn lay(
        &self,
        font: &mut FontContext,
        layout: &mut LayoutContext<BrushIndex>,
        text: &str,
        kept: usize,
    ) -> Layout<BrushIndex> {
        // Of a cut text a part ends where its start does.
        let kept = if self.middle { 0 } else { kept };
        let parts = (self.parts.0.iter())
            .map(|part| part.start..part.end.min(kept))
            .filter(|part| !part.is_empty())
            .collect();
        lay_parts(font, layout, &self.styles, text, None, parts)
    }

    fn ensure_whole(&mut self, font: &mut FontContext, layout: &mut LayoutContext<BrushIndex>) {
        if self.whole.is_none() {
            let whole = self.lay(font, layout, &self.text, self.text.len());
            self.least = f64::from(self.lay(font, layout, ELLIPSIS, 0).width());
            self.whole = Some(whole);
        }
    }

    /// The whole text's width, once laid out.
    pub fn whole_width(&self) -> f64 {
        self.whole
            .as_ref()
            .map_or(0.0, |whole| f64::from(whole.width()))
    }
}

impl Widget for Elided {
    type Action = ();

    fn accepts_pointer_interaction(&self) -> bool {
        self.told || self.tip.is_some() || !self.tells.is_empty()
    }

    fn accepts_tooltips(&self) -> bool {
        self.accepts_pointer_interaction()
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        let Update::TooltipRequested(at) = event else {
            return;
        };
        if self.told && self.shown.is_some() {
            tip::show(ctx, &self.text, *at);
        } else if let Some(tip) = &self.tip {
            tip::show(ctx, tip, *at);
        } else {
            let cut: Vec<&str> = self.tells.iter().filter_map(Hint::told).collect();
            if !cut.is_empty() {
                tip::show(ctx, &cut.join("\n"), *at);
            }
        }
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        let (font, layout) = ctx.text_contexts();
        self.ensure_whole(font, layout);
        let whole = self.whole_width();
        if axis == Axis::Vertical {
            return self
                .whole
                .as_ref()
                .map_or(0.0, |whole| f64::from(whole.height()))
                .px();
        }
        match len_req {
            LenReq::MinContent => self.least.min(whole),
            LenReq::MaxContent => whole,
            LenReq::FitContent(space) => whole.min(space.get().max(self.least.min(whole))),
        }
        .px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (font, layout) = ctx.text_contexts();
        self.ensure_whole(font, layout);
        let width = size.width;
        let fits = self.whole_width() <= width + 0.01;
        if fits {
            self.shown = None;
        } else if self.shown.as_ref().is_none_or(|(at, _)| *at != width) {
            // The longest start of the text, at a character boundary, that fits with "…"; cut in
            // the middle, as many characters in two halves, the first the longer by one.
            let ends: Vec<usize> = self.text.char_indices().map(|(at, _)| at).collect();
            let (mut low, mut high) = (0, ends.len());
            let mut best = self.lay(font, layout, ELLIPSIS, 0);
            while low < high {
                let mid = (low + high).div_ceil(2);
                let at = |index: usize| ends.get(index).copied().unwrap_or(self.text.len());
                let tail = if self.middle { mid / 2 } else { 0 };
                let start = self
                    .text
                    .get(..at(mid - tail))
                    .unwrap_or_default()
                    .trim_end();
                let end = self.text.get(at(ends.len() - tail)..).unwrap_or_default();
                let tried = self.lay(
                    font,
                    layout,
                    &format!("{start}{ELLIPSIS}{end}"),
                    start.len(),
                );
                if f64::from(tried.width()) <= width + 0.01 {
                    best = tried;
                    low = mid;
                } else {
                    high = mid - 1;
                }
            }
            self.shown = Some((width, best));
        }
        if let Some(cut) = &self.says {
            cut.store(self.shown.is_some(), Ordering::Relaxed);
        }
        let shown = self.shown.as_ref().map(|(_, shown)| shown);
        if let Some(line) = shown.or(self.whole.as_ref()).and_then(|l| l.get(0)) {
            let baseline = f64::from(line.metrics().baseline);
            ctx.set_baselines(baseline, baseline);
        } else {
            ctx.clear_baselines();
        }
        let wide = shown.or(self.whole.as_ref()).map_or(0.0, |l| l.width());
        self.before = match self.ended {
            true => (width - f64::from(wide)).max(0.0),
            false => 0.0,
        };
        // With the padding, as a masonry `Label` clips: the status line's text is higher than its
        // content box. One in the place of a `Label` that clips nothing does not while it is whole: a
        // clip at the text's own edge takes from its glyphs.
        if self.shown.is_some() || !self.open {
            let border_box = size.to_rect() + ctx.border_box_insets();
            ctx.set_clip_path(border_box);
        } else {
            ctx.clear_clip_path();
        }
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let shown = self.shown.as_ref().map(|(_, shown)| shown);
        if let Some(layout) = shown.or(self.whole.as_ref()) {
            render_text(
                painter,
                Affine::translate((self.before, 0.0)),
                layout,
                &[self.color.into(), self.parts.1.into()],
                true,
            );
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Label
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        // Nor of one with no text now.
        if self.unheard || self.text.is_empty() {
            node.set_hidden();
        }
        node.set_value(self.text.to_string());
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Elided", id = id.trace())
    }

    fn get_debug_text(&self) -> Option<String> {
        Some(self.text.to_string())
    }
}
