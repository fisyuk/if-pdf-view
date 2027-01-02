//! A square button that paints an icon: SVG path data in a 24 × 24 box, stroked in the theme's
//! text color, crisp at any scale; a path that does not parse draws an empty box and logs. Its
//! title shows in a tooltip beside it. How it takes the focus is its [`Keys`]; with it, Space or
//! Enter press it and a ring of 2 is around it. An [`eye`](IconButton::eye) is
//! a thin frame, the same in both its states, with a solid eye in it while its thing is shown and
//! nothing while it is hidden. A button with a [`word`](IconButton::word) has it in place of
//! the icon where its width has the room.

use std::cell::Cell;

use crate::look;
use crate::look::size::{BUTTON, CORNERS, STROKE};
use crate::press::right_press;
use masonry::accesskit::{Action, Node, Role};
use masonry::core::keyboard::{Key, KeyboardEvent, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, BrushIndex, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, PaintCtx,
    PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, StyleSet, TextEvent,
    Update, UpdateCtx, Widget, WidgetId, WidgetMut, render_text,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, BezPath, Rect, RoundedRect, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::parley::Layout;
use masonry::peniko::{Color, Fill};
use tracing::{Span, trace_span};

use super::elided::lay_text;
use super::ring;
use super::tip::{self, Side};

/// The text color of the frame's icons.
pub const INK: Color = look::color::INK;
/// The highlight of the current tool and the open drawer.
pub const CURRENT: Color = look::color::CURRENT;
/// The highlight under the pointer.
pub const HOVER: Color = look::color::HOVER;

/// The line of the eye's frame.
const LINE: f64 = look::size::LINE.get();
/// On each side of a button's word.
pub const WORD_ROOM: f64 = 10.0;

/// A palette's button at rest: a step lighter than the drawer.
pub const TILE: Color = look::color::TILE;

/// The eye on an icon's grid of 24 × 24, which is the whole button: a solid shape 16 × 10 with a round
/// hole of 6 around a pupil of 2, every side even about the middle, so that its extremes stand on whole
/// pixels in a button of 24.
const EYE: &str = "M4 12C7.5 5.33 16.5 5.33 20 12C16.5 18.67 7.5 18.67 4 12Z\
    M9 12A3 3 0 1 0 15 12A3 3 0 1 0 9 12Z\
    M11 12A1 1 0 1 0 13 12A1 1 0 1 0 11 12Z";
/// The eye's frame: from the button's edge to the middle of its line, and its strength over whatever
/// ground the row has.
const CELL: f64 = 2.0 + LINE / 2.0;
const CELL_INK: f32 = 0.25;

/// How a button, a swatch too, takes the focus. Whichever way it has it, Space and Enter press it, or do nothing while
/// it is gray.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Keys {
    /// Not at all.
    #[default]
    None,
    /// As masonry's `Button`: at a press and by Tab.
    Press,
    /// By Tab. A press leaves the keys with the document, and takes the focus off it.
    Stop,
    /// As a stop, but Tab passes it: an arrow leads there, or a screen reader.
    Arrows,
}

impl Keys {
    /// Whether Tab comes to the widget, were it enabled.
    pub fn tabbed(self) -> bool {
        matches!(self, Keys::Press | Keys::Stop)
    }
}

/// Whether the key presses a button: Space or Enter.
pub fn presses(key: &KeyboardEvent) -> bool {
    matches!(&key.key, Key::Character(c) if c == " ") || key.key == Key::Named(NamedKey::Enter)
}

/// The button was pressed and released over it with the primary button, or by Space or Enter with
/// the focus on it; `twice`: the second click of a double one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pressed {
    pub twice: bool,
}

/// The words of a button, in the size of the text beside it, the toolbar's units; and their layout,
/// once built.
struct Word {
    text: String,
    laid: Option<Layout<BrushIndex>>,
}

impl Word {
    /// The width of a button of this icon's `side` with it: always more than `side`, for a button goes
    /// by its width alone.
    fn width(&mut self, ctx: &mut MeasureCtx<'_>, side: f64) -> f64 {
        let laid = self.laid.get_or_insert_with(|| {
            let mut styles = StyleSet::new(look::size::TEXT);
            look::text_styles(&mut styles);
            let (font, layout) = ctx.text_contexts();
            lay_text(font, layout, &styles, &self.text, None)
        });
        (f64::from(laid.width()).ceil() + 2.0 * WORD_ROOM).max(side + 1.0)
    }
}

/// A square icon button.
pub struct IconButton {
    path: Option<BezPath>,
    /// An eye's button, the eye `path` or, of a hidden thing, none: no icon is stroked.
    eye: bool,
    title: String,
    current: bool,
    /// The button's side and the icon's, logical pixels.
    side: f64,
    icon: f64,
    /// Its words, drawn in place of the icon while the button is wider than its icon's side.
    word: Option<Word>,
    /// Not enabled: at half opacity, no click, accessible as disabled.
    enabled: bool,
    /// A button of a palette: [`TILE`] at rest; its group's name, which a screen reader
    /// reads after its own.
    palette: Option<String>,
    /// Under the title in its tooltip, and for a screen reader the description, after the group's
    /// name where there is one.
    note: Option<String>,
    /// The side its tooltip stands on, and what it stands clear of, in the button's coordinates;
    /// none: the button alone.
    tip: Side,
    group: Cell<Option<Rect>>,
    keys: Keys,
    /// One choice of several, for a screen reader.
    one_of_several: bool,
    /// A button that is on or off, for a screen reader.
    switch: bool,
    /// What it stands in opens the menu of a right press on it, which is no press of its own.
    menu_around: bool,
    /// Of a button that opens and closes what is under it: whether that is open, for a screen reader, and
    /// the word for it.
    open: Option<(bool, String)>,
}

/// The path of an icon, given as its SVG path data; `None`, logged, when it does not parse.
pub fn path_of(icon: impl Into<&'static str>) -> Option<BezPath> {
    let icon = icon.into();
    match BezPath::from_svg(icon) {
        Ok(path) => Some(path),
        Err(error) => {
            tracing::warn!(path = icon, %error, "an icon does not parse");
            None
        }
    }
}

impl IconButton {
    /// Whether it is drawn pressed, as the current tool or mode.
    #[cfg(any(test, feature = "testing"))]
    pub fn current(&self) -> bool {
        self.current
    }

    pub fn new(
        icon: impl Into<&'static str>,
        title: &str,
        current: bool,
        side: f64,
        size: f64,
    ) -> Self {
        IconButton {
            path: path_of(icon),
            eye: false,
            title: title.to_string(),
            current,
            side,
            icon: size,
            word: None,
            enabled: true,
            palette: None,
            note: None,
            tip: Side::Above,
            group: Cell::new(None),
            keys: Keys::None,
            one_of_several: false,
            switch: false,
            menu_around: false,
            open: None,
        }
    }

    /// The button with this `word` in place of its icon where there is room for it.
    pub fn word(mut self, word: &str) -> Self {
        self.word = Some(Word {
            text: word.to_string(),
            laid: None,
        });
        self
    }

    /// The button as one that is on or off: told as a switch, drawn pressed while on.
    pub fn switch(mut self) -> Self {
        self.switch = true;
        self
    }

    /// The button with a menu of what it stands in: a right press on it, on macOS one with Control too,
    /// does nothing here and goes on to that.
    pub fn menu_around(mut self) -> Self {
        self.menu_around = true;
        self
    }

    /// Whether the focus can be given to it: by Tab, or only by what leads there.
    pub fn takes_focus(&self) -> bool {
        self.enabled && self.keys != Keys::None
    }

    /// The button as one that folds what is under it, `open` now: told so, and a screen reader opens and
    /// closes it as a row of a tree. The `word` for how it is now is its value where the system has no
    /// other place for it.
    pub fn folding(mut self, open: bool, word: String) -> Self {
        self.open = Some((open, word));
        self
    }

    /// The eye of a row: its frame, and the eye in it while the thing is `shown`.
    pub fn eye(title: &str, shown: bool) -> Self {
        let mut button = IconButton::new(EYE, title, false, BUTTON, BUTTON);
        button.eye = true;
        button.path = button.path.filter(|_| shown);
        button
    }

    /// The button at half opacity, never pressed, accessible as disabled.
    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }

    /// The button as a palette's: a square a step lighter than the drawer, so that a
    /// single icon reads as a button; `group` its group's name, a `note` under its title.
    pub fn in_palette(mut self, group: String, note: Option<String>) -> Self {
        self.palette = Some(group);
        self.note = note;
        self
    }

    /// The button taking the focus as masonry's `Button` does: at a press
    /// and by Tab; Space or Enter with the focus on it presses it; a ring of 2 drawn around it.
    pub fn focusable(self) -> Self {
        self.keys(Keys::Press)
    }

    /// The button taking the focus so.
    pub fn keys(mut self, keys: Keys) -> Self {
        self.keys = keys;
        self
    }

    /// The button as one of a switch's: told as a segment of a
    /// choice in a line is, a radio button, the pressed one checked.
    pub fn one_of_several(mut self) -> Self {
        self.one_of_several = true;
        self
    }

    /// Whether it is drawn pressed, in place.
    pub fn set_current(this: &mut WidgetMut<'_, IconButton>, current: bool) {
        this.widget.current = current;
        this.ctx.request_render();
        this.ctx.request_accessibility_update();
    }

    /// What stands under its title, in place.
    pub fn set_note(this: &mut WidgetMut<'_, IconButton>, note: Option<String>) {
        this.widget.note = note;
        this.ctx.request_accessibility_update();
    }

    /// What a press submits.
    fn pressed(ctx: &mut EventCtx<'_>, twice: bool) {
        ctx.submit_action::<Pressed>(Pressed { twice });
    }

    /// The button with its tooltip on this `side`, not above.
    pub fn tip(mut self, side: Side) -> Self {
        self.tip = side;
        self
    }

    /// Another title and whether it is enabled, in place. The toolkit asks once whether a widget
    /// takes the focus, when it is added, so a `focusable` button that will be enabled at any time
    /// is made enabled.
    pub fn set(this: &mut WidgetMut<'_, IconButton>, title: String, enabled: bool) {
        this.widget.title = title;
        this.widget.enabled = enabled;
        this.ctx.set_disabled(!enabled);
        this.ctx.request_render();
        this.ctx.request_accessibility_update();
    }

    /// The place of the button's whole group, in the button's coordinates.
    pub fn set_group(&self, group: Rect) {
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
            PointerEvent::Down(e) if self.menu_around && right_press(e) => {}
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                if self.keys == Keys::Press {
                    ctx.request_focus();
                } else if ctx.is_focus_target() {
                    ctx.resign_focus();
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
        // Pressed at the key's release, as a link is: what it opens takes the keys after it.
        if let TextEvent::Keyboard(key) = event
            && presses(key)
        {
            // A gray one keeps them all the same: Space would lend the Hand, Enter run its chord.
            if key.state.is_up() && self.enabled {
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
        let open = self.open.as_ref().map(|(open, _)| *open);
        let asked = match event.action {
            Action::Click => true,
            // Windows sends both whichever the node offers.
            Action::Expand => open == Some(false),
            Action::Collapse => open == Some(true),
            _ => false,
        };
        if self.enabled && asked {
            Self::pressed(ctx, false);
        }
    }

    fn accepts_focus(&self) -> bool {
        self.keys.tabbed() && self.enabled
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
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        let side = self.side;
        let word = self.word.as_mut().filter(|_| axis == Axis::Horizontal);
        let whole = word.map_or(side, |word| word.width(ctx, side));
        match len_req {
            LenReq::MaxContent => whole,
            LenReq::FitContent(space) if whole <= space.get() => whole,
            LenReq::FitContent(_) | LenReq::MinContent => side,
        }
        .px()
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let area = ctx.content_box();
        let back = RoundedRect::from_rect(area, CORNERS);
        if self.current {
            painter.fill(back, CURRENT).draw();
        } else if ctx.is_hovered() && self.enabled {
            painter.fill(back, HOVER).draw();
        } else if self.palette.is_some() {
            painter.fill(back, TILE).draw();
        }
        let strength = if self.enabled { 1.0 } else { 0.5 };
        let ink = INK.with_alpha(strength);
        let word = self.word.as_ref().filter(|_| area.width() > self.side);
        if let Some(laid) = word.and_then(|word| word.laid.as_ref()) {
            let size = Size::new(laid.width().into(), laid.height().into());
            let at = (area.size() - size) / 2.0;
            let color = look::color::LABEL.with_alpha(strength);
            let at = Affine::translate((at.width.round(), at.height.round()));
            render_text(painter, at, laid, &[color.into()], true);
            if ctx.is_focus_target() {
                ring::draw(painter, area);
            }
            return;
        }
        let inset = (area.width().min(area.height()) - self.icon) / 2.0;
        let box_ = Rect::new(inset, inset, inset + self.icon, inset + self.icon);
        // From the grid the paths are drawn on.
        let at = Affine::translate((box_.x0, box_.y0)) * Affine::scale(self.icon / 24.0);
        match &self.path {
            eye if self.eye => {
                let cell = RoundedRect::from_rect(area.inset(-CELL), 2.0);
                let line = INK.with_alpha(CELL_INK * strength);
                painter.stroke(cell, &Stroke::new(LINE), line).draw();
                if let Some(eye) = eye {
                    let eye = at * eye.clone();
                    painter.fill(eye, ink).fill_rule(Fill::EvenOdd).draw();
                }
            }
            Some(path) => {
                painter
                    .stroke(at * path.clone(), &Stroke::new(STROKE), ink)
                    .draw();
            }
            None => painter.stroke(box_, &Stroke::new(LINE), ink).draw(),
        }
        if ctx.is_focus_target() {
            ring::draw(painter, area);
        }
    }

    fn accessibility_role(&self) -> Role {
        if self.one_of_several {
            Role::RadioButton
        } else if self.switch {
            Role::Switch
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
            (None, Some(note)) => node.set_description(note.clone()),
            (None, None) => {}
        }
        if self.enabled {
            node.add_action(Action::Click);
        } else {
            node.set_disabled();
        }
        if let Some((open, word)) = &self.open {
            node.set_expanded(*open);
            if cfg!(target_os = "macos") {
                node.set_value(word.clone());
            }
            if self.enabled {
                node.add_action(if *open {
                    Action::Collapse
                } else {
                    Action::Expand
                });
            }
        }
        // The toolkit offers it at a stop of Tab alone.
        if self.keys == Keys::Arrows {
            node.add_action(Action::Focus);
        }
        if self.one_of_several || self.switch {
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
