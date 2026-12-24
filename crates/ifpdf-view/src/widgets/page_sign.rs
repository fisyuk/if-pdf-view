//! A sign at the page, the triangle of what is wrong with the file or not drawn or the wrench of
//! what is repaired: a transparent child of the document surface that stands
//! at the sign's box and says what the sign is, by the tooltip and to a screen reader. The surface's
//! overlay paints the sign and the surface takes its press: the child handles no pointer event.
//! It is no focus stop: Pages and the strip have the keyboard's way to Messages.

use masonry::accesskit::{Action, Node, Role};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, CursorIcon, EventCtx, LayoutCtx, MeasureCtx, NoAction,
    PaintCtx, PropertiesMut, PropertiesRef, QueryCtx, RegisterCtx, Update, UpdateCtx, Widget,
    WidgetId, WidgetMut,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size};
use masonry::layout::{LenReq, Length};
use tracing::{Span, trace_span};

use super::tip::{self, Side};
use crate::pointer::Look;
use crate::shell::Input;
use crate::surface::{Surface, SurfaceInput};

/// What a sign says: its name, its tooltip, and the text key of the heading in Messages its press
/// opens Messages at.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Says {
    pub(crate) name: String,
    pub(crate) tip: String,
    pub(crate) heading: &'static str,
}

pub(crate) struct PageSign {
    /// The surface it stands on, which is told when the pointer leaves the sign.
    surface: WidgetId,
    says: Says,
    /// The box around both signs, in this one's coordinates: the tooltip stands clear of it.
    group: Rect,
    look: Look,
}

impl PageSign {
    pub(crate) fn new(surface: WidgetId, says: Says, group: Rect, look: Look) -> PageSign {
        PageSign {
            surface,
            says,
            group,
            look,
        }
    }

    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, says: Says, group: Rect) {
        if this.widget.says != says {
            this.widget.says = says;
            this.ctx.request_accessibility_update();
        }
        this.widget.group = group;
    }

    #[cfg(test)]
    pub(crate) fn says(&self) -> &Says {
        &self.says
    }

    /// The pointer's look over the surface, the sign's too.
    pub(crate) fn look(this: &mut WidgetMut<'_, Self>, look: Look) {
        this.widget.look = look;
        this.ctx.request_cursor_icon_change();
    }
}

impl Widget for PageSign {
    type Action = NoAction;

    fn accepts_tooltips(&self) -> bool {
        true
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == Action::Click {
            let heading = self.says.heading;
            ctx.mutate_later(self.surface, move |mut surface| {
                (surface.ctx).submit_action::<SurfaceInput>(SurfaceInput(Input::Messages(heading)));
            });
            ctx.set_handled();
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::TooltipRequested(_) => {
                tip::show_beside(ctx, &self.says.tip, Side::Under, self.group);
            }
            Update::HoveredChanged(false) => ctx.mutate_later(self.surface, |mut surface| {
                Surface::left(&mut surface.downcast());
            }),
            _ => {}
        }
    }

    fn get_cursor(&self, _ctx: &QueryCtx<'_>, _pos: Point) -> CursorIcon {
        crate::pointer::icon(self.look)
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
        trace_span!("PageSign", id = id.trace())
    }
}
