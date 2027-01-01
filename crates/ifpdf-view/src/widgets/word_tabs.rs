//! The tabs over a column of panels: a word each, one of them open, their lines going on in
//! the next one where the column is narrow. Each is drawn as a button with a word. The keys go by the
//! W3C's pattern for tabs (<https://www.w3.org/WAI/ARIA/apg/patterns/tabs/>), a tab opened as the
//! arrow comes to it: the tabs are one stop of Tab, the focus is the row's own, and the tab it stands on
//! is told to a screen reader, as of a choice. Up and Down do as Left and Right, for the tabs stand in
//! lines.

use masonry::accesskit::{Action, Node, Role};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction,
    PaintCtx, PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, TextEvent,
    Update, UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, RoundedRect, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use tracing::{Span, trace_span};

use super::elided::{Elided, Hint};
use super::icon::{self, CURRENT, HOVER, Pressed, WORD_ROOM};
use super::tip::{self, Side};
use super::{ring, strip};
use ifpdf_ui::look::size::{BUTTON, CORNERS, GAP_SMALL, PANEL_MARGIN};

/// A tab as it is to be: what it is known by, its word, and the title, which says more.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WordTab {
    pub id: String,
    pub word: String,
    pub title: String,
    pub open: bool,
}

/// One tab.
struct Tab {
    of: WordTab,
    /// Its place among the tabs, from 1.
    place: usize,
    word: WidgetPod<Elided>,
    hint: Hint,
}

impl Tab {
    fn new(of: WordTab, place: usize) -> Tab {
        let hint = Hint::new(of.word.clone());
        // The tab itself is named for a screen reader.
        let word = Elided::says(&hint).open().heard(false);
        Tab {
            of,
            place,
            word: NewWidget::new(word).to_pod(),
            hint,
        }
    }

    /// What a resting pointer is shown: a word that is cut, and a title that says more than it.
    fn tip(&self) -> Option<String> {
        let more = Some(&self.of.title).filter(|title| **title != self.of.word);
        match (self.hint.told(), more) {
            (Some(word), Some(title)) => Some(format!("{word}\n{title}")),
            (word, title) => word.map(str::to_string).or(title.cloned()),
        }
    }
}

impl Widget for Tab {
    type Action = Pressed;

    fn accepts_tooltips(&self) -> bool {
        true
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            // The row has it too: it lets the focus go.
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                ctx.capture_pointer();
                ctx.request_render();
            }
            PointerEvent::Up(e) if e.button == Some(PointerButton::Primary) => {
                if ctx.is_active() && ctx.is_hovered() {
                    let twice = e.state.count == 2;
                    ctx.submit_action::<Pressed>(Pressed { twice });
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
            ctx.submit_action::<Pressed>(Pressed { twice: false });
            ctx.set_handled();
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::HoveredChanged(_) | Update::ActiveChanged(_) => ctx.request_render(),
            Update::TooltipRequested(_) if !ctx.is_stashed() => {
                if let Some(tip) = self.tip() {
                    let own = ctx.content_box();
                    tip::show_beside(ctx, &tip, Side::Under, own);
                }
            }
            _ => {}
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.word);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        if axis == Axis::Vertical {
            return BUTTON.px();
        }
        let (most, none) = (LenDef::MaxContent, LayoutSize::NONE);
        let word = ctx.compute_length(&mut self.word, most, none, axis, None);
        (word.get().ceil() + 2.0 * WORD_ROOM).max(BUTTON).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (most, none) = (LenDef::MaxContent, LayoutSize::NONE);
        let word = &mut self.word;
        let high = ctx.compute_length(word, most, none, Axis::Vertical, None);
        let wide = ctx.compute_length(word, most, none, Axis::Horizontal, None);
        let wide = (wide.get().ceil()).min((size.width - 2.0 * WORD_ROOM).max(0.0));
        ctx.run_layout(word, Size::new(wide, high.get()));
        let at = Point::new((size.width - wide) / 2.0, (size.height - high.get()) / 2.0);
        ctx.place_child(word, at.round());
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let back = RoundedRect::from_rect(ctx.content_box(), CORNERS);
        if self.of.open {
            painter.fill(back, CURRENT).draw();
        } else if ctx.is_hovered() {
            painter.fill(back, HOVER).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Tab
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.of.title.clone());
        node.set_selected(self.of.open);
        node.set_position_in_set(self.place);
        node.add_action(Action::Click);
        node.add_action(Action::Focus);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.word.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("WordTab", id = id.trace())
    }
}

/// The tabs, in their order.
pub(crate) struct WordTabs {
    /// What they are called for a screen reader.
    name: String,
    tabs: Vec<(WordTab, WidgetPod<Tab>)>,
    /// The tab the focus stands on, where that may be another than the open one.
    at: Option<String>,
    /// Their boxes at the last layout.
    boxes: Vec<Rect>,
}

impl WordTabs {
    pub(crate) fn new(name: String) -> WordTabs {
        WordTabs {
            name,
            tabs: Vec::new(),
            at: None,
            boxes: Vec::new(),
        }
    }

    /// They are called `name` now.
    pub(crate) fn set_name(this: &mut WidgetMut<'_, Self>, name: String) {
        this.widget.name = name;
        this.ctx.request_accessibility_update();
    }

    /// The tabs are these now. One that stays keeps its widget, with a tooltip over it, and the focus
    /// stays on the tab it stands on while there is one.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, tabs: &[WordTab]) {
        if this.widget.tabs.iter().map(|(tab, _)| tab).eq(tabs) {
            return;
        }
        let standing = this.widget.standing().map(|(tab, _)| tab.id.clone());
        let focused = this.ctx.is_focus_target();
        this.widget.at = standing.filter(|at| focused && tabs.iter().any(|tab| tab.id == *at));
        let mut before = std::mem::take(&mut this.widget.tabs);
        let mut anew = false;
        for (index, tab) in tabs.iter().enumerate() {
            let same = |(old, _): &(WordTab, _)| (&old.id, &old.word) == (&tab.id, &tab.word);
            let pod = match before.iter().position(same) {
                Some(at) => {
                    anew |= at != 0;
                    let (_, mut pod) = before.remove(at);
                    let mut child = this.ctx.get_mut(&mut pod);
                    child.widget.of = tab.clone();
                    child.widget.place = index + 1;
                    child.ctx.request_render();
                    child.ctx.request_accessibility_update();
                    drop(child);
                    pod
                }
                None => {
                    anew = true;
                    NewWidget::new(Tab::new(tab.clone(), index + 1)).to_pod()
                }
            };
            this.widget.tabs.push((tab.clone(), pod));
        }
        anew |= !before.is_empty();
        for (_, gone) in before {
            this.ctx.remove_child(gone);
        }
        if anew {
            this.ctx.children_changed();
            this.ctx.request_layout();
        }
        this.ctx.request_render();
        this.ctx.request_accessibility_update();
    }

    /// The widgets of the tabs, in their order.
    pub(crate) fn ids(&self) -> Vec<WidgetId> {
        self.tabs.iter().map(|(_, pod)| pod.id()).collect()
    }

    /// The widget of the tab the focus stands on, or would as it comes here.
    pub(crate) fn stands_on(&self) -> Option<WidgetId> {
        self.standing().map(|(_, pod)| pod.id())
    }

    /// The focus, here or about to be, stands on the tab of the widget `id`; with none of it, on the
    /// open one.
    pub(crate) fn stand_on(this: &mut WidgetMut<'_, Self>, id: WidgetId) {
        let tab = this.widget.tabs.iter().find(|(_, pod)| pod.id() == id);
        this.widget.at = tab.map(|(tab, _)| tab.id.clone());
        this.ctx.request_render();
        this.ctx.request_accessibility_update();
    }

    fn place(&self) -> usize {
        let at = (self.at.as_ref())
            .and_then(|at| self.tabs.iter().position(|(tab, _)| tab.id == *at))
            .or_else(|| self.tabs.iter().position(|(tab, _)| tab.open));
        at.unwrap_or(0)
    }

    fn standing(&self) -> Option<&(WordTab, WidgetPod<Tab>)> {
        self.tabs.get(self.place())
    }

    /// The tab at `at` sends its press, as by a click.
    fn press(&mut self, ctx: &mut EventCtx<'_>, at: usize) {
        if let Some((_, tab)) = self.tabs.get_mut(at) {
            ctx.mutate_child_later(tab, |mut tab| {
                (tab.ctx).submit_action::<Pressed>(Pressed { twice: false });
            });
        }
    }

    /// The boxes of tabs so wide, in a column of `width`.
    fn places(wide: &[f64], width: f64) -> Vec<Rect> {
        let right = (width - PANEL_MARGIN).max(PANEL_MARGIN);
        let (mut x, mut y) = (PANEL_MARGIN, PANEL_MARGIN);
        let place = |wide: &f64| {
            let wide = wide.min(right - PANEL_MARGIN);
            if x > PANEL_MARGIN && x + wide > right {
                (x, y) = (PANEL_MARGIN, y + BUTTON + GAP_SMALL);
            }
            let own = Rect::new(x, y, x + wide, y + BUTTON);
            x = own.x1 + GAP_SMALL;
            own
        };
        wide.iter().map(place).collect()
    }
}

/// The widths the tabs ask for, by what measures one.
fn widths(
    tabs: &mut [(WordTab, WidgetPod<Tab>)],
    mut of: impl FnMut(&mut WidgetPod<Tab>) -> Length,
) -> Vec<f64> {
    tabs.iter_mut().map(|(_, tab)| of(tab).get()).collect()
}

impl Widget for WordTabs {
    type Action = NoAction;

    fn accepts_focus(&self) -> bool {
        true
    }

    /// A press leaves the keys with the document, and takes the focus off the tabs, as at the strip.
    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let primary = |button: Option<PointerButton>| button == Some(PointerButton::Primary);
        if matches!(event, PointerEvent::Down(down) if primary(down.button)) {
            if ctx.is_focus_target() {
                ctx.resign_focus();
            }
            ctx.set_handled();
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let along = |axis| strip::arrow(event, axis);
        let (at, count) = (self.place(), self.tabs.len());
        if let Some(on) = along(Axis::Horizontal).or_else(|| along(Axis::Vertical)) {
            let next = match on {
                true if at + 1 < count => at + 1,
                true => 0,
                false => at.checked_sub(1).unwrap_or(count.saturating_sub(1)),
            };
            if next != at {
                self.at = self.tabs.get(next).map(|(tab, _)| tab.id.clone());
                self.press(ctx, next);
                ctx.request_render();
                ctx.request_accessibility_update();
            }
            ctx.set_handled();
        } else if let TextEvent::Keyboard(key) = event
            && icon::presses(key)
        {
            if key.state.is_up() {
                self.press(ctx, at);
            }
            ctx.set_handled();
        }
    }

    /// The focus asked of a tab comes here, and stands on it.
    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == Action::Focus {
            let target = ctx.target();
            if let Some((tab, _)) = self.tabs.iter().find(|(_, pod)| pod.id() == target) {
                self.at = Some(tab.id.clone());
            }
            ctx.request_focus();
            ctx.request_render();
            ctx.request_accessibility_update();
            ctx.set_handled();
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if let Update::FocusChanged(here) = event {
            if !here {
                self.at = None;
            }
            ctx.request_render();
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for (_, tab) in &mut self.tabs {
            ctx.register_child(tab);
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
        let (most, none) = (LenDef::MaxContent, LayoutSize::NONE);
        let wide = widths(&mut self.tabs, |tab| {
            ctx.compute_length(tab, most, none, Axis::Horizontal, None)
        });
        if axis == Axis::Vertical {
            let width = cross_length.map_or(f64::INFINITY, Length::get);
            let places = WordTabs::places(&wide, width);
            return places.last().map_or(0.0, |own| own.y1 + PANEL_MARGIN).px();
        }
        let between = GAP_SMALL * wide.len().saturating_sub(1) as f64;
        let whole = wide.iter().sum::<f64>() + between + 2.0 * PANEL_MARGIN;
        match len_req {
            LenReq::MinContent => (BUTTON + 2.0 * PANEL_MARGIN).min(whole),
            LenReq::MaxContent => whole,
            LenReq::FitContent(space) => whole.min(space.get()),
        }
        .px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (most, none) = (LenDef::MaxContent, LayoutSize::NONE);
        let wide = widths(&mut self.tabs, |tab| {
            ctx.compute_length(tab, most, none, Axis::Horizontal, None)
        });
        self.boxes = WordTabs::places(&wide, size.width);
        for ((_, tab), own) in self.tabs.iter_mut().zip(&self.boxes) {
            ctx.run_layout(tab, own.size());
            ctx.place_child(tab, own.origin());
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    /// The ring of the focus, over the tab it stands on.
    fn post_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        if ctx.is_focus_target()
            && let Some(area) = self.boxes.get(self.place())
        {
            ring::draw(painter, *area);
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::TabList
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        strip::tell(node, &self.name, Axis::Horizontal);
        node.set_size_of_set(self.tabs.len());
        if let Some((_, tab)) = self.standing() {
            node.set_active_descendant(tab.id().into());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        self.tabs.iter().map(|(_, tab)| tab.id()).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("WordTabs", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_ui::testing::{ask, nodes_of, properties, reader, rect_in};
    use masonry::core::WidgetTag;
    use masonry::core::keyboard::{Key, NamedKey};
    use masonry::properties::types::CrossAxisAlignment;
    use masonry::widgets::{Checkbox, Flex};
    use masonry_testing::TestHarness;

    use super::*;

    const TABS: WidgetTag<WordTabs> = WidgetTag::named("the tabs");
    const UNDER: WidgetTag<Checkbox> = WidgetTag::named("under the tabs");
    /// The last but one is wider than a column of the least width.
    const WORDS: [&str; 6] = [
        "Inks",
        "Plates",
        "Marks",
        "Sheet",
        "Repeated labels of the web",
        "Jobs",
    ];

    struct Bench {
        harness: TestHarness<Flex>,
        tabs: Vec<WordTab>,
    }

    impl Bench {
        /// The tabs of [`WORDS`] between two other stops, the third open.
        fn new(width: u32) -> Bench {
            let stop = |name: &str| NewWidget::new(Checkbox::new(false, name));
            let tabs = NewWidget::new(WordTabs::new("Panels".to_string())).with_tag(TABS);
            let line = Flex::column()
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_fixed(stop("Before"))
                .with_fixed(tabs)
                .with_fixed(stop("After").with_tag(UNDER));
            let line = NewWidget::new(line);
            let harness = TestHarness::create_with_size(properties(), line, (width, 400));
            let tab = |(at, word): (usize, &&str)| WordTab {
                id: format!("a.{at}"),
                word: word.to_string(),
                title: word.to_string(),
                open: at == 2,
            };
            let tabs = WORDS.iter().enumerate().map(tab).collect();
            let mut bench = Bench { harness, tabs };
            bench.set();
            bench
        }

        fn set(&mut self) {
            let tabs = &self.tabs;
            (self.harness).edit_widget(TABS, |mut row| WordTabs::set(&mut row, tabs));
        }

        fn opens(&mut self, id: &str) {
            for tab in &mut self.tabs {
                tab.open = tab.id == id;
            }
            self.set();
        }

        fn ids(&self) -> Vec<WidgetId> {
            self.harness.get_widget(TABS).inner().ids()
        }

        /// The words pressed since; the last one is opened, as the window does it.
        fn pressed(&mut self) -> Vec<String> {
            let mut pressed = Vec::new();
            while let Some((_, id)) = self.harness.pop_action::<Pressed>() {
                let at = self.ids().iter().position(|own| *own == id);
                pressed.push(self.tabs[at.expect("a tab's")].clone());
            }
            if let Some(last) = pressed.last() {
                self.opens(&last.id.clone());
            }
            pressed.into_iter().map(|tab| tab.word).collect()
        }

        fn key(&mut self, key: NamedKey) -> Vec<String> {
            let event = TextEvent::key_down(Key::Named(key));
            self.harness.process_text_event(event);
            self.pressed()
        }

        fn is_cut(&self, at: usize) -> bool {
            let tabs = self.harness.get_widget(TABS);
            let tabs = tabs.children();
            let tab = tabs[at].downcast::<Tab>().expect("a tab");
            tab.inner().tip().is_some()
        }
    }

    /// the lines of the tabs by the width of the column.
    #[test]
    fn the_tabs_go_on_in_the_next_line() {
        let mut heights = Vec::new();
        for width in [160, 480] {
            let bench = Bench::new(width);
            let own = rect_in(&bench.harness, bench.harness.get_widget(TABS).id());
            let tabs: Vec<Rect> = (bench.ids().into_iter())
                .map(|id| rect_in(&bench.harness, id))
                .collect();
            let mut lines: Vec<f64> = tabs.iter().map(|tab| tab.y0).collect();
            lines.dedup();
            let count = lines.len() as f64;
            let high = count * BUTTON + (count - 1.0) * GAP_SMALL + 2.0 * PANEL_MARGIN;
            assert_eq!((own.width(), own.height()), (f64::from(width), high));
            for (at, tab) in tabs.iter().enumerate() {
                let inside = own.inset(-PANEL_MARGIN);
                assert_eq!(tab.intersect(inside), *tab, "{at} in {width}");
                let others = tabs.iter().skip(at + 1);
                for other in others {
                    assert!(tab.intersect(*other).is_zero_area(), "{at} in {width}");
                }
            }
            let under = bench.harness.get_widget(UNDER).id();
            assert!(rect_in(&bench.harness, under).y0 >= own.y1);
            let cut: Vec<usize> = (0..WORDS.len()).filter(|at| bench.is_cut(*at)).collect();
            assert_eq!(cut, if width == 160 { vec![4] } else { vec![] });
            heights.push(own.height());
        }
        assert!(heights[0] > heights[1], "{heights:?}");
    }

    /// the arrows around the ends, one stop of Tab, and what a screen reader hears.
    #[test]
    fn the_tabs_are_one_stop_and_an_arrow_opens() {
        let mut bench = Bench::new(480);
        let tab = |word: &str| (Role::Tab, word.to_string());
        let steps = |bench: &mut Bench, back: bool| {
            bench.harness.press_tab_key(back);
            reader(&mut bench.harness).1
        };
        let stops = [false, false, false, true, true, false].map(|back| steps(&mut bench, back));
        assert_eq!(
            stops,
            ["Before", "Marks", "After", "Marks", "Before", "Marks"]
        );

        let ids = bench.ids();
        for (key, word) in [
            (NamedKey::ArrowRight, "Sheet"),
            (NamedKey::ArrowDown, WORDS[4]),
            (NamedKey::ArrowRight, "Jobs"),
            (NamedKey::ArrowRight, "Inks"),
            (NamedKey::ArrowLeft, "Jobs"),
            (NamedKey::ArrowUp, WORDS[4]),
        ] {
            assert_eq!(bench.key(key), [word], "{key:?}");
            assert_eq!(reader(&mut bench.harness), tab(word));
        }
        assert_eq!(bench.ids(), ids, "no widget is made anew");

        // Another one opened by something else: the focus stays, and is on a tab when its own goes.
        bench.opens("a.0");
        assert_eq!(
            (bench.ids(), reader(&mut bench.harness)),
            (ids, tab(WORDS[4]))
        );
        bench.tabs.remove(4);
        bench.set();
        assert_eq!(reader(&mut bench.harness), tab("Inks"));

        let list = nodes_of(&mut bench.harness, &[Role::TabList]);
        let list: Vec<_> = (list
            .iter()
            .map(|(_, node)| (node.label(), node.size_of_set())))
        .collect();
        assert_eq!(list, [(Some("Panels"), Some(5))]);
        let tabs = nodes_of(&mut bench.harness, &[Role::Tab]);
        for (at, ((_, node), tab)) in tabs.iter().zip(&bench.tabs).enumerate() {
            let told = (node.label(), node.is_selected(), node.position_in_set());
            assert_eq!(told, (Some(&*tab.title), Some(tab.open), Some(at + 1)));
        }

        // A press opens and leaves no focus behind; a screen reader's focus stands on the tab it asked.
        let last = bench.ids()[4];
        let at = rect_in(&bench.harness, last).center();
        bench.harness.mouse_move(at);
        (bench.harness).mouse_button_press(Some(PointerButton::Primary));
        (bench.harness).mouse_button_release(Some(PointerButton::Primary));
        assert_eq!(bench.pressed(), ["Jobs"]);
        assert_eq!(bench.harness.focused_widget_id(), None);
        let first = bench.ids()[0];
        ask(&mut bench.harness, first, Action::Focus);
        assert_eq!(
            (reader(&mut bench.harness), bench.pressed()),
            (tab("Inks"), vec![])
        );
    }
}
