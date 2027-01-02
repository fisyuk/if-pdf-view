//! The main button of a panel: what one opens the panel for, blue and as wide as the panel's content.

use masonry::accesskit::{Action, Node, Role};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, PaintCtx,
    PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Update,
    UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, RoundedRect, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length, SizeDef};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use crate::elided::{Elided, Hint};
use crate::icon::{Pressed, presses};
use crate::look::color::{self, main_button};
use crate::look::size;
use crate::ring;
use crate::tip::{self, Side};

/// What a button says and whether it is to be pressed.
#[derive(Clone, Debug, PartialEq)]
pub struct Says {
    pub label: String,
    pub tip: Option<String>,
    pub enabled: bool,
}

/// A button that fills the width it is given. Out of use it looks as a gray button out of use and keeps
/// the focus, for it is so while what it began goes on.
pub struct MainButton {
    says: Says,
    words: WidgetPod<Elided>,
    /// Whether the words are cut.
    cut: Hint,
}

impl MainButton {
    pub fn new(says: Says) -> MainButton {
        let cut = Hint::new(says.label.clone());
        let words = Elided::says(&cut)
            .semi_bold()
            .heard(false)
            .color(ink(says.enabled));
        MainButton {
            words: NewWidget::new(words).to_pod(),
            says,
            cut,
        }
    }

    /// Says another thing, in place.
    pub fn set(this: &mut WidgetMut<'_, MainButton>, says: Says) {
        if this.widget.says == says {
            return;
        }
        {
            let mut words = this.ctx.get_mut(&mut this.widget.words);
            if **words.widget.text() != *says.label.as_str() {
                Elided::set_text(&mut words, says.label.clone());
            }
            Elided::set_color(&mut words, ink(says.enabled));
        }
        this.widget.says = says;
        this.ctx.request_render();
        this.ctx.request_accessibility_update();
    }

    /// The ground of one that is pressed or under the pointer.
    fn ground(&self, pressed: bool, hovered: bool) -> Color {
        match (self.says.enabled, pressed, hovered) {
            (false, ..) => color::BUTTON_OFF,
            (true, true, _) => main_button::PRESSED,
            (true, false, true) => main_button::HOVER,
            (true, false, false) => color::CURRENT,
        }
    }

    fn pressed(ctx: &mut EventCtx<'_>) {
        ctx.submit_action::<Pressed>(Pressed { twice: false });
    }
}

fn ink(enabled: bool) -> Color {
    match enabled {
        true => color::ON_CURRENT,
        false => color::TEXT_OFF,
    }
}

/// What stands around the words: the padding and the line of a button with words.
fn around() -> Size {
    let (above, beside) = size::BUTTON_PAD;
    let line = size::LINE.get();
    Size::new(2.0 * (beside + line), 2.0 * (above + line))
}

impl Widget for MainButton {
    type Action = Pressed;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                ctx.request_focus();
                ctx.capture_pointer();
                ctx.request_render();
                ctx.set_handled();
            }
            PointerEvent::Up(e) if e.button == Some(PointerButton::Primary) => {
                if self.says.enabled && ctx.is_active() && ctx.is_hovered() {
                    Self::pressed(ctx);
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
        // At the key's release, as an icon's button.
        if let TextEvent::Keyboard(key) = event
            && presses(key)
        {
            if key.state.is_up() && self.says.enabled {
                Self::pressed(ctx);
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
        if self.says.enabled && event.action == Action::Click {
            Self::pressed(ctx);
        }
    }

    /// Out of use too: the focus stays where the person left it.
    fn accepts_focus(&self) -> bool {
        true
    }

    fn accepts_tooltips(&self) -> bool {
        true
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::HoveredChanged(_) | Update::ActiveChanged(_) | Update::FocusChanged(_) => {
                ctx.request_render();
            }
            Update::TooltipRequested(_) if !ctx.is_stashed() => {
                let whole = self.cut.told().map(|_| self.says.label.as_str());
                let says: Vec<&str> = whole.into_iter().chain(self.says.tip.as_deref()).collect();
                if !says.is_empty() {
                    tip::show_beside(ctx, &says.join("\n"), Side::Above, ctx.content_box());
                }
            }
            _ => {}
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.words);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        if let (Axis::Horizontal, LenReq::FitContent(space)) = (axis, len_req) {
            return space;
        }
        let (auto, none) = (LenDef::from(len_req), LayoutSize::NONE);
        let words = ctx.compute_length(&mut self.words, auto, none, axis, None);
        (words.get() + around().get_coord(axis)).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let space = (size - around()).max(Size::ZERO);
        let words = ctx.compute_size(&mut self.words, SizeDef::fit(space), space.into());
        let words = words.min(space);
        ctx.run_layout(&mut self.words, words);
        let at = (size - words) / 2.0;
        ctx.place_child(&mut self.words, Point::new(at.width, at.height));
        ctx.derive_baselines(&self.words);
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let area = ctx.content_box();
        let line = size::LINE.get();
        let edge = RoundedRect::from_rect(area.inset(-line / 2.0), size::CORNERS_BOX);
        let ground = self.ground(ctx.is_active(), ctx.is_hovered());
        painter.fill(edge, ground).draw();
        let around = match self.says.enabled {
            true => ground,
            false => color::button::EDGE,
        };
        painter.stroke(edge, &Stroke::new(line), around).draw();
        if ctx.is_focus_target() {
            ring::draw(painter, area);
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Button
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        node.set_label(self.says.label.clone());
        if let Some(tip) = &self.says.tip {
            node.set_description(tip.clone());
        }
        if self.says.enabled {
            node.add_action(Action::Click);
        } else {
            node.set_disabled();
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.words.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("MainButton", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use masonry::widgets::{Button, Flex};
    use masonry_testing::TestHarness;

    use super::*;
    use crate::testing::{properties, rect_in};



    #[test]
    fn it_fills_the_panel_and_says_its_state() {
        let words = "Run the whole set of checks over every page of the file";
        for (width, cut) in [(240.0, true), (640.0, false)] {
            let says = |enabled| Says {
                label: words.to_string(),
                tip: None,
                enabled,
            };
            let main = NewWidget::new(MainButton::new(says(true)));
            let gray = NewWidget::new(Button::new(NewWidget::new(Elided::new("Run"))));
            let (id, other) = (main.id(), gray.id());
            let column = NewWidget::new(Flex::column().with_fixed(main).with_fixed(gray));
            let window = (width as u32, 200);
            let mut harness = TestHarness::create_with_size(properties(), column, window);
            let area = rect_in(&harness, id);
            assert_eq!(area.width(), width);
            assert_eq!(area.height(), rect_in(&harness, other).height(), "{width}");
            let told = |harness: &TestHarness<Flex>| {
                let widget = harness.get_widget_with_id(id);
                let main = widget.downcast::<MainButton>().unwrap();
                main.inner().cut.told().is_some()
            };
            assert_eq!(told(&harness), cut, "{width}");

            let ground = |harness: &mut TestHarness<Flex>| {
                let at = ((area.x0 + 8.0) as u32, area.center().y as u32);
                harness.render().get_pixel(at.0, at.1).0
            };
            let drawn = |color: Color| color.to_rgba8().to_u8_array();
            let mut seen = Vec::new();
            let pressed = |harness: &mut TestHarness<Flex>| {
                std::iter::from_fn(|| harness.pop_action::<Pressed>()).count()
            };
            seen.push((ground(&mut harness), color::CURRENT));
            harness.mouse_move(area.center());
            seen.push((ground(&mut harness), main_button::HOVER));
            harness.mouse_button_press(Some(PointerButton::Primary));
            seen.push((ground(&mut harness), main_button::PRESSED));
            harness.mouse_button_release(Some(PointerButton::Primary));
            assert_eq!(pressed(&mut harness), 1);
            harness.edit_widget_with_id(id, |mut widget| {
                MainButton::set(&mut widget.downcast::<MainButton>(), says(false));
            });
            seen.push((ground(&mut harness), color::BUTTON_OFF));
            harness.mouse_button_press(Some(PointerButton::Primary));
            harness.mouse_button_release(Some(PointerButton::Primary));
            assert_eq!(pressed(&mut harness), 0, "out of use");
            assert_eq!(harness.focused_widget_id(), Some(id));
            for (at, (seen, color)) in seen.into_iter().enumerate() {
                assert_eq!(seen, drawn(color), "state {at} at {width}");
            }
        }
    }
}
