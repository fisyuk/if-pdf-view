//! What a program above lays over the page: widgets of its own
//! that stand on the surface over the page's pictures and under everything else the surface draws. This
//! crate does not know what they show: it makes them by [`Lays`], tells them where the page is and
//! draws the rest of itself over them ([`Above`]).

use std::cell::RefCell;
use std::rc::Rc;

use ifpdf_view_commands::CanvasKey;
use ifpdf_view_extension::canvas::PageAt;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, AllowRawMut, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx,
    PropertiesRef, RegisterCtx, Widget, WidgetId, WidgetMut,
};
use masonry::imaging::Painter;
use masonry::imaging::record::Scene;
use masonry::kurbo::{Axis, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use tracing::{Span, trace_span};

/// A canvas over the page.
#[derive(Clone, Debug, PartialEq)]
pub struct OverPage {
    pub key: CanvasKey,
    /// What a screen reader calls it.
    pub name: String,
    /// The mouse is the page's over its areas too: something of the page's own has the say there.
    pub past: bool,
}

/// The makers of those canvases, given by the program above with its other makers.
#[derive(Clone, Copy)]
pub struct Lays {
    /// The widget of one, for the surface of this id.
    pub make: fn(&OverPage, WidgetId) -> NewWidget<dyn Widget>,
    /// The same one as it is now, set in place.
    pub set: fn(WidgetMut<'_, dyn Widget>, &OverPage),
    /// Where the page is now; none where its boxes cannot be read.
    pub place: fn(WidgetMut<'_, dyn Widget>, Option<PageAt>),
}

/// What the surface recorded for [`Above`] to draw.
pub(crate) type Shared = Rc<RefCell<Scene>>;

/// Draws what the surface draws over the page, where canvases lie between the two. The surface records
/// it as it is painted, before its children are: who asks for the surface's paint asks for this one's
/// too.
pub(crate) struct Above(pub(crate) Shared);

impl AllowRawMut for Above {}

impl Widget for Above {
    type Action = NoAction;

    fn accepts_pointer_interaction(&self) -> bool {
        false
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
        0.0.px()
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        painter.replay(&self.0.borrow());
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Above", id = id.trace())
    }
}
