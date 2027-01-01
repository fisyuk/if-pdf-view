//! The parts of a tree row: [`IconMark`], a 16 × 16 icon of
//! ours stroked in the row's text color, or in the color of its level, with an accessible name
//! (an empty path: an empty slot, still named when its name says something, as the printer's
//! "Does not print"). The row's level and expansion for a screen reader are the row's own
//! (the list's row of an ink); the fold is an [`super::icon::IconButton`] after the indent.

use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, PaintCtx, PropertiesRef, RegisterCtx, Widget,
    WidgetId, WidgetMut,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, BezPath, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use super::icon::path_of;
use crate::look::size::{ICON, STROKE};

/// The mark's side, logical pixels.
const SIDE: f64 = ICON;

pub struct IconMark {
    path: Option<BezPath>,
    color: Color,
    label: String,
}

impl IconMark {
    pub fn new(icon: impl Into<&'static str>, label: String, color: Color) -> Self {
        let icon = icon.into();
        IconMark {
            path: (!icon.is_empty()).then(|| path_of(icon)).flatten(),
            color,
            label,
        }
    }

    /// Another icon and name in the same place and color; the same name keeps the icon.
    pub fn set(this: &mut WidgetMut<'_, Self>, icon: impl Into<&'static str>, label: String) {
        if this.widget.label == label {
            return;
        }
        let color = this.widget.color;
        *this.widget = IconMark::new(icon, label, color);
        this.ctx.request_render();
    }
}

impl Widget for IconMark {
    type Action = ();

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

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        if let Some(path) = &self.path {
            let at = Affine::scale(SIDE / 24.0);
            painter
                .stroke(at * path.clone(), &Stroke::new(STROKE), self.color)
                .draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        if self.label.is_empty() {
            Role::GenericContainer
        } else {
            Role::Image
        }
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        if !self.label.is_empty() {
            node.set_label(self.label.clone());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("IconMark", id = id.trace())
    }
}
