//! A square button that paints an icon: SVG path data in a 24 × 24 box, stroked in the theme's
//! text color, crisp at any scale; a path that does not parse draws an empty box and logs. Its
//! title shows in a tooltip beside it. A [`focusable`](IconButton::focusable) one takes
//! the focus as masonry's `Button` does: at a press and by Tab, Space or Enter pressing it, a ring
//! of 2 around it. An [`eye`](IconButton::eye) is
//! a thin frame, the same in both its states, with a solid eye in it while its thing is shown and
//! nothing while it is hidden.

use std::cell::Cell;

use ifpdf_view_commands::Icon;
use masonry::accesskit::{Action, Node, Role};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, PaintCtx, PointerButton,
    PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Update, UpdateCtx, Widget,
    WidgetId, WidgetMut,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, BezPath, Rect, RoundedRect, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::{Color, Fill};
use masonry::theme::FOCUS_COLOR;
use tracing::{Span, trace_span};

use super::tip::{self, Side};

/// The text color of the frame's icons.
pub(crate) const INK: Color = Color::from_rgb8(0xe6, 0xe6, 0xe6);
/// The highlight of the current tool and the open drawer.
pub(crate) const CURRENT: Color = Color::from_rgb8(0x2f, 0x5f, 0x9e);
/// The highlight under the pointer.
pub(crate) const HOVER: Color = Color::from_rgb8(0x45, 0x45, 0x45);

/// A palette's button at rest: a step lighter than the drawer.
pub(crate) const TILE: Color = Color::from_rgb8(0x33, 0x33, 0x33);

/// The eye in its button's 24 × 24: a solid shape 16 × 10 with a round hole of 6 around a pupil of
/// 2, every side even about the middle, so that its extremes stand on whole pixels at scale 1.
const EYE: &str = "M4 12C7.5 5.33 16.5 5.33 20 12C16.5 18.67 7.5 18.67 4 12Z\
    M9 12A3 3 0 1 0 15 12A3 3 0 1 0 9 12Z\
    M11 12A1 1 0 1 0 13 12A1 1 0 1 0 11 12Z";
/// The eye's frame: from the button's edge to the middle of its line of 1, and its strength over
/// whatever ground the row has.
const CELL: f64 = 2.5;
const CELL_INK: f32 = 0.25;

/// The button was pressed and released over it with the primary button, or by Space or Enter with
/// the focus on it; `twice`: the second click of a double one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pressed {
    pub twice: bool,
}

/// A square icon button.
pub(crate) struct IconButton {
    path: Option<BezPath>,
    /// An eye's button, the eye `path` or, of a hidden thing, none: no icon is stroked.
    eye: bool,
    title: String,
    current: bool,
    /// The button's side and the icon's, logical pixels.
    side: f64,
    icon: f64,
    /// Not enabled: at half opacity, no click, accessible as disabled.
    enabled: bool,
    /// A button of a palette: [`TILE`] at rest; its group's name, which a screen reader
    /// reads after its own.
    palette: Option<String>,
    /// Under the title in its tooltip, and after the group's name for a screen reader.
    note: Option<String>,
    /// The side its tooltip stands on, and what it stands clear of, in the button's coordinates;
    /// none: the button alone.
    tip: Side,
    group: Cell<Option<Rect>>,
    /// Takes the focus.
    focusable: bool,
    /// One choice of several, for a screen reader.
    one_of_several: bool,
}

/// The path of an icon; `None`, logged, when it does not parse.
pub(crate) fn path_of(icon: Icon) -> Option<BezPath> {
    match BezPath::from_svg(icon.0) {
        Ok(path) => Some(path),
        Err(error) => {
            tracing::warn!(path = icon.0, %error, "an icon does not parse");
            None
        }
    }
}

impl IconButton {
    /// Whether it is drawn pressed, as the current tool or mode.
    #[cfg(test)]
    pub(crate) fn current(&self) -> bool {
        self.current
    }

    pub(crate) fn new(icon: Icon, title: &str, current: bool, side: f64, size: f64) -> Self {
        IconButton {
            path: path_of(icon),
            eye: false,
            title: title.to_string(),
            current,
            side,
            icon: size,
            enabled: true,
            palette: None,
            note: None,
            tip: Side::Above,
            group: Cell::new(None),
            focusable: false,
            one_of_several: false,
        }
    }

    /// The eye of a row, 24 × 24: its frame, and the eye in it while the thing is `shown`.
    pub(crate) fn eye(title: &str, shown: bool) -> Self {
        let mut button = IconButton::new(Icon(EYE), title, false, 24.0, 24.0);
        button.eye = true;
        button.path = button.path.filter(|_| shown);
        button
    }

    /// The button at half opacity, never pressed, accessible as disabled.
    pub(crate) fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }

    /// The button as a palette's: a square a step lighter than the drawer, so that a
    /// single icon reads as a button; `group` its group's name, a `note` under its title.
    pub(crate) fn in_palette(mut self, group: String, note: Option<String>) -> Self {
        self.palette = Some(group);
        self.note = note;
        self
    }

    /// The button taking the focus as masonry's `Button` does: at a press
    /// and by Tab; Space or Enter with the focus on it presses it; a ring of 2 drawn around it.
    pub(crate) fn focusable(mut self) -> Self {
        self.focusable = true;
        self
    }

    /// The button as one of a switch's: told as a segment of a
    /// [`Choice`](super::choice::Choice) is, a radio button, the pressed one checked.
    pub(crate) fn one_of_several(mut self) -> Self {
        self.one_of_several = true;
        self
    }

    /// What a press submits.
    fn pressed(ctx: &mut EventCtx<'_>, twice: bool) {
        ctx.submit_action::<Pressed>(Pressed { twice });
    }

    /// The button with its tooltip on this `side`, not above.
    pub(crate) fn tip(mut self, side: Side) -> Self {
        self.tip = side;
        self
    }

    /// Another title and whether it is enabled, in place. The toolkit asks once whether a widget
    /// takes the focus, when it is added, so a `focusable` button that will be enabled at any time
    /// is made enabled.
    pub(crate) fn set(this: &mut WidgetMut<'_, IconButton>, title: String, enabled: bool) {
        this.widget.title = title;
        this.widget.enabled = enabled;
        this.ctx.set_disabled(!enabled);
        this.ctx.request_render();
        this.ctx.request_accessibility_update();
    }

    /// The place of the button's whole group, in the button's coordinates.
    pub(crate) fn set_group(&self, group: Rect) {
        self.group.set(Some(group));
    }
}

impl Widget for IconButton {
    type Action = Pressed;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if !self.enabled {
            return;
        }
        match event {
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                if self.focusable {
                    ctx.request_focus();
                }
                ctx.capture_pointer();
                ctx.request_render();
                ctx.set_handled();
            }
            PointerEvent::Up(e) if e.button == Some(PointerButton::Primary) => {
                if ctx.is_active() && ctx.is_hovered() {
                    Self::pressed(ctx, e.state.count == 2);
                }
                ctx.request_render();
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
        if !self.enabled || !self.focusable {
            return;
        }
        // Pressed at the key's release, as a link is: what it opens takes the keys after it.
        if let TextEvent::Keyboard(key) = event
            && (matches!(&key.key, Key::Character(c) if c == " ")
                || key.key == Key::Named(NamedKey::Enter))
        {
            if key.state.is_up() {
                Self::pressed(ctx, false);
            }
            ctx.set_handled();
        }
    }

    /// A screen reader presses it as the pointer does.
    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if self.enabled && event.action == Action::Click {
            Self::pressed(ctx, false);
        }
    }

    fn accepts_focus(&self) -> bool {
        self.focusable && self.enabled
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::HoveredChanged(_) | Update::ActiveChanged(_) | Update::FocusChanged(_) => {
                ctx.request_render()
            }
            // A button gone from under a resting pointer, as a cross with what it closed, has nothing to
            // tell: the toolkit's timer goes on.
            Update::TooltipRequested(_) if !ctx.is_stashed() => {
                let group = self.group.get().unwrap_or(ctx.content_box());
                let tip = match &self.note {
                    Some(note) => format!("{}\n{note}", self.title),
                    None => self.title.clone(),
                };
                tip::show_beside(ctx, &tip, self.tip, group);
            }
            _ => {}
        }
    }

    fn accepts_tooltips(&self) -> bool {
        true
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
        self.side.px()
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let area = ctx.content_box();
        let back = RoundedRect::from_rect(area, 4.0);
        if self.current {
            painter.fill(back, CURRENT).draw();
        } else if ctx.is_hovered() && self.enabled {
            painter.fill(back, HOVER).draw();
        } else if self.palette.is_some() {
            painter.fill(back, TILE).draw();
        }
        let strength = if self.enabled { 1.0 } else { 0.5 };
        let ink = INK.with_alpha(strength);
        let inset = (area.width().min(area.height()) - self.icon) / 2.0;
        let box_ = Rect::new(inset, inset, inset + self.icon, inset + self.icon);
        match &self.path {
            eye if self.eye => {
                let cell = RoundedRect::from_rect(area.inset(-CELL), 2.0);
                let line = INK.with_alpha(CELL_INK * strength);
                painter.stroke(cell, &Stroke::new(1.0), line).draw();
                if let Some(eye) = eye {
                    painter.fill(eye, ink).fill_rule(Fill::EvenOdd).draw();
                }
            }
            Some(path) => {
                let at = Affine::translate((box_.x0, box_.y0)) * Affine::scale(self.icon / 24.0);
                painter
                    .stroke(at * path.clone(), &Stroke::new(1.5), ink)
                    .draw();
            }
            None => painter.stroke(box_, &Stroke::new(1.0), ink).draw(),
        }
        if ctx.is_focus_target() {
            let ring = RoundedRect::from_rect(area.inset(-1.0), 3.0);
            painter.stroke(ring, &Stroke::new(2.0), FOCUS_COLOR).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        if self.one_of_several {
            Role::RadioButton
        } else {
            Role::Button
        }
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        node.set_label(self.title.clone());
        match (&self.palette, &self.note) {
            (Some(group), Some(note)) => node.set_description(format!("{group}. {note}")),
            (Some(group), None) => node.set_description(group.clone()),
            (None, _) => {}
        }
        if self.enabled {
            node.add_action(Action::Click);
        } else {
            node.set_disabled();
        }
        if self.one_of_several {
            node.set_toggled(self.current.into());
        } else if self.current {
            node.set_selected(true);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("IconButton", id = id.trace())
    }
}
