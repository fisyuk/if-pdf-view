//! A strip of icon buttons is one stop of Tab: its arrows go
//! from a button to the next one that is enabled and shown, and stand still at its ends. [`Strip`] is
//! around a line of the toolkit's; the toolbar and the palette, which lay out by themselves, call
//! [`step`] alone.

use ifpdf_view_commands::Mods;
use masonry::accesskit::{Node, Orientation, Role};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx,
    PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{LayoutSize, LenReq, Length};
use tracing::{Span, trace_span};

use super::icon::Keys;
use crate::keys::mods;

/// How each of a strip's icon buttons takes the keys, by whether it is enabled: Tab stops at the one
/// at `current`, else, and where `current` is none of them, at the first enabled one.
pub(crate) fn keys(enabled: &[bool], current: Option<usize>) -> Vec<Keys> {
    let current = current.filter(|at| *at < enabled.len());
    let stop = current.or_else(|| enabled.iter().position(|on| *on));
    let keys = |at: usize| match Some(at) == stop {
        true => Keys::Stop,
        false => Keys::Arrows,
    };
    (0..enabled.len()).map(keys).collect()
}

/// An arrow along `axis` with no modifier, pressed or held on one of `stops`: the focus goes to the next
/// one there. The arrow goes no further at the end either, so that no panel scrolls by it. Whether it was
/// such an arrow.
pub(crate) fn step(
    ctx: &mut EventCtx<'_>,
    event: &TextEvent,
    axis: Axis,
    stops: &[WidgetId],
) -> bool {
    let Some(on) = arrow(event, axis) else {
        return false;
    };
    let Some(at) = stops.iter().position(|id| *id == ctx.target()) else {
        return false;
    };
    let next = if on {
        at.checked_add(1)
    } else {
        at.checked_sub(1)
    };
    if let Some(next) = next.and_then(|next| stops.get(next)) {
        ctx.set_focus(*next);
    }
    ctx.set_handled();
    true
}

/// Whether the key is an arrow along `axis` pressed with no modifier, and goes on or back.
pub(crate) fn arrow(event: &TextEvent, axis: Axis) -> Option<bool> {
    let TextEvent::Keyboard(key) = event else {
        return None;
    };
    if key.state.is_up() || mods(key.modifiers) != Mods::default() {
        return None;
    }
    match (&key.key, axis) {
        (Key::Named(NamedKey::ArrowRight), Axis::Horizontal)
        | (Key::Named(NamedKey::ArrowDown), Axis::Vertical) => Some(true),
        (Key::Named(NamedKey::ArrowLeft), Axis::Horizontal)
        | (Key::Named(NamedKey::ArrowUp), Axis::Vertical) => Some(false),
        _ => None,
    }
}

/// A line of the toolkit's with a strip's buttons in it.
pub(crate) struct Strip {
    line: WidgetPod<dyn Widget>,
    axis: Axis,
    /// The enabled buttons, in their order.
    stops: Vec<WidgetId>,
    /// What it is called for a screen reader, and whether its buttons are one choice.
    name: String,
    choice: bool,
}

/// Names a node that is around a strip's buttons and tells it which arrows go over them.
pub(crate) fn tell(node: &mut Node, name: &str, axis: Axis) {
    node.set_label(name);
    node.set_orientation(match axis {
        Axis::Horizontal => Orientation::Horizontal,
        Axis::Vertical => Orientation::Vertical,
    });
}

impl Strip {
    pub(crate) fn new(
        line: NewWidget<impl Widget + ?Sized>,
        axis: Axis,
        stops: Vec<WidgetId>,
        name: String,
    ) -> Strip {
        Strip {
            line: line.erased().to_pod(),
            axis,
            stops,
            name,
            choice: false,
        }
    }

    /// Its buttons are one choice, not a toolbar.
    pub(crate) fn of_a_choice(mut self) -> Strip {
        self.choice = true;
        self
    }

    /// It is called `name` now.
    pub(crate) fn set_name(this: &mut WidgetMut<'_, Strip>, name: String) {
        this.widget.name = name;
        this.ctx.request_accessibility_update();
    }

    /// Its line has other buttons now.
    pub(crate) fn set_stops(this: &mut WidgetMut<'_, Strip>, stops: Vec<WidgetId>) {
        this.widget.stops = stops;
    }
}

impl Widget for Strip {
    type Action = NoAction;

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        step(ctx, event, self.axis, &self.stops);
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.line);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let size = LayoutSize::maybe(axis.cross(), cross_length);
        ctx.compute_length(&mut self.line, len_req.into(), size, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.line, size);
        ctx.place_child(&mut self.line, Point::ORIGIN);
        ctx.derive_baselines(&self.line);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        match self.choice {
            true => Role::RadioGroup,
            false => Role::Toolbar,
        }
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        tell(node, &self.name, self.axis);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.line.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Strip", id = id.trace())
    }
}
