//! The slider of a value: a knob on a line, set in place, so a drag outlives every change it makes. It
//! submits [`Slid`].

use masonry::accesskit::{Action, Node, Role};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, PaintCtx, PointerButton,
    PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Update, UpdateCtx, Widget,
    WidgetId, WidgetMut,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Circle, Line, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use crate::icon::INK;
use crate::look;
use crate::ring;
use crate::tip::{self, Side, TipBox};

/// The slider's height, its knob's diameter, the lines right and left of the knob.
const ROW: f64 = look::size::ROW;
const KNOB: f64 = 13.0;
const RAIL: Color = look::color::RAIL;

/// What a slider submits: where its knob is asked to, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slid(pub f64);

/// A slider: its knob at `at`, 0 to 1. The toolkit's own asks for the focus at a press;
/// the keys stay with the document, so this one never does.
pub struct Slider {
    at: f64,
    name: String,
    /// Its value as a text, for a screen reader.
    percent: String,
    /// Whether Tab comes to it and its own keys move it.
    keys: bool,
    /// How far a key or a screen reader moves the knob.
    step: f64,
    /// Its tooltip, if it has one.
    tip: Option<String>,
}

/// How far a key or a screen reader moves the knob, unless the slider has its own.
const STEP: f64 = 0.05;

impl Slider {
    pub fn new(at: f64, name: String, percent: String) -> Slider {
        Slider {
            at,
            name,
            percent,
            keys: false,
            step: STEP,
            tip: None,
        }
    }

    /// Its keys move the knob by `step` of the rail.
    pub fn step(self, step: f64) -> Slider {
        Slider { step, ..self }
    }

    /// The slider with a tooltip, which [`Slider::named`] gives: the toolkit asks once,
    /// when a widget is added, whether it has one.
    pub fn with_tip(self) -> Slider {
        let tip = Some(String::new());
        Slider { tip, ..self }
    }

    pub fn with_keys(self) -> Slider {
        Slider { keys: true, ..self }
    }

    fn slide(&self, ctx: &mut EventCtx<'_>, at: f64) {
        ctx.submit_action::<Slid>(Slid(at.clamp(0.0, 1.0)));
        ctx.set_handled();
    }

    /// [`Slider::set`], its name and its tooltip too.
    /// A tooltip that no longer tells the value goes.
    pub fn named(this: &mut WidgetMut<'_, Self>, at: f64, [name, shown, tip]: [&str; 3]) {
        if this.widget.tip.as_deref().is_some_and(|old| old != tip) {
            this.widget.tip = Some(tip.to_string());
            if let Some(shown) = this.ctx.get_attached_subwindow::<TipBox>() {
                this.ctx.remove_subwindow(shown);
            }
        }
        if this.widget.name != name {
            this.widget.name = name.to_string();
            this.ctx.request_accessibility_update();
        }
        Slider::set(this, at, shown.to_string());
    }

    /// Moves the knob; a drag goes on.
    pub fn set(this: &mut WidgetMut<'_, Self>, at: f64, percent: String) {
        if this.widget.at != at || this.widget.percent != percent {
            this.widget.at = at;
            this.widget.percent = percent;
            this.ctx.request_render();
            this.ctx.request_accessibility_update();
        }
    }
}

impl Widget for Slider {
    type Action = Slid;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let state = match event {
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                ctx.capture_pointer();
                &e.state
            }
            PointerEvent::Move(e) if ctx.is_active() => &e.current,
            _ => return,
        };
        let room = ctx.content_box().width() - KNOB;
        if room > 0.0 {
            let at = (ctx.local_position(state.position).x - KNOB / 2.0) / room;
            ctx.submit_action::<Slid>(Slid(at.clamp(0.0, 1.0)));
        }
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
        if !self.keys || !key.state.is_down() {
            return;
        }
        let Key::Named(named) = &key.key else { return };
        let to = match named {
            NamedKey::ArrowRight | NamedKey::ArrowUp => self.at + self.step,
            NamedKey::ArrowLeft | NamedKey::ArrowDown => self.at - self.step,
            NamedKey::Home => 0.0,
            NamedKey::End => 1.0,
            _ => return,
        };
        self.slide(ctx, to);
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        match event.action {
            Action::Increment if self.keys => self.slide(ctx, self.at + self.step),
            Action::Decrement if self.keys => self.slide(ctx, self.at - self.step),
            _ => {}
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, event: &Update) {
        match (event, &self.tip) {
            (Update::FocusChanged(_), _) => ctx.request_render(),
            // Not in a drag held still: the value stands beside the slider.
            (Update::TooltipRequested(_), Some(tip)) if !ctx.is_active() && !ctx.is_stashed() => {
                tip::show_beside(ctx, tip, Side::Under, ctx.content_box());
            }
            _ => {}
        }
    }

    fn accepts_tooltips(&self) -> bool {
        self.tip.is_some()
    }

    fn accepts_focus(&self) -> bool {
        self.keys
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
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => (2.0 * KNOB).px(),
            (Axis::Vertical, _) => ROW.px(),
        }
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let size = ctx.content_box().size();
        let (left, right) = (KNOB / 2.0, (size.width - KNOB / 2.0).max(KNOB / 2.0));
        let (x, y) = (left + (right - left) * self.at, size.height / 2.0);
        let rail = Line::new((left, y + 0.5), (right, y + 0.5));
        painter.stroke(rail, &Stroke::new(1.0), RAIL).draw();
        let gone = Line::new((left, y), (x, y));
        painter.stroke(gone, &Stroke::new(2.0), INK).draw();
        let knob = Circle::new((x, y), KNOB / 2.0);
        painter.fill(knob, INK).draw();
        if ctx.is_focus_target() {
            ring::draw(painter, size.to_rect());
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Slider
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(1.0);
        node.set_numeric_value(self.at);
        node.set_value(self.percent.clone());
        if self.keys {
            node.add_action(Action::Increment);
            node.add_action(Action::Decrement);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Slider", id = id.trace())
    }
}
