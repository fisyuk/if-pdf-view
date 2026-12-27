//! What a setting does, under an icon: a small "i" in a circle after the setting's control
//! ([`Explain`]) and the note in the box of the tooltips under it, over it where there is no room.
//! The box shows at once as the pointer comes over the icon, as the icon takes the focus, and by a
//! click, which holds it until the next click, Escape or the focus leaving. The window hears of it
//! by [`ExplainAct`]: Escape is the open box's before any widget's. A turn of the wheel closes it,
//! for the icon moves away.

use masonry::accesskit::{Action, Node, Role};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, MutateCtx, NewWidget,
    NoAction, PaintCtx, PointerButton, PointerEvent, PropertiesMut, PropertiesRef, QueryCtx,
    RegisterCtx, Subwindow, SubwindowType, TextEvent, Update, UpdateCtx, Widget, WidgetId,
    WidgetMut, WidgetPod, WidgetRef, find_widget_under_pointer,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Circle, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length, SizeDef};
use masonry::peniko::Color;
use masonry::properties::Dimensions;
use masonry::widgets::SizedBox;
use tracing::{Span, trace_span};

use super::icon::path_of;
use super::tip::{self, MARK, Side};
use crate::content::SECONDARY;

/// The icon's side, its circle 16 across.
pub(crate) const SIDE: f64 = 20.0;
const SCALE: f64 = 16.0 / 18.0;
/// Between a control and its icon's circle, 12.
const APART: f64 = 10.0;
/// The widest text of the box: a note of three sentences stands in four or five lines.
const WIDTH: f64 = 382.0;
/// The tallest control of one line, whose middle the icon stands at; of a taller one, at the middle
/// of its first line.
const ONE_LINE: f64 = 36.0;
const FIRST_LINE: f64 = 11.0;
const LIT: Color = Color::WHITE;

/// What the window learns from an icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExplainAct {
    /// The focus came: the icon is to be scrolled into view.
    Came,
    /// Its box shows, or no more.
    Open(bool),
}

/// What keeps the box open as the pointer leaves the icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kept {
    #[default]
    No,
    ByFocus,
    ByClick,
}

/// The icon.
pub(crate) struct Explain {
    name: String,
    note: String,
    kept: Kept,
}

impl Explain {
    /// The icon `name` of the text `note`.
    pub(crate) fn new(name: String, note: String) -> Explain {
        Explain {
            name,
            note,
            kept: Kept::No,
        }
    }

    /// Its words in another language, its box closed.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, name: String, note: String) {
        Self::shut(this);
        (this.widget.name, this.widget.note) = (name, note);
        this.ctx.request_accessibility_update();
    }

    /// Closes the box, whatever keeps it.
    pub(crate) fn shut(this: &mut WidgetMut<'_, Self>) {
        this.widget.kept = Kept::No;
        if let Some(id) = this.ctx.get_attached_subwindow::<NoteBox>() {
            this.ctx.remove_subwindow(id);
            this.ctx
                .submit_action::<ExplainAct>(ExplainAct::Open(false));
        }
    }

    /// An open box put where the icon stands now.
    pub(crate) fn follow(this: &mut WidgetMut<'_, Self>) {
        if is_open(&this.ctx) {
            Self::show(this);
        }
    }

    fn show(this: &mut WidgetMut<'_, Self>) {
        // Not left to the toolkit, which as it replaces a box forgets the new one too.
        if let Some(id) = this.ctx.get_attached_subwindow::<NoteBox>() {
            this.ctx.remove_subwindow(id);
        }
        let (note, _) = tip::boxed(this.ctx.text_contexts(), &this.widget.note, WIDTH);
        let shown = NoteBox {
            note: note.to_pod(),
            icon: this.ctx.widget_id(),
            at: (this.ctx.window_transform()).transform_rect_bbox(this.ctx.content_box()),
            place: Rect::ZERO,
        };
        let text = this.widget.note.clone();
        this.ctx.create_attached_subwindow(
            SubwindowType::Tooltip(text),
            NewWidget::new(shown).with_props(Dimensions::STRETCH),
            Point::ZERO,
        );
        this.ctx.submit_action::<ExplainAct>(ExplainAct::Open(true));
    }

    /// A press: by the pointer, over an icon whose box it has just opened, it holds the box and the
    /// next closes it; by a key or a screen reader it opens the box or closes it.
    fn press(this: &mut WidgetMut<'_, Self>, by_pointer: bool) {
        if is_open(&this.ctx) && (!by_pointer || this.widget.kept == Kept::ByClick) {
            return Self::shut(this);
        }
        this.widget.kept = Kept::ByClick;
        Self::show(this);
    }
}

fn is_open(ctx: &MutateCtx<'_>) -> bool {
    ctx.get_attached_subwindow::<NoteBox>().is_some()
}

impl Widget for Explain {
    type Action = ExplainAct;

    fn accepts_focus(&self) -> bool {
        true
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if let PointerEvent::Down(down) = event
            && down.button == Some(PointerButton::Primary)
        {
            ctx.request_focus();
            ctx.mutate_self_later(|mut icon| Explain::press(&mut icon.downcast(), true));
            ctx.set_handled();
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        if let TextEvent::Keyboard(key) = event
            && key.state.is_up()
            && (matches!(&key.key, Key::Character(c) if c == " ")
                || key.key == Key::Named(NamedKey::Enter))
        {
            ctx.mutate_self_later(|mut icon| Explain::press(&mut icon.downcast(), false));
            ctx.set_handled();
        }
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == Action::Click {
            ctx.mutate_self_later(|mut icon| Explain::press(&mut icon.downcast(), false));
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::HoveredChanged(true) => {
                ctx.mutate_self_later(|mut icon| Explain::show(&mut icon.downcast()));
            }
            Update::HoveredChanged(false) if self.kept == Kept::No => {
                ctx.mutate_self_later(|mut icon| Explain::shut(&mut icon.downcast()));
            }
            Update::FocusChanged(true) => {
                if self.kept == Kept::No {
                    self.kept = Kept::ByFocus;
                    ctx.mutate_self_later(|mut icon| Explain::show(&mut icon.downcast()));
                }
                ctx.submit_action::<ExplainAct>(ExplainAct::Came);
            }
            Update::FocusChanged(false) => {
                ctx.mutate_self_later(|mut icon| Explain::shut(&mut icon.downcast()));
            }
            Update::HoveredChanged(false) => {}
            _ => return,
        }
        ctx.request_render();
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
        SIDE.px()
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let focused = ctx.is_focus_target();
        let color = match focused || ctx.is_hovered() {
            true => LIT,
            false => SECONDARY,
        };
        let middle = Point::new(SIDE / 2.0, SIDE / 2.0);
        if let Some(path) = path_of(MARK) {
            let to = Affine::translate(middle.to_vec2())
                * Affine::scale(SCALE)
                * Affine::translate((-12.0, -12.0));
            painter.stroke(to * path, &Stroke::new(1.2), color).draw();
        }
        if focused {
            let ring = Circle::new(middle, SIDE / 2.0 + 1.0);
            let line = Stroke::new(1.5);
            painter
                .stroke(ring, &line, masonry::theme::FOCUS_COLOR)
                .draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Button
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        node.set_description(self.note.clone());
        node.add_action(Action::Click);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Explain", id = id.trace())
    }
}

/// The open box over the whole window, which it learns only as it is laid out; its note alone is
/// something to the pointer, so that a press on it reaches nothing under it.
pub(crate) struct NoteBox {
    note: WidgetPod<SizedBox>,
    icon: WidgetId,
    /// The icon in the window, and the note as laid out.
    at: Rect,
    place: Rect,
}

impl NoteBox {
    /// Where the note stands in the window.
    #[cfg(test)]
    pub(crate) fn place(&self) -> Rect {
        self.place
    }
}

impl Widget for NoteBox {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.note);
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
            LenReq::MinContent | LenReq::MaxContent => Length::ZERO,
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let note = ctx.compute_size(&mut self.note, SizeDef::MAX, size.into());
        let note = note.ceil();
        ctx.run_layout(&mut self.note, note);
        let at = Side::Under.place(self.at, self.at, note, size);
        ctx.place_child(&mut self.note, at);
        self.place = Rect::from_origin_size(at, note);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn find_widget_under_pointer<'c>(
        &'c self,
        ctx: QueryCtx<'c>,
        pos: Point,
    ) -> Option<WidgetRef<'c, dyn Widget>> {
        let over = self.place.contains(ctx.to_local(pos));
        over.then(|| find_widget_under_pointer(self, ctx, pos))
            .flatten()
    }

    fn accessibility_role(&self) -> Role {
        Role::Tooltip
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.note.id()])
    }

    fn as_subwindow(&mut self) -> Option<&mut dyn Subwindow> {
        Some(self)
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("NoteBox", id = id.trace())
    }
}

impl Subwindow for NoteBox {
    fn capture_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if matches!(event, PointerEvent::Scroll(_)) {
            ctx.mutate_later(self.icon, |mut icon| Explain::shut(&mut icon.downcast()));
        }
    }
}

/// A control and its icon after it, or a text and the icon at its end. The control has the room the
/// icon leaves it, and the height is its own.
pub(crate) struct Explained {
    control: WidgetPod<dyn Widget>,
    icon: WidgetPod<Explain>,
    /// What a screen reader says as it comes to a control that has no description of its own: the
    /// group's name and the note.
    group: Option<[String; 2]>,
}

impl Explained {
    pub(crate) fn new(
        control: NewWidget<dyn Widget>,
        icon: NewWidget<Explain>,
        group: Option<[String; 2]>,
    ) -> Explained {
        Explained {
            control: control.to_pod(),
            icon: icon.to_pod(),
            group,
        }
    }
}

impl Widget for Explained {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.control);
        ctx.register_child(&mut self.icon);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let room = APART + SIDE;
        let less = |length: Length| (length.get() - room).max(0.0).px();
        let none = masonry::layout::LayoutSize::NONE;
        match axis {
            Axis::Horizontal => {
                let of = match len_req {
                    LenReq::FitContent(space) => LenReq::FitContent(less(space)),
                    other => other,
                };
                let own =
                    ctx.compute_length(&mut self.control, of.into(), none, axis, cross_length);
                (own.get() + room).px()
            }
            Axis::Vertical => {
                let cross = cross_length.map(less);
                ctx.compute_length(&mut self.control, len_req.into(), none, axis, cross)
            }
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let room = Size::new((size.width - APART - SIDE).max(0.0), size.height);
        let control = ctx.compute_size(&mut self.control, SizeDef::fit(room), room.into());
        ctx.run_layout(&mut self.control, control);
        ctx.place_child(&mut self.control, Point::ORIGIN);
        let line = match control.height <= ONE_LINE {
            true => control.height / 2.0,
            false => FIRST_LINE,
        };
        ctx.run_layout(&mut self.icon, Size::new(SIDE, SIDE));
        let at = Point::new(control.width + APART, line - SIDE / 2.0);
        ctx.place_child(&mut self.icon, at);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        match self.group {
            Some(_) => Role::Group,
            None => Role::GenericContainer,
        }
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        if let Some([name, note]) = &self.group {
            node.set_label(name.clone());
            node.set_description(note.clone());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.control.id(), self.icon.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Explained", id = id.trace())
    }
}
