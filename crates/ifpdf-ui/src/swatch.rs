//! A square of a color with a hairline border, 16 × 16: the
//! Pages drawer's key to the overlay's box colors. no
//! color draws an empty outlined square; up to four colors cut it into quadrants (the "All inks"
//! row); a clickable one (an ink's swatch) acts on a left click, saying its top in the window,
//! and takes the focus by its [`Keys`], a ring around it:
//! then it is a button with the words beside it for its name.
//! one of a choice of colors, in a cell with room for the
//! ring of the chosen one, is a button with its color's name. One that opens the color picker says so
//! to a screen reader, and one of a choice of colors is then a button, not a radio button.
//! One without words in a list row shows the row's tooltip under a resting pointer.

use crate::look;
use crate::look::size::{DRAG, ICON, ROW};
use masonry::accesskit::{Action, Node, Role};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, PaintCtx, PointerButton,
    PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Update, UpdateCtx, Widget,
    WidgetId,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, RoundedRect, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use super::icon::{INK, Keys, presses};
use super::ring;
use super::tip;

/// A press on a clickable swatch: the swatch's top in the window, and its lower left there, under
/// which the options bar's swatch opens its picker; the
/// widget that had the focus, which the press takes away, or by its key the swatch itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwatchPressed {
    pub top: f64,
    pub corner: Point,
    pub focused: Option<WidgetId>,
}

/// The square's side, logical pixels: it stands in a row as an icon does.
const SIDE: f64 = ICON;
/// The cell of one of a choice of colors: the square in its middle, the ring in its margin.
pub const CHOICE: Size = Size::new(FOCUS, ROW);
/// The ring's side and its corners.
const RING: f64 = SIDE + 5.0;
const RING_CORNERS: f64 = look::size::RING_CORNERS;
/// The outer side of the focus's ring, which has 1 between itself and the square.
const FOCUS: f64 = SIDE + 6.0;
/// The width of a line.
const LINE: f64 = look::size::LINE.get();

pub struct Swatch {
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
    /// Its place in its group, from 0.
    place: Option<usize>,
    /// What a screen reader says after its name of one that opens the color picker.
    opens: Option<String>,
    /// The name of one alone, and how it takes the focus.
    name: String,
    keys: Keys,
    /// Its key is pressed on it. Enter's press closes the picker, and its release, by when the focus is
    /// back, is no press of the swatch.
    held: bool,
    /// The text a resting pointer shows: its row's tooltip, where no words beside it show that.
    tip: Option<String>,
}

impl Swatch {
    pub fn of(colors: &[[u8; 3]], clickable: bool) -> Swatch {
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
            place: None,
            opens: None,
            name: String::new(),
            keys: Keys::None,
            held: false,
            tip: None,
        }
    }

    /// A clickable one by the name `name`, taking the focus so.
    pub fn named(name: &str, colors: &[[u8; 3]], keys: Keys) -> Swatch {
        Swatch {
            name: name.to_string(),
            keys,
            ..Swatch::of(colors, true)
        }
    }

    /// The swatch taking the focus so.
    pub fn keys(self, keys: Keys) -> Swatch {
        Swatch { keys, ..self }
    }

    /// The swatch opening the color picker where `said` tells so.
    pub fn opening(self, said: Option<String>) -> Swatch {
        Swatch {
            opens: said,
            ..self
        }
    }

    /// Shows `tip` under a resting pointer. Before the widget is added: the toolkit asks once whether it
    /// takes a tooltip.
    pub fn set_tip(&mut self, tip: Option<String>) {
        self.tip = tip;
    }

    /// Pressed by its key or a screen reader: as by a click, but the focus comes back to it.
    fn pressed_by_key(ctx: &mut EventCtx<'_>) {
        let focused = Some(ctx.widget_id());
        Swatch::submit(ctx, focused);
    }

    fn submit(ctx: &mut EventCtx<'_>, focused: Option<WidgetId>) {
        let top = ctx.to_window(Point::ZERO).y;
        let corner = ctx.to_window(Point::new(0.0, ctx.content_box().height()));
        ctx.submit_action::<SwatchPressed>(SwatchPressed {
            top,
            corner,
            focused,
        });
    }

    /// One of a choice of colors, clickable, in a cell of [`CHOICE`]; the `chosen` one ringed.
    pub fn choice(color: [u8; 3], name: String, chosen: bool) -> Swatch {
        Swatch {
            choice: Some((name, chosen)),
            ..Swatch::of(&[color], true)
        }
    }

    /// The same, the one at `place` in its group, from 0.
    pub fn placed(self, place: usize) -> Swatch {
        Swatch {
            place: Some(place),
            ..self
        }
    }

    /// Whether a screen reader may press it: by its key, and one of a choice of colors that Tab does not
    /// reach, the color picker's.
    fn pressable(&self) -> bool {
        self.keys != Keys::None || (self.clickable && self.choice.is_some())
    }

    /// The widget a press not yet released took the focus from.
    pub fn taken_from(&self) -> Option<WidgetId> {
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
                // Its own focus goes for good: after the picker the keys are the document's.
                self.focused = ctx.focus_target_id().filter(|id| *id != ctx.widget_id());
                if ctx.is_focus_target() {
                    ctx.resign_focus();
                }
            }
            // A move past a drag's threshold started a drag: the press opens nothing, even when
            // let go back near it (after Escape).
            PointerEvent::Move(e) => {
                let y = ctx.to_window(ctx.local_position(e.current.position)).y;
                if self.pressed.is_some_and(|from| (y - from).abs() > DRAG) {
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
                    .is_none_or(|from| (y - from).abs() > DRAG);
                if moved {
                    return;
                }
                if ctx.is_active() && ctx.is_hovered() {
                    Swatch::submit(ctx, self.focused);
                }
                ctx.set_handled();
            }
            _ => {}
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        if let TextEvent::Keyboard(key) = event
            && ctx.is_focus_target()
            && presses(key)
        {
            let held = std::mem::replace(&mut self.held, key.state.is_down());
            if key.state.is_up() && held {
                Swatch::pressed_by_key(ctx);
            }
            ctx.set_handled();
        }
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if self.pressable() && event.action == Action::Click {
            Swatch::pressed_by_key(ctx);
            ctx.set_handled();
        }
    }

    fn accepts_focus(&self) -> bool {
        self.keys.tabbed()
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::FocusChanged(_) => {
                self.held = false;
                ctx.request_render();
            }
            // Not in a press or a drag held still: the pointer is then the swatch's.
            Update::TooltipRequested(at) if !ctx.is_active() => {
                if let Some(tip) = &self.tip {
                    tip::show(ctx, tip, *at);
                }
            }
            _ => {}
        }
    }

    fn accepts_tooltips(&self) -> bool {
        self.tip.is_some()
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
        ctx: &mut PaintCtx<'_>,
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
                    &Stroke::new(LINE),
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
            .stroke(square.inset(-LINE / 2.0), &Stroke::new(LINE), INK)
            .draw();
        if ctx.is_focus_target() {
            if matches!(self.choice, Some((_, true))) {
                // The chosen one's own ring is under the focus's: it shows inside that one.
                let gap = Rect::from_center_size(center, (SIDE + LINE, SIDE + LINE));
                painter.stroke(gap, &Stroke::new(LINE), INK).draw();
            }
            ring::draw(painter, Rect::from_center_size(center, (FOCUS, FOCUS)));
        }
    }

    fn accessibility_role(&self) -> Role {
        if self.choice.is_some() && self.opens.is_none() {
            Role::RadioButton
        } else if self.keys != Keys::None {
            Role::Button
        } else {
            Role::GenericContainer
        }
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        if self.keys != Keys::None {
            node.set_label(self.name.clone());
            node.add_action(Action::Focus);
        }
        if self.pressable() {
            node.add_action(Action::Click);
        }
        if let Some(place) = self.place {
            node.set_position_in_set(place);
        }
        if let Some((name, chosen)) = &self.choice {
            node.set_label(name.clone());
            if self.opens.is_none() {
                node.set_toggled((*chosen).into());
            }
        }
        // Not as `HasPopup`: with it Windows offers no press of a button that says no expanded state.
        if let Some(said) = &self.opens {
            node.set_description(said.clone());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Swatch", id = id.trace())
    }
}
