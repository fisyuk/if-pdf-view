//! A segmented control: the options as adjoining segments
//! with a #555555 border, the chosen one on #3d5f9e with white text. A click on a segment sends its
//! `ButtonPress`, which the window maps to the option's invocation by the segment's id. The group is a
//! radio group named by its label, each segment a radio button, the chosen one checked. The chosen
//! option is set in place (`Choice::set_chosen`): the segments, and the focus, stay.
//!
//! The control is one stop of Tab, by the W3C pattern for a radio group outside a toolbar
//! (<https://www.w3.org/WAI/ARIA/apg/patterns/radio/>): the group has the focus, and the chosen segment,
//! else the first, stands for it, with the ring around it. An arrow sends the press of the segment
//! beside that one, around the ends too; Space or Enter the press of that one itself.
//!
//! In a panel ([`Fill::Last`]) the words that do not fit side by side go on in the next row:
//! equal columns, [`columns`]. The arrows and a screen reader go by the words' order as before.

use masonry::accesskit::{Action, Node, Role, Toggled};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, PaintCtx,
    PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Update,
    UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length, SizeDef};
use masonry::peniko::Color;
use masonry::widgets::ButtonPress;
use tracing::{Span, trace_span};

use crate::widgets::elided::Elided;
use crate::widgets::line::given;
use crate::widgets::{icon, ring, strip, tip};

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
/// The room a text wider than its segment keeps on each side, its end cut.
const EDGE: f64 = 4.0;

/// One option.
pub(crate) struct Segment {
    label: WidgetPod<Elided>,
    text: String,
    chosen: bool,
    /// Its place among the segments, from 0.
    place: usize,
    /// Whether the end of its text is cut, by the last layout: a resting pointer shows it whole.
    cut: bool,
}

impl Segment {
    fn new(text: &str, chosen: bool, place: usize) -> Segment {
        let color = if chosen { CHOSEN_TEXT } else { TEXT };
        let label = NewWidget::new(Elided::new(text).open().color(color));
        Segment {
            label: label.to_pod(),
            text: text.to_string(),
            chosen,
            place,
            cut: false,
        }
    }

    fn set_chosen(this: &mut WidgetMut<'_, Segment>, chosen: bool) {
        if this.widget.chosen == chosen {
            return;
        }
        this.widget.chosen = chosen;
        let color = if chosen { CHOSEN_TEXT } else { TEXT };
        Elided::set_color(&mut this.ctx.get_mut(&mut this.widget.label), color);
        this.ctx.request_render();
    }
}

impl Widget for Segment {
    type Action = ButtonPress;

    fn accepts_tooltips(&self) -> bool {
        true
    }

    /// The press goes on to the group, which takes the focus.
    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(down) if down.button == Some(PointerButton::Primary) => {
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

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == Action::Click {
            ctx.submit_action::<ButtonPress>(ButtonPress { button: None });
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::HoveredChanged(_) | Update::ActiveChanged(_) => ctx.request_render(),
            Update::TooltipRequested(at) if self.cut => tip::show(ctx, &self.text, *at),
            _ => {}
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
                let beside = if len_req == LenReq::MinContent {
                    EDGE
                } else {
                    PAD
                };
                (text.get() + 2.0 * beside).px()
            }
            Axis::Vertical => HEIGHT.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let whole = ctx.compute_size(&mut self.label, SizeDef::MAX, size.into());
        let room = (size.width - 2.0 * EDGE).max(0.0);
        self.cut = whole.width > room + 0.01;
        let text = Size::new(whole.width.min(room), whole.height);
        ctx.run_layout(&mut self.label, text);
        let at = Point::new(
            (size.width - text.width) / 2.0,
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
        node.set_position_in_set(self.place);
        node.add_action(Action::Click);
        // The toolkit offers it only where a widget accepts the focus, and a node without it is told as
        // one that cannot have it; the group takes it.
        node.add_action(Action::Focus);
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
    /// Each as wide as its text, the last one the rest of the room; where they do not fit in it side by
    /// side, equal parts of it in rows, as [`columns`] says.
    Last,
}

/// How many of the segments `words` wide stand in a row `width` wide: all of them if they fit, else as
/// many equal ones as let the widest in, one at the least. Adjoining, two of them share a border.
fn columns(words: &[f64], width: f64) -> usize {
    // A sum of the same widths comes back with a float's error.
    let width = width + 0.01;
    let count = words.len().max(1);
    if words.iter().sum::<f64>() - (count - 1) as f64 <= width {
        return count;
    }
    let widest = words.iter().copied().fold(0.0, f64::max);
    let fits = |columns: &usize| widest * *columns as f64 - (columns - 1) as f64 <= width;
    (1..count).rev().find(fits).unwrap_or(1)
}

/// The control: its segments side by side, or in rows.
pub(crate) struct Choice {
    label: String,
    described: Option<String>,
    fill: Fill,
    segments: Vec<WidgetPod<Segment>>,
    chosen: Option<usize>,
    /// Where each segment is drawn, as the toolkit rounds it.
    boxes: Vec<Rect>,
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
            .map(|(index, text)| NewWidget::new(Segment::new(text, chosen == Some(index), index)))
            .collect();
        let ids = segments.iter().map(NewWidget::id).collect();
        let choice = Choice {
            label: label.to_string(),
            described: None,
            fill: Fill::Text,
            segments: segments.into_iter().map(NewWidget::to_pod).collect(),
            chosen,
            boxes: Vec::new(),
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
            Elided::set_text(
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
        if this.widget.chosen != chosen {
            this.widget.chosen = chosen;
            this.ctx.request_render();
        }
    }

    /// The words' own widths, each with its room.
    fn words(&mut self, mut width: impl FnMut(&mut WidgetPod<Segment>) -> Length) -> Vec<f64> {
        (self.segments.iter_mut())
            .map(|segment| width(segment).get())
            .collect()
    }

    /// The segments in rows of `columns`, on `width`: the last row's share it among them.
    fn in_rows(&mut self, ctx: &mut LayoutCtx<'_>, columns: usize, width: f64) {
        for (row, segments) in self.segments.chunks_mut(columns).enumerate() {
            let count = segments.len() as f64;
            let wide = ((width + count - 1.0) / count).max(0.0);
            for (at, segment) in segments.iter_mut().enumerate() {
                ctx.run_layout(segment, Size::new(wide, HEIGHT));
                let x = at as f64 * (wide - 1.0).max(0.0);
                let origin = Point::new(x, row as f64 * (HEIGHT - 1.0));
                ctx.place_child(segment, origin);
                let end = origin + ctx.child_size(segment).to_vec2();
                (self.boxes).push(Rect::from_points(origin.round(), end.round()));
            }
        }
    }

    /// The segment that stands for the group: the chosen one, else the first.
    fn stands(&self) -> usize {
        let chosen = self.chosen.filter(|at| *at < self.segments.len());
        chosen.unwrap_or(0)
    }

    /// The segment at `at` sends its press, as by a click.
    fn press(&mut self, ctx: &mut EventCtx<'_>, at: usize) {
        if let Some(segment) = self.segments.get_mut(at) {
            ctx.mutate_child_later(segment, |mut segment| {
                (segment.ctx).submit_action::<ButtonPress>(ButtonPress { button: None });
            });
        }
    }
}

impl Widget for Choice {
    type Action = ();

    fn accepts_focus(&self) -> bool {
        true
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if matches!(event, PointerEvent::Down(down) if down.button == Some(PointerButton::Primary))
        {
            ctx.request_focus();
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let along = |axis| strip::arrow(event, axis);
        let stands = self.stands();
        if let Some(on) = along(Axis::Horizontal).or_else(|| along(Axis::Vertical)) {
            let count = self.segments.len();
            let next = match on {
                true if stands + 1 < count => stands + 1,
                true => 0,
                false => stands.checked_sub(1).unwrap_or(count.saturating_sub(1)),
            };
            if next != stands {
                self.press(ctx, next);
            }
            ctx.set_handled();
        } else if let TextEvent::Keyboard(key) = event
            && icon::presses(key)
        {
            if key.state.is_up() {
                self.press(ctx, stands);
            }
            ctx.set_handled();
        }
    }

    /// The focus asked of a segment comes here: were it left to the toolkit, the segment would have it.
    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == Action::Focus {
            ctx.request_focus();
            ctx.set_handled();
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if let Update::FocusChanged(_) = event {
            ctx.request_render();
        }
    }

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
                // Together they are cut at the room there is, not each.
                let auto = match len_req {
                    LenReq::FitContent(_) => LenDef::MaxContent,
                    _ => auto,
                };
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
                    (LenReq::FitContent(space), Fill::Last | Fill::Equal) => space,
                    (LenReq::FitContent(space), Fill::Text) => width.px().min(space),
                    (_, Fill::Last) => words,
                    _ => width.px(),
                }
            }
            Axis::Vertical => {
                let Some(width) = cross_length.filter(|_| self.fill == Fill::Last) else {
                    return HEIGHT.px();
                };
                let (most, none) = (LenDef::MaxContent, LayoutSize::NONE);
                let words = self.words(|segment| {
                    ctx.compute_length(segment, most, none, Axis::Horizontal, None)
                });
                let rows = words.len().div_ceil(columns(&words, width.get())).max(1);
                // Adjoining borders take a pixel from each row after the first.
                (HEIGHT + (rows - 1) as f64 * (HEIGHT - 1.0)).px()
            }
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (fill, count) = (self.fill, self.segments.len());
        let mut x = 0.0;
        self.boxes.clear();
        if fill == Fill::Last {
            let (most, none) = (LenDef::MaxContent, LayoutSize::NONE);
            let words = self
                .words(|segment| ctx.compute_length(segment, most, none, Axis::Horizontal, None));
            let columns = columns(&words, size.width);
            if columns < count {
                return self.in_rows(ctx, columns, size.width);
            }
        }
        // Adjoining borders take a pixel from each segment after the first.
        let room = size.width + count as f64 - 1.0;
        let wides = match fill {
            Fill::Equal => vec![room / count as f64; count],
            Fill::Text | Fill::Last => {
                let mut asked = |auto: LenDef| {
                    let (none, axis) = (LayoutSize::NONE, Axis::Horizontal);
                    self.words(|segment| ctx.compute_length(segment, auto, none, axis, None))
                };
                let (whole, least) = (asked(LenDef::MaxContent), asked(LenDef::MinContent));
                given(&whole, &least, room)
            }
        };
        for (at, (segment, mut wide)) in self.segments.iter_mut().zip(wides).enumerate() {
            if fill == Fill::Last && at + 1 == count {
                wide = wide.max(size.width - x);
            }
            ctx.run_layout(segment, Size::new(wide.max(0.0), size.height));
            // Adjoining: each segment's left border over the last one's right.
            let origin = Point::new(x, 0.0);
            ctx.place_child(segment, origin);
            let end = origin + ctx.child_size(segment).to_vec2();
            (self.boxes).push(Rect::from_points(origin.round(), end.round()));
            x += (wide - 1.0).max(0.0);
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    /// The ring of the focus, over the segment that stands for the group.
    fn post_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let at = self.stands();
        if ctx.is_focus_target()
            && let Some(area) = self.boxes.get(at)
        {
            // The next one's left border is over its right one, the next row's upper over its lower one.
            let later = self.boxes.get(at + 1..).unwrap_or_default();
            let covered = |over: bool| if over { 1.0 } else { 0.0 };
            let right = covered(later.first().is_some_and(|next| next.y0 == area.y0));
            let under = covered(later.iter().any(|next| next.y0 > area.y0));
            ring::draw(
                painter,
                Rect::new(area.x0, area.y0, area.x1 - right, area.y1 - under),
            );
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::RadioGroup
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.label.clone());
        if let Some(said) = &self.described {
            node.set_description(said.clone());
        }
        // With one stop nothing else tells that there are more.
        node.set_size_of_set(self.segments.len());
        if let Some(stands) = self.segments.get(self.stands()) {
            node.set_active_descendant(stands.id().into());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        self.segments.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Choice", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use masonry::core::keyboard::{Key, KeyState, KeyboardEvent, Modifiers, NamedKey};
    use masonry::core::{Handled, WidgetTag};
    use masonry::theme::default_property_set;
    use masonry::widgets::{Checkbox, Flex};
    use masonry_testing::TestHarness;

    use super::*;
    use crate::testing::acme::ask;
    use crate::testing::{nodes_of, reader};

    const CHOICE: WidgetTag<Choice> = WidgetTag::named("the choice");

    /// Three options between two other stops, the chosen one set by each press as a window does it.
    struct Bench {
        harness: TestHarness<Flex>,
        options: Vec<WidgetId>,
    }

    impl Bench {
        fn new() -> Bench {
            let names = ["One", "Two", "Three"].map(str::to_string);
            let (choice, options) = Choice::new("Choice", &names, None);
            let stop = |name: &str| NewWidget::new(Checkbox::new(false, name));
            let line = Flex::column()
                .with_fixed(stop("Before"))
                .with_fixed(NewWidget::new(choice).with_tag(CHOICE))
                .with_fixed(stop("After"));
            let line = NewWidget::new(line);
            let harness = TestHarness::create_with_size(default_property_set(), line, (300, 100));
            Bench { harness, options }
        }

        /// The options whose press was sent since, by their places; the last is chosen.
        fn sent(&mut self) -> Vec<usize> {
            let mut sent = Vec::new();
            while let Some((_, id)) = self.harness.pop_action::<ButtonPress>() {
                let at = self.options.iter().position(|option| *option == id);
                sent.push(at.expect("an option's"));
            }
            if let Some(last) = sent.last().copied() {
                self.harness.edit_widget(CHOICE, |mut choice| {
                    Choice::set_chosen(&mut choice, Some(last));
                });
            }
            sent
        }

        /// A half of a key, whether it went no further, and what it sent.
        fn key(&mut self, key: Key, state: KeyState, modifiers: Modifiers) -> (bool, Vec<usize>) {
            let event = KeyboardEvent {
                key,
                state,
                modifiers,
                ..KeyboardEvent::default()
            };
            let event = TextEvent::Keyboard(event);
            let handled = self.harness.process_text_event(event) == Handled::Yes;
            (handled, self.sent())
        }

        /// What a screen reader's focus says, and which options are checked.
        fn told(&mut self) -> (Role, String, Vec<usize>) {
            let (role, name) = reader(&mut self.harness);
            let nodes = nodes_of(&mut self.harness, &[Role::RadioButton]);
            let checked = |(_, node): &(_, Node)| node.toggled() == Some(Toggled::True);
            let checked = nodes.iter().enumerate().filter(|(_, node)| checked(node));
            (role, name, checked.map(|(at, _)| at).collect())
        }
    }

    /// one stop of Tab in either direction, on the chosen option, else the first. The
    /// arrows choose the one beside it, held too, and go around the ends; Space presses it, the chosen
    /// one again; the document gets none of these. A screen reader hears the option, its place and how
    /// many there are, and gives the focus to the whole choice by any of them.
    #[test]
    fn a_choice_is_one_stop() {
        use KeyState::{Down, Up};
        let none = Modifiers::empty();
        let named = |key: NamedKey| Key::Named(key);
        let space = || Key::Character(" ".into());
        let says = |name: &str, chosen: &[usize]| {
            let name = name.to_string();
            (Role::RadioButton, name, chosen.to_vec())
        };
        let mut bench = Bench::new();
        let choice = bench.harness.get_widget(CHOICE).id();

        bench.harness.press_tab_key(false);
        bench.harness.press_tab_key(false);
        assert_eq!(bench.told(), says("One", &[]), "none is chosen");
        for sent in [[0], [0]] {
            assert_eq!(bench.key(space(), Down, none), (true, vec![]));
            assert_eq!(bench.key(space(), Up, none), (true, sent.to_vec()));
            assert_eq!(bench.told(), says("One", &[0]));
        }
        for (key, at, name) in [
            (NamedKey::ArrowRight, 1, "Two"),
            (NamedKey::ArrowDown, 2, "Three"),
            (NamedKey::ArrowRight, 0, "One"),
            (NamedKey::ArrowLeft, 2, "Three"),
            (NamedKey::ArrowUp, 1, "Two"),
        ] {
            assert_eq!(bench.key(named(key), Down, none), (true, vec![at]));
            assert_eq!(bench.told(), says(name, &[at]), "{key:?}");
        }
        let right = || named(NamedKey::ArrowRight);
        assert_eq!(bench.key(right(), Down, none), (true, vec![2]));
        assert_eq!(bench.key(right(), Down, none), (true, vec![0]), "held");
        assert_eq!(bench.key(right(), Up, none), (false, vec![]));
        let shifted = bench.key(right(), Down, Modifiers::SHIFT);
        assert_eq!(shifted, (false, vec![]), "another's chord");

        let name = |bench: &mut Bench, back: bool| {
            bench.harness.press_tab_key(back);
            reader(&mut bench.harness).1
        };
        let went = [true, false, false].map(|back| name(&mut bench, back));
        assert_eq!(went, ["Before", "One", "After"]);

        let nodes = nodes_of(&mut bench.harness, &[Role::RadioButton]);
        for (at, (_, node)) in nodes.iter().enumerate() {
            assert_eq!(node.position_in_set(), Some(at));
            for action in [Action::Focus, Action::Click] {
                assert!(node.supports_action(action), "{at}: {action:?}");
            }
        }
        let group = nodes_of(&mut bench.harness, &[Role::RadioGroup]);
        let sizes: Vec<_> = group.iter().map(|(_, node)| node.size_of_set()).collect();
        assert_eq!(sizes, [Some(nodes.len())]);
        let third = bench.options[2];
        ask(&mut bench.harness, third, Action::Focus);
        assert_eq!(bench.harness.focused_widget_id(), Some(choice));
        assert_eq!(bench.told(), says("One", &[0]), "nothing is chosen by it");
        ask(&mut bench.harness, third, Action::Click);
        assert_eq!(bench.sent(), [2]);
    }

    /// how many words stand in a row, and a panel's control of the least width: its height
    /// tells the row under it, and a click there chooses what is drawn there.
    #[test]
    fn words_go_on_in_the_next_row() {
        // Side by side 10 + 20 + 30 + 40 less three borders; else columns of 40, of a border less.
        let four = [10.0, 20.0, 30.0, 40.0];
        for (width, expected) in [
            (97.0, 4),
            (96.0, 2),
            (79.0, 2),
            (78.0, 1),
            (40.0, 1),
            (9.0, 1),
        ] {
            assert_eq!(columns(&four, width), expected, "{width}");
        }
        assert_eq!(columns(&[40.0; 3], 100.0), 2);
        assert_eq!(columns(&[], 100.0), 1);

        const WIDTH: f64 = 148.0;
        let long = "A word no panel of the least width shows whole";
        for (names, rows) in [
            (["Auto", "256", "512", "1024"], 2),
            (["Auto", "256", "512", long], 4),
        ] {
            let names = names.map(str::to_string);
            let (choice, options) = Choice::new("Choice", &names, Some(0));
            let choice = NewWidget::new(choice.filled(Fill::Last)).with_tag(CHOICE);
            let under = NewWidget::new(Checkbox::new(false, "After"));
            let after = under.id();
            let line = NewWidget::new(Flex::column().with_fixed(choice).with_fixed(under));
            let size = (WIDTH as u32, 200);
            let mut harness = TestHarness::create_with_size(default_property_set(), line, size);
            let own = crate::testing::rect_in(&harness, harness.get_widget(CHOICE).id());
            let height = HEIGHT + (rows - 1) as f64 * (HEIGHT - 1.0);
            assert_eq!((own.width(), own.height()), (WIDTH, height));
            assert!(crate::testing::rect_in(&harness, after).y0 >= own.y1);
            for option in options {
                let at = crate::testing::rect_in(&harness, option);
                assert!(own.contains_rect(at), "{at:?} in {own:?}");
                harness.mouse_move(at.center());
                harness.mouse_button_press(Some(PointerButton::Primary));
                harness.mouse_button_release(Some(PointerButton::Primary));
                let sent = harness.pop_action::<ButtonPress>().map(|(_, id)| id);
                assert_eq!(sent, Some(option));
            }
            let segments = harness.get_widget(CHOICE).children();
            let cut = segments.iter().map(|segment| {
                let segment = segment.downcast::<Segment>().expect("a segment");
                segment.inner().cut
            });
            assert_eq!(cut.collect::<Vec<_>>(), names.map(|name| name == long));
        }
    }
}
