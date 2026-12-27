//! The tooltips, one box for all: a note's by the pointer ([`show`]), a button's by the
//! button ([`show_beside`]), a setting's by its icon ([`super::explain`]).
//!
//! The mark of a note: a small (i), 16 × 16, in the secondary
//! color; a pointer resting on it shows the note in the toolkit's tooltip, its text wrapped, and a
//! screen reader reads it as the mark's description. The note is set in place: it changes at every
//! zoom step.

use ifpdf_view_commands::Icon;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, BrushIndex, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction,
    PaintCtx, PointerEvent, PropertiesMut, PropertiesRef, QueryCtx, RegisterCtx, StyleSet,
    Subwindow, SubwindowType, Update, UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod, WidgetRef,
};
use masonry::dpi::LogicalPosition;
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Point, Rect, Size, Stroke, Vec2};
use masonry::layout::{AsUnit, LayoutSize, LenReq, Length, SizeDef};
use masonry::parley::{FontContext, LayoutContext};
use masonry::properties::{
    Background, BorderColor, BorderWidth, Dimensions, LineBreaking, Padding,
};
use masonry::theme;
use masonry::widgets::{Label, SizedBox};
use tracing::{Span, trace_span};

use super::elided::lay_text;
use super::icon::path_of;
use super::picker::BACK;
use crate::content::SECONDARY;
use crate::frame::HAIRLINE;

/// The mark's side.
pub(crate) const SIDE: f64 = 16.0;
/// The note's width in the tooltip: one line of some 300 characters is wider than a window.
const WIDTH: f64 = 280.0;
/// The room around the note's text and the line around it all.
const PAD: f64 = 8.0;
const EDGE: f64 = 1.0;
/// Between a button, or its group, and its tooltip.
const OFF: f64 = 6.0;
/// Between a button's tooltip and the window's edges.
const MARGIN: f64 = 8.0;
pub(crate) const MARK: Icon = Icon(
    "M12 3C17 3 21 7 21 12C21 17 17 21 12 21C7 21 3 17 3 12C3 7 7 3 12 3ZM12 11V16.5M12 7.5V8.8",
);

pub(crate) struct Tip {
    name: String,
    note: String,
}

impl Tip {
    /// The mark `name` of the text `note`.
    pub(crate) fn new(name: String, note: String) -> Tip {
        Tip { name, note }
    }

    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, note: String) {
        if this.widget.note != note {
            this.widget.note = note;
            this.ctx.request_accessibility_update();
        }
    }
}

/// The side of a button that its tooltip stands on: the one with no button of the same group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    /// Above, under where there is no room: the palette's and a panel's single buttons.
    Above,
    /// Under, above where there is no room: the toolbar's.
    Under,
    /// Right, left where there is no room: the strip's.
    Right,
    /// Left, right where there is no room: the eyes and the folds of a panel's rows, columns at
    /// its left edge.
    Left,
}

impl Side {
    /// The corner of a tooltip of `size` in a `window`: [`OFF`] from the buttons' `group`,
    /// centered on `button` along the edge, [`MARGIN`] inside the window.
    pub(crate) fn place(self, button: Rect, group: Rect, size: Size, window: Size) -> Point {
        let middle = button.center() - size.to_vec2() / 2.0;
        let above = Point::new(middle.x, group.y0 - OFF - size.height);
        let under = Point::new(middle.x, group.y1 + OFF);
        let right = Point::new(group.x1 + OFF, middle.y);
        let left = Point::new(group.x0 - OFF - size.width, middle.y);
        let last = (window - size).to_vec2() - Vec2::new(MARGIN, MARGIN);
        let inside =
            |at: Point| Point::new(at.x.min(last.x).max(MARGIN), at.y.min(last.y).max(MARGIN));
        let (first, other) = match self {
            Side::Above => (above, under),
            Side::Under => (under, above),
            Side::Right => (right, left),
            Side::Left => (left, right),
        };
        // Whether the window leaves it on its side of the button.
        let fits = |at: Point| match self {
            Side::Above | Side::Under => inside(at).y == at.y,
            Side::Right | Side::Left => inside(at).x == at.x,
        };
        let swap = !fits(first) && fits(other);
        inside(if swap { other } else { first })
    }
}

/// The box of every tooltip and its size: `text` wrapped, `widest` at most, a short one in a box of
/// its own width.
pub(crate) fn boxed(
    (font, layout): (&mut FontContext, &mut LayoutContext<BrushIndex>),
    text: &str,
    widest: f64,
) -> (NewWidget<SizedBox>, Size) {
    let mut styles = StyleSet::new(theme::TEXT_SIZE_NORMAL);
    theme::default_text_styles(&mut styles);
    let line = lay_text(font, layout, &styles, text, None).width();
    let width = widest.min(f64::from(line).ceil() + 1.0);
    let height = lay_text(font, layout, &styles, text, Some(width as f32)).height();
    let around = 2.0 * (PAD + EDGE);
    let size = Size::new(width + around, f64::from(height) + around);
    let label = NewWidget::new(Label::new(text)).with_props(LineBreaking::WordWrap);
    // The toolkit's tooltip has no ground: over the picture its text cannot be read.
    let ground = (
        Background::Color(BACK),
        BorderColor { color: HAIRLINE },
        BorderWidth::all(EDGE.px()),
        Padding::all(PAD.px()),
    );
    let label = SizedBox::new(label).width(size.width.px());
    (NewWidget::new(label).with_props(ground), size)
}

/// The tooltip of `text`, left of the pointer and over it: what asks for it stands by the
/// window's right edge, and the toolkit moves nothing back inside.
pub(crate) fn show(ctx: &mut UpdateCtx<'_>, text: &str, at: LogicalPosition<f64>) {
    let (note, size) = boxed(ctx.text_contexts(), text, WIDTH);
    // Right over what the pointer rests on, so what is under it stays in sight; under it where
    // there is no room above.
    let above = at.y - SIDE - size.height;
    let y = if above > 0.0 { above } else { at.y + SIDE };
    ctx.create_attached_subwindow(
        SubwindowType::Tooltip(text.to_string()),
        TipBox::new(note).prepare(),
        Point::new((at.x - size.width).max(8.0), y),
    );
}

/// The tooltip of the button that asks for it, on its `side`, clear of its `group` (the
/// button's own coordinates).
pub(crate) fn show_beside(ctx: &mut UpdateCtx<'_>, text: &str, side: Side, group: Rect) {
    let (note, _) = boxed(ctx.text_contexts(), text, WIDTH);
    let in_window = ctx.window_transform();
    let beside = Beside {
        note: note.to_pod(),
        side,
        button: in_window.transform_rect_bbox(ctx.content_box()),
        group: in_window.transform_rect_bbox(group),
    };
    let tooltip = TipBox::new(NewWidget::new(beside)).prepare();
    ctx.create_attached_subwindow(
        SubwindowType::Tooltip(text.to_string()),
        tooltip.with_props(Dimensions::STRETCH),
        Point::ZERO,
    );
}

/// The subwindow of a tooltip, as the toolkit's own `Tooltip` (masonry 0.5.0,
/// `src/subwindows/tooltip.rs`): nothing to the pointer, gone at its next event. It goes at the
/// wheel too: what it told of is no longer under it. The event reaches what is under it.
pub(crate) struct TipBox {
    child: WidgetPod<dyn Widget>,
}

impl TipBox {
    fn new(child: NewWidget<impl Widget + ?Sized>) -> TipBox {
        TipBox {
            child: child.with_class("#tooltip").erased().to_pod(),
        }
    }
}

impl Subwindow for TipBox {
    fn capture_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let goes = matches!(
            event,
            PointerEvent::Down(_)
                | PointerEvent::Up(_)
                | PointerEvent::Move(_)
                | PointerEvent::Leave(_)
                | PointerEvent::Scroll(_)
        );
        if goes && let Some(own) = ctx.subwindow_id() {
            ctx.remove_subwindow(own);
        }
    }
}

impl Widget for TipBox {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.child);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross: Option<Length>,
    ) -> Length {
        let context = LayoutSize::maybe(axis.cross(), cross);
        ctx.compute_length(&mut self.child, len_req.into(), context, axis, cross)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let own = ctx.compute_size(&mut self.child, SizeDef::fit(size), size.into());
        ctx.run_layout(&mut self.child, own);
        let at = ((size - own).to_vec2() * 0.5).to_point();
        ctx.place_child(&mut self.child, at);
        ctx.derive_baselines(&self.child);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::Tooltip
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.child.id()])
    }

    fn as_subwindow(&mut self) -> Option<&mut dyn Subwindow> {
        Some(self)
    }

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("TipBox", id = id.trace())
    }
}

/// A button's tooltip over the whole window, which a widget learns only as it is laid out: it
/// places the box and is nothing to the pointer.
struct Beside {
    note: WidgetPod<SizedBox>,
    side: Side,
    /// The button and its group in the window.
    button: Rect,
    group: Rect,
}

impl Widget for Beside {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.note);
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match len_req {
            LenReq::FitContent(space) => space,
            LenReq::MinContent | LenReq::MaxContent => Length::ZERO,
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        // Whole pixels: the toolkit rounds a child's corners one by one.
        let note = ctx.compute_size(&mut self.note, SizeDef::MAX, size.into());
        let note = note.ceil();
        ctx.run_layout(&mut self.note, note);
        let at = self.side.place(self.button, self.group, note, size);
        ctx.place_child(&mut self.note, at);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn find_widget_under_pointer<'c>(
        &'c self,
        _ctx: QueryCtx<'c>,
        _pos: Point,
    ) -> Option<WidgetRef<'c, dyn Widget>> {
        None
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.note.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Beside", id = id.trace())
    }
}

impl Widget for Tip {
    type Action = NoAction;

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        let Update::TooltipRequested(at) = event else {
            return;
        };
        show(ctx, &self.note, *at);
    }

    fn accepts_tooltips(&self) -> bool {
        true
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        SIDE.px()
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        if let Some(path) = path_of(MARK) {
            let path = Affine::scale(SIDE / 24.0) * path;
            painter.stroke(path, &Stroke::new(1.2), SECONDARY).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Image
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        node.set_description(self.note.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Tip", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// no room on a tooltip's own side: it stands on the other one, 6 from the group and
    /// 8 inside the window. The group's buttons stand two by two in a corner of the window; the
    /// tooltip is the one's in the corner.
    #[test]
    fn the_other_side_where_there_is_no_room() {
        let window = Size::new(1000.0, 700.0);
        let size = Size::new(100.0, 36.0);
        let (right, bottom) = (1000.0 - 8.0 - 100.0, 700.0 - 8.0 - 36.0);
        let cases = [
            (Side::Above, (0.0, 0.0), (0.0, 0.0), (8.0, 64.0 + 6.0)),
            (
                Side::Under,
                (936.0, 636.0),
                (968.0, 668.0),
                (right, 636.0 - 6.0 - 36.0),
            ),
            (
                Side::Right,
                (936.0, 0.0),
                (968.0, 0.0),
                (936.0 - 6.0 - 100.0, 8.0),
            ),
            (Side::Left, (0.0, 636.0), (0.0, 668.0), (64.0 + 6.0, bottom)),
        ];
        for (side, group, button, at) in cases {
            let group = Rect::from_origin_size(group, (64.0, 64.0));
            let button = Rect::from_origin_size(button, (32.0, 32.0));
            let placed = side.place(button, group, size, window);
            assert_eq!(placed, Point::from(at), "{side:?}");
        }
    }
}
