//! The sign of a linked window: a chain at the page's
//! upper left corner, blue while the window moves with the ones linked with it, gray and broken
//! while it moves alone. A transparent child of the document surface, which paints it under the
//! deeper zoom. It takes its own presses: the primary one sets the window apart or links it again,
//! the secondary one opens the menu of the links. The wheel over it is the page's. It is no focus
//! stop, as the other signs at the page are none.

use ifpdf_view_commands::{Icon, Invocation};
use masonry::accesskit::{Action, Node, Role};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, CursorIcon, EventCtx, LayoutCtx, MeasureCtx, NoAction,
    PaintCtx, PointerButton, PointerButtonEvent, PointerEvent, PropertiesMut, PropertiesRef,
    QueryCtx, RegisterCtx, Update, UpdateCtx, Widget, WidgetId, WidgetMut,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Cap, Point, Rect, Size, Stroke, Vec2};
use masonry::layout::{LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use super::icon::{CURRENT, path_of};
use super::tip::{self, Side};
use crate::shell::Input;
use crate::surface::{Surface, SurfaceInput, mods};

/// Whether a press is the right button's, which opens a menu: on macOS one with Control too.
pub(crate) fn right_press(press: &PointerButtonEvent) -> bool {
    match press.button {
        Some(PointerButton::Secondary) => true,
        None | Some(PointerButton::Primary) => {
            cfg!(target_os = "macos") && mods(press.state.modifiers).control
        }
        _ => false,
    }
}

/// The sign's side and its distance from the page area's edges.
pub(crate) const SIDE: f64 = 24.0;
pub(crate) const OFF: f64 = 8.0;

/// The box of the strokes stands so far inside the sign.
const INSET: f64 = 3.0;
const LINKED: Icon = Icon(
    "M7.5 10.5a3 3 0 0 0 4.3 0l2.4-2.4a3 3 0 0 0-4.3-4.3L8.8 4.9\
     M10.5 7.5a3 3 0 0 0-4.3 0L3.8 9.9a3 3 0 0 0 4.3 4.3l1.1-1.1",
);
const BROKEN: Icon = Icon(
    "M12.4 9.5l1.8-1.8a3 3 0 0 0-4.2-4.2L8.2 5.3\
     M5.6 8.5l-1.8 1.8a3 3 0 0 0 4.2 4.2l1.8-1.8M4 4l2 2M12 12l2 2",
);

/// What the sign says and how it looks.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Linked {
    /// The window moves alone for now.
    pub(crate) alone: bool,
    pub(crate) name: String,
    pub(crate) tip: String,
}

/// Draws the sign at `at`.
pub(crate) fn draw(painter: &mut Painter<'_>, at: Rect, alone: bool) {
    let (ground, line, icon) = if alone {
        let (ground, line) = (Color::from_rgb8(0x2b, 0x2b, 0x2b), 0xbb);
        (ground, Color::from_rgb8(line, line, line), BROKEN)
    } else {
        (CURRENT, Color::WHITE, LINKED)
    };
    painter.fill(at.to_rounded_rect(5.0), ground).draw();
    if let Some(path) = path_of(icon) {
        let place = Affine::translate(at.origin().to_vec2() + Vec2::new(INSET, INSET));
        let stroke = Stroke::new(1.8).with_caps(Cap::Round);
        painter.stroke(place * path, &stroke, line).draw();
    }
}

pub(crate) struct Chain {
    /// The surface it stands on: it hands on what a press asks and is told when the pointer leaves.
    surface: WidgetId,
    says: Linked,
    pressed: bool,
}

impl Chain {
    pub(crate) fn new(surface: WidgetId, says: Linked) -> Chain {
        Chain {
            surface,
            says,
            pressed: false,
        }
    }

    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, says: Linked) {
        if this.widget.says != says {
            this.widget.says = says;
            this.ctx.request_accessibility_update();
        }
    }

    /// The window alone, or with the others again.
    fn switch(&self, ctx: &mut EventCtx<'_>) {
        ctx.mutate_later(self.surface, |mut surface| {
            let run = Invocation::bare(ifpdf_view_commands::LINK_ALONE.as_str());
            (surface.ctx).submit_action::<SurfaceInput>(SurfaceInput(Input::Run(run)));
        });
    }
}

impl Widget for Chain {
    type Action = NoAction;

    fn accepts_tooltips(&self) -> bool {
        true
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let primary =
            |button: Option<PointerButton>| matches!(button, None | Some(PointerButton::Primary));
        match event {
            PointerEvent::Down(e) => {
                if right_press(e) {
                    ctx.mutate_later(self.surface, |mut surface| {
                        let corner = surface.downcast::<Surface>().widget.chain_corner();
                        let menu = Input::LinkMenu(corner);
                        (surface.ctx).submit_action::<SurfaceInput>(SurfaceInput(menu));
                    });
                } else if primary(e.button) {
                    self.pressed = true;
                    ctx.capture_pointer();
                }
                ctx.set_handled();
            }
            PointerEvent::Up(e) => {
                let at = ctx.local_position(e.state.position);
                if primary(e.button)
                    && std::mem::take(&mut self.pressed)
                    && ctx.content_box().contains(at)
                {
                    self.switch(ctx);
                }
                ctx.set_handled();
            }
            PointerEvent::Cancel(_) => self.pressed = false,
            PointerEvent::Move(_) => ctx.set_handled(),
            _ => {}
        }
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == Action::Click {
            self.switch(ctx);
            ctx.set_handled();
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::TooltipRequested(_) => {
                let own = Rect::new(0.0, 0.0, SIDE, SIDE);
                tip::show_beside(ctx, &self.says.tip, Side::Under, own);
            }
            Update::HoveredChanged(false) => ctx.mutate_later(self.surface, |mut surface| {
                Surface::left(&mut surface.downcast());
            }),
            _ => {}
        }
    }

    fn get_cursor(&self, _ctx: &QueryCtx<'_>, _pos: Point) -> CursorIcon {
        CursorIcon::Default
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
        Length::ZERO
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::Button
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.says.name.clone());
        node.set_description(self.says.tip.clone());
        node.add_action(Action::Click);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Chain", id = id.trace())
    }
}
