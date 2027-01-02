//! The root of a panel's own window: the row across the top, a picture ([`PictureView`]), a canvas in
//! its place, a column at the right and the status line, each only where the panel gives it ([`Parts`]).

use std::cell::Cell;
use std::rc::Rc;

use ifpdf_ui::list_row::hold_click;
use ifpdf_ui::listing::{Lay, Listing};
use ifpdf_ui::look;
use ifpdf_ui::look::size::{self, GAP_LARGE, PANEL_MARGIN, TEXT_LINE, middle};
use ifpdf_ui::scroll::Scroll;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ActionCtx, ChildrenIds, ErasedAction, EventCtx, LayoutCtx, MeasureCtx, NewWidget,
    PaintCtx, PointerEvent, PropertiesMut, PropertiesRef, QueryCtx, RegisterCtx, Subwindow,
    TextEvent, Widget, WidgetId, WidgetMut, WidgetPod, WidgetRef, WidgetTag,
    find_widget_under_pointer,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use masonry::properties::types::CrossAxisAlignment;
use masonry::properties::{Gap, Padding};
use masonry::widgets::{Flex, Label, SizedBox};
use tracing::{Span, trace_span};

use crate::inner::focus::{Note, escaped};
use crate::inner::hold::Pointer;
use crate::inner::picture::PictureView;
use crate::inner::second_press::{PressedAgain, SecondPress};

/// The window's color, the side panel's.
pub const WINDOW: Color = look::color::WINDOW;
/// The column's width, the height of the row over the picture with the room over and under it, the
/// status line's height.
const COLUMN: f64 = 280.0;
const TOP: f64 = size::ROW + 2.0 * OVER;
const OVER: f64 = 6.0;
const STATUS: f64 = size::STATUS;
/// Between the column's items.
const GAP: f64 = 6.0;

pub const ROOT: WidgetTag<PanelRoot> = WidgetTag::named("panel window");
pub const ROW: WidgetTag<SizedBox> = WidgetTag::named("panel row");
pub const ITEMS: WidgetTag<Listing> = WidgetTag::named("panel column");
pub const LINE: WidgetTag<Label> = WidgetTag::named("panel status");

/// What the root sees of the window before its widgets do, shared with what the window keeps beside them.
/// Of a panel in the middle of a window made of parts it is the frame's: the toolkit asks the root of a
/// window alone.
#[derive(Clone, Default)]
pub struct Shared {
    pub pointer: Rc<Pointer>,
    pub second: Rc<SecondPress>,
    pub clicked: Rc<Cell<Option<WidgetId>>>,
    pub noted: Note,
}

/// The window's root: the row, the picture, the column and the status line, placed.
pub struct PanelRoot {
    above: WidgetPod<SizedBox>,
    pub picture: WidgetPod<PictureView>,
    canvas: Option<WidgetPod<dyn Widget>>,
    beside: WidgetPod<Scroll<Flex>>,
    status: WidgetPod<SizedBox>,
    parts: Parts,
    /// The row whose click is held back until the field the press leaves has given its text, as a
    /// document window's.
    clicked: Rc<Cell<Option<WidgetId>>>,
    /// Shared with what the window keeps beside its widgets.
    second: Rc<SecondPress>,
    pointer: Rc<Pointer>,
    /// Shared with what the window keeps beside its widgets.
    pub noted: Note,
    /// The least width of the middle it stands in, in a window made of parts: the frame has the status
    /// line and what the root alone is asked. None in a window of its own.
    framed: Option<f64>,
}

/// The parts the panel gives.
#[derive(Clone, Copy, PartialEq)]
pub struct Parts {
    pub above: bool,
    pub picture: bool,
    pub canvas: bool,
    pub beside: bool,
    pub status: bool,
}

impl PanelRoot {
    /// The root with its picture, and its column's list; the panel gives nothing yet. `framed`: it stands
    /// in the middle of a window, of this least width.
    pub fn new(
        picture: NewWidget<PictureView>,
        shared: Shared,
        framed: Option<f64>,
    ) -> (PanelRoot, WidgetId) {
        let Shared {
            pointer,
            second,
            clicked,
            noted,
        } = shared;
        let above = NewWidget::new(SizedBox::empty())
            .with_tag(ROW)
            .with_props(Padding::from_vh(OVER.px(), GAP_LARGE.px()));
        let lay = Lay {
            stretch: true,
            gap: GAP.px(),
        };
        let items = NewWidget::new(Listing::new(String::new(), lay, Vec::new())).with_tag(ITEMS);
        let list = items.id();
        // A sortable list looks for a scroll of the toolkit's column.
        let items = Flex::column()
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_fixed(items);
        let items = NewWidget::new(items)
            .with_props(Padding::from_vh(PANEL_MARGIN.px(), GAP_LARGE.px()))
            .with_props(Gap::ZERO);
        let line = NewWidget::new(look::label("")).with_tag(LINE);
        let pad = Padding::from_vh(middle(STATUS, TEXT_LINE).px(), PANEL_MARGIN.px());
        let status = NewWidget::new(SizedBox::new(line)).with_props(pad);
        let root = PanelRoot {
            above: above.to_pod(),
            picture: picture.to_pod(),
            canvas: None,
            beside: NewWidget::new(Scroll::new(items)).to_pod(),
            status: status.to_pod(),
            parts: Parts {
                above: true,
                // Bound to none yet, it has nobody to tell its size.
                picture: false,
                canvas: false,
                beside: true,
                status: framed.is_none(),
            },
            clicked,
            second,
            pointer,
            noted,
            framed,
        };
        (root, list)
    }

    /// The canvas that was there ends what was begun in it as it goes.
    pub fn set_canvas(this: &mut WidgetMut<'_, Self>, canvas: Option<NewWidget<dyn Widget>>) {
        let new = canvas.map(NewWidget::to_pod);
        if let Some(was) = std::mem::replace(&mut this.widget.canvas, new) {
            this.ctx.remove_child(was);
        }
        this.ctx.children_changed();
    }

    /// Gives the places of the parts left out to the others.
    pub fn set_parts(this: &mut WidgetMut<'_, Self>, parts: Parts) {
        if this.widget.parts != parts {
            this.widget.parts = parts;
            this.ctx.request_layout();
        }
    }
}

impl Widget for PanelRoot {
    type Action = PressedAgain;

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        source: WidgetId,
    ) {
        if self.framed.is_none() {
            hold_click(&self.clicked, ctx, action, source);
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        if self.framed.is_none() {
            escaped(ctx, event, &self.noted);
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.above);
        ctx.register_child(&mut self.picture);
        if let Some(canvas) = &mut self.canvas {
            ctx.register_child(canvas);
        }
        ctx.register_child(&mut self.beside);
        ctx.register_child(&mut self.status);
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
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let mut parts = self.parts;
        // As little as the frame leaves the middle, the column would take all of it.
        let tight = (self.framed).is_some_and(|least| size.width - COLUMN < least);
        if tight && (parts.picture || parts.canvas) {
            parts.beside = false;
        }
        ctx.set_stashed(&mut self.above, !parts.above);
        ctx.set_stashed(&mut self.picture, !parts.picture);
        if let Some(canvas) = &mut self.canvas {
            ctx.set_stashed(canvas, !parts.canvas);
        }
        ctx.set_stashed(&mut self.beside, !parts.beside);
        ctx.set_stashed(&mut self.status, !parts.status);
        let top = if parts.above { TOP } else { 0.0 };
        let status = if parts.status { STATUS } else { 0.0 };
        let middle = (size.height - top - status).max(0.0);
        let column = match parts {
            Parts { beside: false, .. } => 0.0,
            Parts {
                picture: false,
                canvas: false,
                ..
            } => size.width,
            _ => COLUMN.min(size.width),
        };
        let picture = (size.width - column).max(0.0);
        if parts.above {
            ctx.run_layout(&mut self.above, Size::new(size.width, top));
            ctx.place_child(&mut self.above, Point::ORIGIN);
        }
        if parts.picture {
            ctx.run_layout(&mut self.picture, Size::new(picture, middle));
            ctx.place_child(&mut self.picture, Point::new(0.0, top));
        }
        if let Some(canvas) = self.canvas.as_mut().filter(|_| parts.canvas) {
            ctx.run_layout(canvas, Size::new(picture, middle));
            ctx.place_child(canvas, Point::new(0.0, top));
        }
        if parts.beside {
            ctx.run_layout(&mut self.beside, Size::new(column, middle));
            ctx.place_child(&mut self.beside, Point::new(picture, top));
        }
        if parts.status {
            ctx.run_layout(&mut self.status, Size::new(size.width, status));
            ctx.place_child(&mut self.status, Point::new(0.0, top + middle));
        }
        let place = Rect::from_origin_size((picture, top), (column, middle));
        let beside = parts.beside.then(|| (self.beside.id(), place));
        let scrolls = beside.into_iter().collect();
        if self.framed.is_some() {
            self.pointer.inside(scrolls);
        } else {
            self.pointer.placed(ctx, scrolls);
        }
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        painter.fill_rect(ctx.content_box(), WINDOW);
    }

    fn as_subwindow(&mut self) -> Option<&mut dyn Subwindow> {
        Some(self)
    }

    fn find_widget_under_pointer<'c>(
        &'c self,
        ctx: QueryCtx<'c>,
        pos: Point,
    ) -> Option<WidgetRef<'c, dyn Widget>> {
        if self.framed.is_none() && self.second.hides() {
            return None;
        }
        find_widget_under_pointer(self, ctx, pos)
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        let canvas = self.canvas.as_ref().map(WidgetPod::id);
        ([self.above.id(), self.picture.id()].into_iter())
            .chain(canvas)
            .chain([self.beside.id(), self.status.id()])
            .collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("PanelRoot", id = id.trace())
    }
}

/// Sees the second press of a double click on a row before the widget now under the pointer
/// ([`SecondPress`]).
impl Subwindow for PanelRoot {
    fn capture_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        self.pointer.capture(ctx, event);
        if let Some(again) = self.second.capture(event) {
            ctx.submit_action::<PressedAgain>(again);
        }
    }
}
