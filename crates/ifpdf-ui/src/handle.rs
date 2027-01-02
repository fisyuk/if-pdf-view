//! The draggable boundary of a panel: 4 logical pixels wide, a hairline in it. It says where the
//! pointer that pressed it goes; the frame moves it, so it holds no width and no place of its own, but
//! for what a screen reader is told. It is a stop of Tab beside its panel: Left and Right move it
//! by [`STEP`], Home to the panel's least width, End to its greatest; its line is then thicker and in the
//! ring's color. A press of the pointer gives it no focus.

use crate::look;
use crate::look::color::HAIRLINE;
use crate::look::size::BOUNDARY;
use crate::press;
use masonry::accesskit::{Action, ActionData, Node, Orientation, Role};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, CursorIcon, EventCtx, LayoutCtx, MeasureCtx, PaintCtx,
    PointerButton, PointerEvent, PropertiesMut, PropertiesRef, QueryCtx, RegisterCtx, TextEvent,
    Update, UpdateCtx, Widget, WidgetId, WidgetMut,
};
use masonry::dpi::PhysicalPosition;
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use tracing::{Span, trace_span};

use super::strip;

/// How far an arrow moves it, logical pixels.
pub const STEP: f64 = 16.0;

/// What the pointer does with the boundary, with its x in the window: the boundary moves under it,
/// so a distance in the boundary's own coordinates would be wrong. The frame takes every one but a
/// [`Dragged::Released`] that leaves a new width: that one goes on to the window, once a drag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dragged {
    Pressed(f64),
    Moved(f64),
    Released(f64),
    /// The system took the pointer away: the drag leaves nothing.
    Canceled,
    /// A key, or a screen reader, sets the panel's width.
    Stepped(EdgeStep),
}

/// The width a key asks for, from the one drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgeStep {
    By(f64),
    To(f64),
    Least,
    Most,
}

/// The number a screen reader sets: a number, or a text with or without its unit.
pub fn number_of(data: Option<&ActionData>) -> Option<f64> {
    match data? {
        ActionData::NumericValue(number) => Some(*number),
        ActionData::Value(text) => {
            let text = text.trim().trim_end_matches(['%', '°']).trim_end();
            text.replace(',', ".").parse().ok()
        }
        _ => None,
    }
}

/// The boundary; `line` is the hairline's x in it.
pub struct Handle {
    line: f64,
    /// Which way its panel grows: 1 to the right, −1 to the left.
    grows: f64,
    /// The panel's title.
    name: String,
    /// The panel's width as drawn, the least and the greatest.
    width: [f64; 3],
}

impl Handle {
    /// A boundary 4 wide; whether its panel grows as it goes to the right.
    pub fn new(line: f64, right: bool) -> Self {
        Handle {
            line,
            grows: if right { 1.0 } else { -1.0 },
            name: String::new(),
            width: [0.0; 3],
        }
    }

    /// It stands on its panel's other side now: the hairline's x in it, and whether the panel grows as it
    /// goes to the right.
    pub fn set_side(this: &mut WidgetMut<'_, Self>, line: f64, right: bool) {
        this.widget.line = line;
        this.widget.grows = if right { 1.0 } else { -1.0 };
        this.ctx.request_render();
    }

    pub fn set_name(this: &mut WidgetMut<'_, Self>, name: &str) {
        if this.widget.name != name {
            this.widget.name = name.to_string();
            this.ctx.request_accessibility_update();
        }
    }

    pub fn set_width(this: &mut WidgetMut<'_, Self>, width: [f64; 3]) {
        if this.widget.width != width {
            this.widget.width = width;
            this.ctx.request_accessibility_update();
        }
    }
}

impl Widget for Handle {
    type Action = Dragged;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let x =
            |ctx: &EventCtx<'_>, at: PhysicalPosition<f64>| ctx.to_window(ctx.local_position(at)).x;
        let said = match event {
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                ctx.capture_pointer();
                Dragged::Pressed(x(ctx, e.state.position))
            }
            _ if !ctx.is_pointer_capture_target() => return,
            // Let go where no window heard of it: the toolkit still holds the pointer for the boundary.
            PointerEvent::Move(e) if !e.current.buttons.contains(PointerButton::Primary) => {
                ctx.release_pointer();
                Dragged::Canceled
            }
            PointerEvent::Move(e) => Dragged::Moved(x(ctx, e.current.position)),
            PointerEvent::Up(e) => Dragged::Released(x(ctx, e.state.position)),
            PointerEvent::Cancel(_) => Dragged::Canceled,
            _ => return,
        };
        ctx.submit_action::<Dragged>(said);
        ctx.set_handled();
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let TextEvent::Keyboard(key) = event else {
            return;
        };
        let plain = key.state.is_down() && press::plain(key.modifiers);
        let step = match (strip::arrow(event, Axis::Horizontal), &key.key) {
            (Some(right), _) => EdgeStep::By(if right { self.grows } else { -self.grows } * STEP),
            (None, Key::Named(NamedKey::Home)) if plain => EdgeStep::Least,
            (None, Key::Named(NamedKey::End)) if plain => EdgeStep::Most,
            _ => return,
        };
        ctx.submit_action::<Dragged>(Dragged::Stepped(step));
        ctx.set_handled();
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        let step = match event.action {
            Action::Increment => Some(EdgeStep::By(STEP)),
            Action::Decrement => Some(EdgeStep::By(-STEP)),
            Action::SetValue => number_of(event.data.as_ref()).map(EdgeStep::To),
            _ => return,
        };
        if let Some(step) = step {
            ctx.submit_action::<Dragged>(Dragged::Stepped(step));
        }
        ctx.set_handled();
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if let Update::FocusChanged(_) = event {
            ctx.request_render();
        }
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Horizontal, _) => BOUNDARY.px(),
            (Axis::Vertical, LenReq::FitContent(space)) => space,
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let height = ctx.content_box().height();
        let line = Line::new((self.line, 0.0), (self.line, height));
        let (width, color) = match ctx.is_focus_target() {
            true => (2.0, look::color::FOCUS),
            false => (1.0, HAIRLINE),
        };
        painter.stroke(line, &Stroke::new(width), color).draw();
    }

    fn get_cursor(&self, _ctx: &QueryCtx<'_>, _pos: Point) -> CursorIcon {
        CursorIcon::EwResize
    }

    fn accessibility_role(&self) -> Role {
        Role::Splitter
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        node.set_label(self.name.clone());
        node.set_orientation(Orientation::Vertical);
        let [width, least, most] = self.width;
        node.set_numeric_value(width.round());
        node.set_min_numeric_value(least);
        node.set_max_numeric_value(most.round());
        node.set_numeric_value_step(STEP);
        for action in [Action::SetValue, Action::Increment, Action::Decrement] {
            node.add_action(action);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Handle", id = id.trace())
    }
}
