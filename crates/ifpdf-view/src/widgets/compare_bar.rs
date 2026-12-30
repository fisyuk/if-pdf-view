//! The comparison bar: under the row of tabs while the tab shown is linked with another of
//! its window. Swap Files with its key, the switch Blink Files, then "Every", a slider and the value.
//! Where the window is too narrow the slider gives way first, then "Every" with the slider and value;
//! the two buttons stay whole.

use ifpdf_view_commands::{BLINK_EVERY, NavigatorAct};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ActionCtx, ChildrenIds, ErasedAction, LayoutCtx, MeasureCtx, NewWidget, PaintCtx,
    PropertiesMut, PropertiesRef, RegisterCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length, SizeDef};
use tracing::{Span, trace_span};

use super::elided::Elided;
use super::icon::{IconButton, Keys, Pressed};
use super::navigator::ZoomSlider;
use super::tab_row::TABS;
use crate::content::SECONDARY;

/// The bar's height: the row of tabs'.
pub(crate) const COMPARE: f64 = TABS;
/// Before the first and after the last; between two that belong together; before the speed.
const EDGE: f64 = 8.0;
const GAP: f64 = 4.0;
const GROUPS: f64 = 12.0;
/// The slider's width, the least it gives way to, and the room of its value.
const SLIDER: f64 = 160.0;
const LEAST_SLIDER: f64 = 60.0;
const VALUE: f64 = 40.0;
/// Between two speeds of the slider, milliseconds.
const STEP: u32 = 100;

/// The bar as the frame shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CompareShown {
    /// The bar, for a screen reader.
    pub name: String,
    /// The two buttons' words.
    pub swap: String,
    pub blink: String,
    pub blinks: bool,
    pub every_word: String,
    /// How long each file is shown, milliseconds, and in words.
    pub every: u32,
    pub seconds: String,
    /// The slider, for a screen reader.
    pub speed: String,
}

/// What was done with the bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum CompareAct {
    Swap,
    Blink,
    /// Each file is to be shown so long, milliseconds.
    Every(u32),
}

/// Where the knob stands for `every`, 0 to 1.
fn at(every: u32) -> f64 {
    let (least, most) = (*BLINK_EVERY.start(), *BLINK_EVERY.end());
    f64::from(every.saturating_sub(least)) / f64::from(most - least)
}

/// The speed of the knob at `at`, a whole number of steps.
fn every(at: f64) -> u32 {
    let (least, most) = (*BLINK_EVERY.start(), *BLINK_EVERY.end());
    let steps = (at * f64::from(most - least) / f64::from(STEP)).round();
    least + (steps.max(0.0) as u32 * STEP).min(most - least)
}

pub(crate) struct CompareBar {
    swap: WidgetPod<IconButton>,
    blink: WidgetPod<IconButton>,
    word: WidgetPod<Elided>,
    slider: WidgetPod<ZoomSlider>,
    value: WidgetPod<Elided>,
    shown: CompareShown,
}

impl CompareBar {
    pub(crate) fn new() -> CompareBar {
        // Made enabled: the toolkit asks but once whether they take the focus.
        let button = |button: IconButton| NewWidget::new(button.keys(Keys::Stop)).to_pod();
        let text = |color| {
            let text = Elided::new("").open().heard(false);
            NewWidget::new(match color {
                true => text.color(SECONDARY),
                false => text,
            })
            .to_pod()
        };
        let slider = ZoomSlider::new(0.0, String::new(), String::new())
            .with_keys()
            .step(f64::from(STEP) / f64::from(BLINK_EVERY.end() - BLINK_EVERY.start()));
        CompareBar {
            swap: button(IconButton::words("")),
            blink: button(IconButton::words("").switch()),
            word: text(true),
            slider: NewWidget::new(slider).to_pod(),
            value: text(false),
            shown: CompareShown::default(),
        }
    }

    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, shown: &CompareShown) {
        if this.widget.shown == *shown {
            return;
        }
        let widget = &mut *this.widget;
        let mut swap = this.ctx.get_mut(&mut widget.swap);
        IconButton::set(&mut swap, shown.swap.clone(), true);
        drop(swap);
        let mut blink = this.ctx.get_mut(&mut widget.blink);
        IconButton::set(&mut blink, shown.blink.clone(), true);
        IconButton::set_current(&mut blink, shown.blinks);
        drop(blink);
        Elided::set_text(
            &mut this.ctx.get_mut(&mut widget.word),
            shown.every_word.clone(),
        );
        Elided::set_text(
            &mut this.ctx.get_mut(&mut widget.value),
            shown.seconds.clone(),
        );
        let mut slider = this.ctx.get_mut(&mut widget.slider);
        ZoomSlider::named(&mut slider, at(shown.every), &shown.speed, &shown.seconds);
        drop(slider);
        widget.shown = shown.clone();
        this.ctx.request_layout();
        this.ctx.request_accessibility_update();
    }

    /// The swap, the switch of the blinking and the slider: what in the bar a pointer can hold down.
    pub(crate) fn parts(&self) -> [WidgetId; 3] {
        [self.swap.id(), self.blink.id(), self.slider.id()]
    }
}

impl Widget for CompareBar {
    type Action = CompareAct;

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        source: WidgetId,
    ) {
        let act = if source == self.slider.id() {
            match action.downcast_ref::<NavigatorAct>() {
                Some(NavigatorAct::Slide(at)) => {
                    let to = every(*at);
                    (to != self.shown.every).then_some(CompareAct::Every(to))
                }
                _ => None,
            }
        } else if !action.is::<Pressed>() {
            return;
        } else if source == self.swap.id() {
            Some(CompareAct::Swap)
        } else {
            Some(CompareAct::Blink)
        };
        if let Some(act) = act {
            ctx.submit_action::<CompareAct>(act);
        }
        ctx.set_handled();
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.swap);
        ctx.register_child(&mut self.blink);
        ctx.register_child(&mut self.word);
        ctx.register_child(&mut self.slider);
        ctx.register_child(&mut self.value);
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Vertical, _) => COMPARE.px(),
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let middle = |height: f64| ((size.height - height) / 2.0).round();
        let mut x = EDGE;
        for button in [&mut self.swap, &mut self.blink] {
            let auto = LenDef::MaxContent;
            let width = ctx
                .compute_length(button, auto, LayoutSize::NONE, Axis::Horizontal, None)
                .get();
            let own = Size::new(width, 24.0);
            ctx.run_layout(button, own);
            ctx.place_child(button, Point::new(x, middle(own.height)));
            x += width + GAP;
        }
        x += GROUPS - GAP;
        let word = ctx.compute_size(&mut self.word, SizeDef::MAX, size.into());
        let room = size.width - x - word.width - GAP - GAP - VALUE - EDGE;
        let fits = room >= LEAST_SLIDER;
        ctx.set_stashed(&mut self.word, !fits);
        ctx.set_stashed(&mut self.slider, !fits);
        ctx.set_stashed(&mut self.value, !fits);
        if !fits {
            return;
        }
        ctx.run_layout(&mut self.word, word);
        ctx.place_child(&mut self.word, Point::new(x, middle(word.height)));
        x += word.width + GAP;
        let slider = Size::new(room.min(SLIDER), 24.0);
        ctx.run_layout(&mut self.slider, slider);
        ctx.place_child(&mut self.slider, Point::new(x, middle(slider.height)));
        x += slider.width + GAP;
        let value = ctx.compute_size(&mut self.value, SizeDef::MAX, size.into());
        ctx.run_layout(&mut self.value, value);
        ctx.place_child(&mut self.value, Point::new(x, middle(value.height)));
    }

    /// The frame paints the ground and the hairline under each of its top strips.
    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::Group
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.shown.name.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[
            self.swap.id(),
            self.blink.id(),
            self.word.id(),
            self.slider.id(),
            self.value.id(),
        ])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("CompareBar", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slider's steps and the speeds: each of its steps is its own speed, and the ends are the
    /// command's bounds.
    #[test]
    fn a_step_of_the_slider_is_a_speed() {
        let speeds: Vec<u32> = BLINK_EVERY.step_by(STEP as usize).collect();
        assert!(speeds.iter().all(|&speed| every(at(speed)) == speed));
        assert_eq!(every(0.0), 300);
        assert_eq!(every(1.0), 2000);
        let step = f64::from(STEP) / 1700.0;
        assert_eq!(every(at(800) + step), 900);
        assert_eq!(every(at(800) - step), 700);
    }
}
