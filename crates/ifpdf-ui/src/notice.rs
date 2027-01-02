//! The strip over the document that tells of its file, and the one that tells of
//! a profile that is not the file's: a text, a button and a
//! cross on the bar's ground with its hairline, 32 high and as wide as the document's area. The frame
//! lays it over the document and moves nothing for it. It takes the pointer only on itself and never
//! the focus by itself; a screen reader hears its text as it comes or changes. Where the width is short
//! the text is cut with an ellipsis, the buttons never.

use crate::look;
use crate::look::color::{BAR, HAIRLINE};
use crate::look::size::{GAP_SMALL, ICON_STEP, OPTIONS};
use masonry::accesskit::{Live, Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx, PropertiesRef,
    RegisterCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LenDef, LenReq, Length, SizeDef};
use masonry::widgets::{Button, Label};
use tracing::{Span, trace_span};

use super::elided::Elided;
use super::icon::IconButton;
use super::tip::Side;

/// The cross of its last button.
const CLOSE: &str = "M7 7L17 17M17 7L7 17";
/// Before the text and after it; the buttons stand nearer, to one another and to the end.
const EDGE: f64 = look::size::PANEL_MARGIN;
/// A button's height, and the cross's side.
const BUTTON: f64 = look::size::BUTTON;
/// The width of the hairline under the strip.
const LINE: f64 = look::size::LINE.get();

/// Which of the two strips it is: one stands at a time, each a widget of its own, so that a button in
/// hand never changes what it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeOf {
    /// The document's file.
    File,
    /// The profile given in place of the file's own.
    Profile,
}

/// What the strip shows.
#[derive(Clone, Debug, PartialEq)]
pub struct NoticeShown {
    pub of: NoticeOf,
    pub text: String,
    pub button: String,
    /// The cross, for a tooltip and a screen reader.
    pub close: String,
    /// Whether its button acts; gray while a reload runs, or another profile is being read.
    pub enabled: bool,
}

pub struct Notice {
    text: WidgetPod<Elided>,
    button: WidgetPod<Button>,
    close: WidgetPod<IconButton>,
}

impl Default for Notice {
    fn default() -> Notice {
        Notice::new()
    }
}

impl Notice {
    pub fn new() -> Notice {
        let close = IconButton::new(CLOSE, "", false, BUTTON, ICON_STEP).focusable();
        Notice {
            text: NewWidget::new(Elided::told("")).to_pod(),
            button: NewWidget::new(Button::new(NewWidget::new(look::label("")))).to_pod(),
            close: NewWidget::new(close.tip(Side::Left)).to_pod(),
        }
    }

    /// The button and the cross.
    pub fn buttons(&self) -> [WidgetId; 2] {
        [self.button.id(), self.close.id()]
    }

    /// Brings it to `shown`, in place: a button in hand stays.
    pub fn set(this: &mut WidgetMut<'_, Self>, shown: &NoticeShown) {
        let mut text = this.ctx.get_mut(&mut this.widget.text);
        Elided::set_text(&mut text, shown.text.clone());
        drop(text);
        let mut button = this.ctx.get_mut(&mut this.widget.button);
        button.ctx.set_disabled(!shown.enabled);
        let mut label = Button::child_mut(&mut button);
        Label::set_text(&mut label.downcast::<Label>(), shown.button.clone());
        drop(label);
        drop(button);
        let mut close = this.ctx.get_mut(&mut this.widget.close);
        IconButton::set(&mut close, shown.close.clone(), true);
    }
}

impl Widget for Notice {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.text);
        ctx.register_child(&mut self.button);
        ctx.register_child(&mut self.close);
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Vertical, _) => OPTIONS.px(),
            (_, LenReq::FitContent(space)) => space,
            _ => Length::ZERO,
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let top = |height: f64| ((size.height - height) / 2.0).max(0.0).round();
        let mut right = size.width - GAP_SMALL - BUTTON;
        ctx.run_layout(&mut self.close, Size::new(BUTTON, BUTTON));
        ctx.place_child(&mut self.close, Point::new(right, top(BUTTON)));
        let auto = SizeDef::new(LenDef::MaxContent, LenDef::Fixed(BUTTON.px()));
        let button = ctx.compute_size(&mut self.button, auto, size.into());
        right -= GAP_SMALL + button.width;
        ctx.run_layout(&mut self.button, button);
        ctx.place_child(&mut self.button, Point::new(right, top(button.height)));
        let room = (right - 2.0 * EDGE).max(0.0);
        let auto = SizeDef::new(LenDef::Fixed(room.px()), LenDef::MaxContent);
        let text = ctx.compute_size(&mut self.text, auto, size.into());
        let at = Rect::from_origin_size((EDGE, top(text.height)), (room, text.height));
        ctx.run_layout(&mut self.text, at.size());
        ctx.place_child(&mut self.text, at.origin());
        ctx.set_clip_path(size.to_rect());
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let size = ctx.content_box().size();
        painter.fill(size.to_rect(), BAR).draw();
        let y = size.height - LINE / 2.0;
        let line = Line::new(Point::new(0.0, y), Point::new(size.width, y));
        painter.stroke(line, &Stroke::new(LINE), HAIRLINE).draw();
    }

    fn accessibility_role(&self) -> Role {
        Role::Status
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_live(Live::Polite);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.text.id(), self.button.id(), self.close.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Notice", id = id.trace())
    }
}
