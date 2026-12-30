//! A link of a tool's bar: its words in the links' blue,
//! underlined, then a small arrow out of a frame. It works as a button does, by the pointer, Return
//! or Space with the focus, and a screen reader's click; its tooltip is where it leads. Narrower
//! than its words it ends them in "…", the tooltip still whole.

use masonry::accesskit::{Node, Role};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, BrushIndex, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, PaintCtx,
    PointerButtonEvent, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, StyleProperty,
    StyleSet, TextEvent, Update, UpdateCtx, Widget, WidgetId, WidgetMut, render_text,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, BezPath, Point, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::parley::{FontContext, Layout, LayoutContext};
use masonry::peniko::Color;
use masonry::theme::{self, FOCUS_COLOR};
use masonry::widgets::ButtonPress;
use tracing::{Span, trace_span};

use super::elided::lay_text;
use super::tip::{self, Side};

/// The links' blue (the About window's).
const LINK: Color = Color::from_rgb8(0x8f, 0xb4, 0xf0);
const ARROW: f64 = 9.0;
const ARROW_GAP: f64 = 5.5;
const ELLIPSIS: &str = "…";

pub(crate) struct Link {
    text: String,
    tip: String,
    styles: StyleSet,
    whole: Option<Layout<BrushIndex>>,
    /// The shown layout and the width it was made for, where the whole does not fit.
    shown: Option<(f64, Layout<BrushIndex>)>,
    arrow: Point,
    top: f64,
}

impl Link {
    pub(crate) fn new(text: String, tip: String) -> Link {
        let mut styles = StyleSet::new(theme::TEXT_SIZE_NORMAL);
        theme::default_text_styles(&mut styles);
        styles.insert(StyleProperty::Underline(true));
        Link {
            text,
            tip,
            styles,
            whole: None,
            shown: None,
            arrow: Point::ORIGIN,
            top: 0.0,
        }
    }

    /// The link with its words of `size`.
    pub(crate) fn with_size(mut self, size: f32) -> Link {
        self.styles.insert(StyleProperty::FontSize(size));
        self
    }

    /// The link shows `text` and leads to `tip` from now.
    pub(crate) fn set(this: &mut WidgetMut<'_, Link>, text: String, tip: String) {
        if this.widget.text != text {
            this.widget.text = text;
            this.widget.whole = None;
            this.widget.shown = None;
            this.ctx.request_layout();
        }
        this.widget.tip = tip;
        this.ctx.request_accessibility_update();
    }

    /// Whether its words end in "…" for want of room.
    #[cfg(test)]
    pub(crate) fn is_cut(&self) -> bool {
        self.shown.is_some()
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Where it leads, as its tooltip says.
    #[cfg(test)]
    pub(crate) fn tip(&self) -> &str {
        &self.tip
    }

    fn lay(
        &self,
        font: &mut FontContext,
        layout: &mut LayoutContext<BrushIndex>,
        text: &str,
    ) -> Layout<BrushIndex> {
        lay_text(font, layout, &self.styles, text, None)
    }

    fn whole_size(
        &mut self,
        font: &mut FontContext,
        layout: &mut LayoutContext<BrushIndex>,
    ) -> Size {
        if self.whole.is_none() {
            self.whole = Some(self.lay(font, layout, &self.text));
        }
        let whole = self.whole.as_ref();
        let width = whole.map_or(0.0, |whole| f64::from(whole.width()));
        let height = whole.map_or(0.0, |whole| f64::from(whole.height()));
        Size::new(width + ARROW_GAP + ARROW, height)
    }

    fn press(ctx: &mut EventCtx<'_>) {
        ctx.submit_action::<ButtonPress>(ButtonPress { button: None });
    }
}

impl Widget for Link {
    type Action = ButtonPress;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(..) => {
                ctx.request_focus();
                ctx.capture_pointer();
            }
            PointerEvent::Up(PointerButtonEvent { button, .. })
                if ctx.is_active() && ctx.is_hovered() =>
            {
                ctx.submit_action::<ButtonPress>(ButtonPress { button: *button });
            }
            _ => {}
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        if let TextEvent::Keyboard(key) = event
            && key.state.is_up()
            && (matches!(&key.key, Key::Character(c) if c == " ")
                || key.key == Key::Named(NamedKey::Enter))
        {
            Self::press(ctx);
        }
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == masonry::accesskit::Action::Click {
            Self::press(ctx);
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::TooltipRequested(_) => {
                let group = ctx.content_box();
                tip::show_beside(ctx, &self.tip, Side::Under, group);
            }
            Update::FocusChanged(_) => ctx.request_paint_only(),
            _ => {}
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
        let whole = self.whole_size(font, layout);
        match (axis, len_req) {
            (Axis::Vertical, _) => whole.height,
            (_, LenReq::FitContent(space)) => whole.width.min(space.get()),
            (_, LenReq::MinContent) => {
                let least = self.lay(font, layout, ELLIPSIS).width();
                whole.width.min(f64::from(least) + ARROW_GAP + ARROW)
            }
            (_, LenReq::MaxContent) => whole.width,
        }
        .px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (font, layout) = ctx.text_contexts();
        let whole = self.whole_size(font, layout);
        let room = (size.width - ARROW_GAP - ARROW).max(0.0);
        if whole.width <= size.width + 0.01 {
            self.shown = None;
        } else if self.shown.as_ref().is_none_or(|(at, _)| *at != room) {
            // The longest start of the words, at a character boundary, that fits with "…".
            let ends: Vec<usize> = self.text.char_indices().map(|(at, _)| at).collect();
            let (mut low, mut high) = (0, ends.len());
            let mut best = self.lay(font, layout, ELLIPSIS);
            while low < high {
                let mid = (low + high).div_ceil(2);
                let end = ends.get(mid).copied().unwrap_or(self.text.len());
                let start = self.text.get(..end).unwrap_or_default().trim_end();
                let tried = self.lay(font, layout, &format!("{start}{ELLIPSIS}"));
                if f64::from(tried.width()) <= room + 0.01 {
                    best = tried;
                    low = mid;
                } else {
                    high = mid - 1;
                }
            }
            self.shown = Some((room, best));
        }
        let shown = self.shown.as_ref().map(|(_, shown)| shown);
        let laid = shown.or(self.whole.as_ref());
        let width = laid.map_or(0.0, |laid| f64::from(laid.width()));
        let line = laid.and_then(|laid| laid.get(0));
        let baseline = line.map_or(0.0, |line| f64::from(line.metrics().baseline));
        self.top = ((size.height - whole.height) / 2.0).max(0.0);
        ctx.set_baselines(self.top + baseline, self.top + baseline);
        // As the About window's: from 8 above the baseline to 1 under it.
        self.arrow = Point::new(width + ARROW_GAP, self.top + baseline - 8.0);
        // With the padding, where the focus's edge is drawn.
        let insets = ctx.border_box_insets();
        ctx.set_clip_path(size.to_rect() + insets);
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let shown = self.shown.as_ref().map(|(_, shown)| shown);
        if let Some(laid) = shown.or(self.whole.as_ref()) {
            let at = Affine::translate((0.0, self.top));
            render_text(painter, at, laid, &[LINK.into()], true);
        }
        // The frame open at its top right, the arrow's head there and its shaft into the frame.
        let (x, y) = (self.arrow.x, self.arrow.y);
        let mut arrow = BezPath::new();
        for line in [
            &[(3.5, 0.5), (0.5, 0.5), (0.5, 8.5), (8.5, 8.5), (8.5, 5.5)][..],
            &[(5.5, 0.5), (8.5, 0.5), (8.5, 3.5)],
            &[(8.5, 0.5), (4.0, 5.0)],
        ] {
            for (index, &(dx, dy)) in line.iter().enumerate() {
                let point = Point::new(x + dx, y + dy);
                if index == 0 {
                    arrow.move_to(point);
                } else {
                    arrow.line_to(point);
                }
            }
        }
        painter.stroke(arrow, &Stroke::new(1.0), LINK).draw();
        if ctx.is_focus_target() {
            let edge = ctx.border_box().inset(-0.5).to_rounded_rect(4.0);
            painter.stroke(edge, &Stroke::new(1.0), FOCUS_COLOR).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Link
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.add_action(masonry::accesskit::Action::Click);
        node.set_value(self.text.clone());
        node.set_url(self.tip.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn accepts_tooltips(&self) -> bool {
        true
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Link", id = id.trace())
    }

    fn get_debug_text(&self) -> Option<String> {
        Some(self.text.clone())
    }
}
