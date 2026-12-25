//! A square of a color with a hairline border, 16 × 16: the
//! Pages drawer's key to the overlay's box colors. no
//! color draws an empty outlined square; up to four colors cut it into quadrants (the "All inks"
//! row); a clickable one (an ink's swatch) acts on a left click, saying its top in the window.
//! It has no accessibility node of
//! its own; the label beside it keeps its own. one
//! of a choice of colors, in a cell with room for the ring of the chosen one, is a button with
//! its color's name.

use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, PaintCtx, PointerButton, PointerEvent,
    PropertiesMut, PropertiesRef, RegisterCtx, Widget, WidgetId,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, RoundedRect, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use super::icon::INK;
use super::sortable::THRESHOLD;

/// A press on a clickable swatch: the swatch's top in the window, and its lower left there, under
/// which the options bar's swatch opens its picker; the
/// widget that had the focus, which the press takes away.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SwatchPressed {
    pub top: f64,
    pub corner: Point,
    pub focused: Option<WidgetId>,
}

/// The square's side, logical pixels.
const SIDE: f64 = 16.0;
/// The cell of one of a choice of colors: the square in its middle, the ring in its margin.
pub(crate) const CHOICE: Size = Size::new(22.0, 24.0);
/// The ring's side and its corners.
const RING: f64 = 21.0;
const RING_CORNERS: f64 = 3.0;

pub(crate) struct Swatch {
    /// No color: an empty square; one: filled; up to four: quadrants left to right, top to
    /// bottom.
    colors: Vec<Color>,
    clickable: bool,
    /// The window's y of a primary press not yet released nor dragged.
    pressed: Option<f64>,
    /// The widget with the focus at that press.
    focused: Option<WidgetId>,
    /// One of a choice of colors: its color's name and whether it is the chosen one.
    choice: Option<(String, bool)>,
}

impl Swatch {
    pub(crate) fn of(colors: &[[u8; 3]], clickable: bool) -> Swatch {
        Swatch {
            colors: colors
                .iter()
                .take(4)
                .map(|&[r, g, b]| Color::from_rgb8(r, g, b))
                .collect(),
            clickable,
            pressed: None,
            focused: None,
            choice: None,
        }
    }

    /// One of a choice of colors, clickable, in a cell of [`CHOICE`]; the `chosen` one ringed.
    pub(crate) fn choice(color: [u8; 3], name: String, chosen: bool) -> Swatch {
        Swatch {
            choice: Some((name, chosen)),
            ..Swatch::of(&[color], true)
        }
    }

    /// The widget a press not yet released took the focus from.
    pub(crate) fn taken_from(&self) -> Option<WidgetId> {
        self.focused.filter(|_| self.pressed.is_some())
    }

    /// The widget's size.
    fn size(&self) -> Size {
        match self.choice {
            Some(_) => CHOICE,
            None => Size::new(SIDE, SIDE),
        }
    }
}

impl Widget for Swatch {
    type Action = SwatchPressed;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if !self.clickable {
            return;
        }
        match event {
            // A Control-press goes on to the row: on macOS it shows the ink alone. A
            // press goes on to a sortable list too: its moves and a dragged release
            // come there as they bubble.
            PointerEvent::Down(e)
                if e.button == Some(PointerButton::Primary) && !e.state.modifiers.ctrl() =>
            {
                ctx.capture_pointer();
                let at = ctx.local_position(e.state.position);
                self.pressed = Some(ctx.to_window(at).y);
                self.focused = ctx.focus_target_id();
            }
            // A move past a drag's threshold started a drag: the press opens nothing, even when
            // let go back near it (after Escape).
            PointerEvent::Move(e) => {
                let y = ctx.to_window(ctx.local_position(e.current.position)).y;
                if self
                    .pressed
                    .is_some_and(|from| (y - from).abs() > THRESHOLD)
                {
                    self.pressed = None;
                }
            }
            PointerEvent::Up(e) if e.button == Some(PointerButton::Primary) => {
                // A press moved more than a drag's threshold is a drag: it opens nothing. In the
                // window: the dragged row carries the swatch along.
                let y = ctx.to_window(ctx.local_position(e.state.position)).y;
                let moved = self
                    .pressed
                    .take()
                    .is_none_or(|from| (y - from).abs() > THRESHOLD);
                if moved {
                    return;
                }
                if ctx.is_active() && ctx.is_hovered() {
                    let top = ctx.to_window(Point::ZERO).y;
                    let corner = ctx.to_window(Point::new(0.0, ctx.content_box().height()));
                    ctx.submit_action::<SwatchPressed>(SwatchPressed {
                        top,
                        corner,
                        focused: self.focused,
                    });
                }
                ctx.set_handled();
            }
            _ => {}
        }
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match axis {
            Axis::Horizontal => self.size().width.px(),
            Axis::Vertical => self.size().height.px(),
        }
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let center = (self.size() / 2.0).to_vec2().to_point();
        let square = Rect::from_center_size(center, (SIDE, SIDE));
        if matches!(self.choice, Some((_, true))) {
            let ring = Rect::from_center_size(center, (RING, RING));
            painter
                .stroke(
                    RoundedRect::from_rect(ring, RING_CORNERS),
                    &Stroke::new(1.0),
                    INK,
                )
                .draw();
        }
        let half = SIDE / 2.0;
        match self.colors.as_slice() {
            [] => {}
            [one] => painter.fill(square, *one).draw(),
            many => {
                for (index, color) in many.iter().enumerate() {
                    let x = square.x0 + (index % 2) as f64 * half;
                    let y = square.y0 + (index / 2) as f64 * half;
                    painter
                        .fill(Rect::new(x, y, x + half, y + half), *color)
                        .draw();
                }
            }
        }
        painter
            .stroke(square.inset(-0.5), &Stroke::new(1.0), INK)
            .draw();
    }

    fn accessibility_role(&self) -> Role {
        match self.choice {
            Some(_) => Role::Button,
            None => Role::GenericContainer,
        }
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        if let Some((name, chosen)) = &self.choice {
            node.set_label(name.clone());
            if *chosen {
                node.set_selected(true);
            }
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Swatch", id = id.trace())
    }
}
