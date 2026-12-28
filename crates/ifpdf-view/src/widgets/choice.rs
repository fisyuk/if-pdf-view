//! A segmented control: the options as adjoining segments
//! with a #555555 border, the chosen one on #3d5f9e with white text. A segment takes the focus;
//! a click, or Space or Enter while it has the focus, sends `ButtonPress`, which the window maps
//! to the option's invocation by the segment's id. The group is a radio group named by its
//! label, each segment a radio button, the chosen one checked. The chosen option is set in place
//! (`Choice::set_chosen`): the segments, and the focus, stay.

use masonry::accesskit::{Node, Role, Toggled};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, PaintCtx,
    PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Update,
    UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length, SizeDef};
use masonry::peniko::Color;
use masonry::properties::ContentColor;
use masonry::widgets::{ButtonPress, Label};
use tracing::{Span, trace_span};

use crate::widgets::ring;

/// The border of the segments.
pub(crate) const BORDER: Color = Color::from_rgb8(0x55, 0x55, 0x55);
/// The chosen segment's background.
pub(crate) const CHOSEN: Color = Color::from_rgb8(0x3d, 0x5f, 0x9e);
pub(crate) const HOVER: Color = Color::from_rgb8(0x3d, 0x3d, 0x3d);
/// An option's text, and the chosen one's.
pub(crate) const TEXT: Color = Color::from_rgb8(0xdd, 0xdd, 0xdd);
pub(crate) const CHOSEN_TEXT: Color = Color::WHITE;
/// A segment's height and its text's room on each side.
pub(crate) const HEIGHT: f64 = 26.0;
pub(crate) const PAD: f64 = 12.0;

/// One option.
pub(crate) struct Segment {
    label: WidgetPod<Label>,
    text: String,
    chosen: bool,
    last: bool,
}

impl Segment {
    fn new(text: &str, chosen: bool, last: bool) -> Segment {
        let color = if chosen { CHOSEN_TEXT } else { TEXT };
        let label =
            NewWidget::new(Label::new(text.to_string())).with_props(ContentColor::new(color));
        Segment {
            label: label.to_pod(),
            text: text.to_string(),
            chosen,
            last,
        }
    }

    fn set_chosen(this: &mut WidgetMut<'_, Segment>, chosen: bool) {
        if this.widget.chosen == chosen {
            return;
        }
        this.widget.chosen = chosen;
        let color = if chosen { CHOSEN_TEXT } else { TEXT };
        this.ctx
            .get_mut(&mut this.widget.label)
            .insert_prop(ContentColor::new(color));
        this.ctx.request_render();
    }
}

impl Widget for Segment {
    type Action = ButtonPress;

    fn accepts_focus(&self) -> bool {
        true
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(down) if down.button == Some(PointerButton::Primary) => {
                ctx.request_focus();
                ctx.capture_pointer();
                ctx.request_render();
            }
            PointerEvent::Up(up) if up.button == Some(PointerButton::Primary) => {
                if ctx.is_active() && ctx.is_hovered() {
                    ctx.submit_action::<ButtonPress>(ButtonPress { button: up.button });
                }
                ctx.request_render();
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
        use masonry::core::keyboard::{Key, NamedKey};
        if let TextEvent::Keyboard(key) = event
            && key.state.is_up()
            && (matches!(&key.key, Key::Character(c) if c == " ")
                || key.key == Key::Named(NamedKey::Enter))
        {
            ctx.submit_action::<ButtonPress>(ButtonPress { button: None });
            ctx.set_handled();
        }
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == masonry::accesskit::Action::Click {
            ctx.submit_action::<ButtonPress>(ButtonPress { button: None });
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if matches!(
            event,
            Update::HoveredChanged(_) | Update::ActiveChanged(_) | Update::FocusChanged(_)
        ) {
            ctx.request_render();
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.label);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        match axis {
            Axis::Horizontal => {
                let auto: LenDef = len_req.into();
                let context = LayoutSize::maybe(axis.cross(), cross_length);
                let text = ctx.compute_length(&mut self.label, auto, context, axis, cross_length);
                (text.get() + 2.0 * PAD).px()
            }
            Axis::Vertical => HEIGHT.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let text = ctx.compute_size(&mut self.label, SizeDef::fit(size), size.into());
        ctx.run_layout(&mut self.label, text);
        let at = Point::new(
            ((size.width - text.width) / 2.0).max(0.0),
            ((size.height - text.height) / 2.0).max(0.0),
        );
        ctx.place_child(&mut self.label, at);
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let area = ctx.content_box();
        if self.chosen {
            painter.fill(area, CHOSEN).draw();
        } else if ctx.is_hovered() {
            painter.fill(area, HOVER).draw();
        }
        painter
            .stroke(area.inset(-0.5), &Stroke::new(1.0), BORDER)
            .draw();
        if ctx.is_focus_target() {
            // The next one's left border is over its right one.
            let covered = if self.last { 0.0 } else { 1.0 };
            ring::draw(
                painter,
                Rect::new(area.x0, area.y0, area.x1 - covered, area.y1),
            );
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::RadioButton
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        node.set_label(self.text.clone());
        node.set_toggled(if self.chosen {
            Toggled::True
        } else {
            Toggled::False
        });
        node.add_action(masonry::accesskit::Action::Click);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.label.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Segment", id = id.trace())
    }
}

/// How wide the segments are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Fill {
    /// Each as wide as its text, the control as wide as them.
    #[default]
    Text,
    /// Equal parts of the room.
    Equal,
    /// Each as wide as its text, the last one the rest of the room, never less than its text.
    Last,
}

/// The control: its segments side by side.
pub(crate) struct Choice {
    label: String,
    described: Option<String>,
    fill: Fill,
    segments: Vec<WidgetPod<Segment>>,
}

impl Choice {
    /// A choice named `label` of `options`, `chosen` marked; the segments' ids in their order.
    pub(crate) fn new(
        label: &str,
        options: &[String],
        chosen: Option<usize>,
    ) -> (Choice, Vec<WidgetId>) {
        let segments: Vec<NewWidget<Segment>> = options
            .iter()
            .enumerate()
            .map(|(index, text)| {
                let last = index + 1 == options.len();
                NewWidget::new(Segment::new(text, chosen == Some(index), last))
            })
            .collect();
        let ids = segments.iter().map(NewWidget::id).collect();
        let choice = Choice {
            label: label.to_string(),
            described: None,
            fill: Fill::Text,
            segments: segments.into_iter().map(NewWidget::to_pod).collect(),
        };
        (choice, ids)
    }

    /// What a screen reader says of it after its name.
    pub(crate) fn described(mut self, said: Option<String>) -> Choice {
        self.described = said;
        self
    }

    /// Its segments as wide as `fill` says.
    pub(crate) fn filled(mut self, fill: Fill) -> Choice {
        self.fill = fill;
        self
    }

    /// The name and the options' words in another language, set in place.
    pub(crate) fn set_words(this: &mut WidgetMut<'_, Choice>, label: String, options: &[String]) {
        this.widget.label = label;
        for (pod, text) in this.widget.segments.iter_mut().zip(options) {
            let mut segment = this.ctx.get_mut(pod);
            Label::set_text(
                &mut segment.ctx.get_mut(&mut segment.widget.label),
                text.clone(),
            );
            segment.widget.text.clone_from(text);
            segment.ctx.request_accessibility_update();
        }
        this.ctx.request_accessibility_update();
    }

    /// The chosen option set in place.
    pub(crate) fn set_chosen(this: &mut WidgetMut<'_, Choice>, chosen: Option<usize>) {
        for (index, pod) in this.widget.segments.iter_mut().enumerate() {
            let mut segment = this.ctx.get_mut(pod);
            Segment::set_chosen(&mut segment, chosen == Some(index));
        }
    }
}

impl Widget for Choice {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for segment in &mut self.segments {
            ctx.register_child(segment);
        }
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        match axis {
            Axis::Horizontal => {
                let auto: LenDef = len_req.into();
                let context = LayoutSize::maybe(axis.cross(), cross_length);
                let mut width = 0.0;
                for segment in &mut self.segments {
                    width += ctx
                        .compute_length(segment, auto, context, axis, cross_length)
                        .get();
                }
                // Adjoining borders take a pixel from each segment after the first.
                let words = (width - self.segments.len().saturating_sub(1) as f64).px();
                match (len_req, self.fill) {
                    // It widens no list it stands in.
                    (LenReq::MinContent, Fill::Last) => Length::ZERO,
                    (LenReq::FitContent(space), Fill::Last) => space.max(words),
                    (LenReq::FitContent(space), Fill::Equal) => space,
                    _ => width.px(),
                }
            }
            Axis::Vertical => HEIGHT.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (fill, count) = (self.fill, self.segments.len());
        let mut x = 0.0;
        for (at, segment) in self.segments.iter_mut().enumerate() {
            // Adjoining borders take a pixel from each segment after the first.
            let mut wide = match fill {
                Fill::Equal => (size.width + count as f64 - 1.0) / count as f64,
                Fill::Text | Fill::Last => {
                    ctx.compute_size(segment, SizeDef::fit(size), size.into())
                        .width
                }
            };
            if fill == Fill::Last && at + 1 == count {
                wide = wide.max(size.width - x);
            }
            ctx.run_layout(segment, Size::new(wide.max(0.0), size.height));
            // Adjoining: each segment's left border over the last one's right.
            ctx.place_child(segment, Point::new(x, 0.0));
            x += (wide - 1.0).max(0.0);
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::RadioGroup
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.label.clone());
        if let Some(said) = &self.described {
            node.set_description(said.clone());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        self.segments.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Choice", id = id.trace())
    }
}
