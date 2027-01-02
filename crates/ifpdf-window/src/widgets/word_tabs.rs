//! The tabs over a column of panels: a word each, one of them open, in a grid of equal cells,
//! three in a row. Each is drawn as a button with a word. The keys go by the W3C's pattern for
//! tabs (<https://www.w3.org/WAI/ARIA/apg/patterns/tabs/>), a tab opened as the arrow comes to it: the
//! tabs are one stop of Tab, the focus is the row's own, and the tab it stands on is told to a screen
//! reader, as of a choice. Left and Right go in the order of the words, around the ends; Up and Down stay
//! in the column of the grid, around its ends, and do nothing where a tab is alone in it.
//!
//! The title of the open panel has no line of its own there: the tooltip of its tab and a screen reader
//! tell it. The buttons of that line, "?" and the mode's, stand beside the tabs ([`TabsTop`]).

use std::cell::Cell;

use masonry::accesskit::{Action, Node, Role};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction,
    PaintCtx, PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, TextEvent,
    Update, UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, RoundedRect, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::properties::Gap;
use masonry::properties::types::MainAxisAlignment;
use masonry::widgets::{Button, Flex, SizedBox};
use tracing::{Span, trace_span};

use super::elided::{Elided, Hint};
use super::icon::{self, CURRENT, HOVER, IconButton, Keys, Pressed, TILE};
use super::strip::{self, Strip};
use super::tip::{self, Side};
use super::{ring, section};
use ifpdf_ui::look;
use ifpdf_ui::look::size::{BOUNDARY, BUTTON, CORNERS, GAP_SMALL, ICON, PANEL_MARGIN};

/// The cells in a row of the grid.
const IN_ROW: usize = 3;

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
    /// The column with its boundary, in the tab's coordinates: its tooltip stands beside that.
    column: Cell<Rect>,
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
            column: Cell::new(Rect::ZERO),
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
                    // Over the page: under the tab stand the other lines of them.
                    tip::show_beside(ctx, &tip, Side::Left, self.column.get());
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
        (word.get().ceil() + 2.0 * GAP_SMALL).max(BUTTON).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (most, none) = (LenDef::MaxContent, LayoutSize::NONE);
        let word = &mut self.word;
        let high = ctx.compute_length(word, most, none, Axis::Vertical, None);
        let wide = ctx.compute_length(word, most, none, Axis::Horizontal, None);
        let wide = (wide.get().ceil()).min((size.width - 2.0 * GAP_SMALL).max(0.0));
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
        let ground = match self.of.open {
            true => CURRENT,
            false if ctx.is_hovered() => HOVER,
            false => TILE,
        };
        painter.fill(back, ground).draw();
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

    /// The widget of the open tab.
    pub(crate) fn open(&self) -> Option<WidgetId> {
        let mut tabs = self.tabs.iter();
        tabs.find_map(|(tab, pod)| tab.open.then(|| pod.id()))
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

    /// The boxes of so many tabs in a column of `width`: a cell is a third of it in whole pixels, for the
    /// edges of the grounds to be sharp. The pixels left over, two at most, go to the gaps of a row from
    /// the left, one each: the cells are equal and a full row ends at the right edge.
    fn places(count: usize, width: f64) -> Vec<Rect> {
        let between = GAP_SMALL * (IN_ROW - 1) as f64;
        let room = (width - 2.0 * PANEL_MARGIN - between).max(0.0);
        let cell = Size::new((room / IN_ROW as f64).floor(), BUTTON);
        let over = (room - IN_ROW as f64 * cell.width).floor();
        let place = |at: usize| {
            let (row, column) = (at / IN_ROW, at % IN_ROW);
            let before = column as f64;
            let x = PANEL_MARGIN + before * (cell.width + GAP_SMALL) + before.min(over);
            let y = PANEL_MARGIN + row as f64 * (BUTTON + GAP_SMALL);
            Rect::from_origin_size(Point::new(x, y), cell)
        };
        (0..count).map(place).collect()
    }

    /// How high so many tabs are, with the room around them.
    fn high(count: usize) -> f64 {
        let last = WordTabs::places(count, 0.0).pop();
        last.map_or(0.0, |own| own.y1 + PANEL_MARGIN)
    }

    /// The tab an arrow leads to from the one at `at`: along a row the next one or the former, by the
    /// order of them all; along a column the next one of it or the former.
    fn next(at: usize, count: usize, axis: Axis, on: bool) -> usize {
        let (first, step) = match axis {
            Axis::Horizontal => (0, 1),
            Axis::Vertical => (at % IN_ROW, IN_ROW),
        };
        let last = first + count.saturating_sub(first + 1) / step * step;
        match on {
            true if at + step <= last => at + step,
            true => first,
            false if at >= first + step => at - step,
            false => last,
        }
    }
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
        let (at, count) = (self.place(), self.tabs.len());
        let along = |axis| Some(WordTabs::next(at, count, axis, strip::arrow(event, axis)?));
        if let Some(next) = along(Axis::Horizontal).or_else(|| along(Axis::Vertical)) {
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
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match axis {
            Axis::Vertical => WordTabs::high(self.tabs.len()).px(),
            Axis::Horizontal => given(len_req),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        self.boxes = WordTabs::places(self.tabs.len(), size.width);
        for ((_, tab), own) in self.tabs.iter_mut().zip(&self.boxes) {
            ctx.run_layout(tab, own.size());
            ctx.place_child(tab, own.origin());
            let column = Rect::new(-BOUNDARY, 0.0, size.width, size.height);
            let (tab, _) = ctx.get_raw(tab);
            tab.column.set(column - own.origin().to_vec2());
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

/// How wide what stands over the column is: as the column, for the words ask for no width.
fn given(len_req: LenReq) -> Length {
    match len_req {
        LenReq::FitContent(space) => space,
        _ => (BUTTON + 2.0 * PANEL_MARGIN).px(),
    }
}

/// The buttons of the open panel as they are to be.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Buttons {
    /// What their line is called for a screen reader: the title of the panel.
    pub name: String,
    /// The text of the mode button; none without a full mode.
    pub mode: Option<String>,
    /// The tooltip of the "?"; none in a program without help.
    pub help: Option<String>,
}

/// The line of them.
struct Line {
    of: Buttons,
    strip: WidgetPod<Strip>,
    /// The mode button and the "?".
    ids: [Option<WidgetId>; 2],
}

impl Line {
    fn new(of: Buttons) -> Line {
        let mut row = Flex::row().main_axis_alignment(MainAxisAlignment::End);
        let mut ids = [None; 2];
        if let Some(mode) = &of.mode {
            let button = NewWidget::new(Button::new(NewWidget::new(look::label(mode.as_str()))));
            ids[0] = Some(button.id());
            // The toolkit's button is higher than the line.
            row = row.with_fixed(NewWidget::new(SizedBox::new(button).height(BUTTON.px())));
        }
        if let Some(help) = &of.help {
            let button = IconButton::new(section::HELP, help, false, BUTTON, ICON);
            // At its left stands a tab or the mode button, which the tooltip is not to cover.
            let button = NewWidget::new(button.keys(Keys::Stop).tip(Side::Under));
            ids[1] = Some(button.id());
            row = row.with_fixed(button);
        }
        let row = NewWidget::new(row).with_props(Gap::new(GAP_SMALL.px()));
        let stops = ids.iter().flatten().copied().collect();
        let strip = Strip::new(row, Axis::Horizontal, stops, of.name.clone());
        Line {
            of,
            strip: NewWidget::new(strip).to_pod(),
            ids,
        }
    }
}

/// What stands over the content of a column: the tabs and the buttons of the open panel, outside the
/// list of the tabs, which holds tabs alone for a screen reader.
///
/// The "?" stands at the right end of the last row of the tabs, in its free cell; where that row is full,
/// every row leaves room for it. With a mode button beside it the two have a row of their own under the
/// tabs.
pub(crate) struct TabsTop {
    tabs: WidgetPod<WordTabs>,
    line: Option<Line>,
}

impl TabsTop {
    pub(crate) fn new(tabs: NewWidget<WordTabs>) -> TabsTop {
        TabsTop {
            tabs: tabs.to_pod(),
            line: None,
        }
    }

    /// The buttons are these now, kept where they look as before; the widgets of the mode button and of
    /// the "?".
    pub(crate) fn set_buttons(
        this: &mut WidgetMut<'_, Self>,
        buttons: Option<Buttons>,
    ) -> [Option<WidgetId>; 2] {
        let buttons = buttons.filter(|now| now.mode.is_some() || now.help.is_some());
        if let (Some(line), Some(now)) = (&mut this.widget.line, &buttons)
            && (&line.of.mode, &line.of.help) == (&now.mode, &now.help)
        {
            if line.of.name != now.name {
                line.of.name.clone_from(&now.name);
                Strip::set_name(&mut this.ctx.get_mut(&mut line.strip), now.name.clone());
            }
            return line.ids;
        }
        let before = this.widget.line.take();
        if before.is_some() || buttons.is_some() {
            this.ctx.children_changed();
            this.ctx.request_layout();
        }
        if let Some(before) = before {
            this.ctx.remove_child(before.strip);
        }
        this.widget.line = buttons.map(Line::new);
        this.widget.line.as_ref().map_or([None; 2], |line| line.ids)
    }

    /// How much room every row of `count` tabs leaves at its right, and the line of the buttons in a
    /// column of `width`.
    fn places(&self, count: usize, width: f64) -> (f64, Option<Rect>) {
        let Some(line) = &self.line else {
            return (0.0, None);
        };
        let (right, under) = (width - PANEL_MARGIN, WordTabs::high(count) - PANEL_MARGIN);
        if line.of.mode.is_some() {
            let y = under + GAP_SMALL;
            return (0.0, Some(Rect::new(PANEL_MARGIN, y, right, y + BUTTON)));
        }
        let room = match count % IN_ROW {
            0 => BUTTON + GAP_SMALL,
            _ => 0.0,
        };
        let own = Rect::new(right - BUTTON, under - BUTTON, right, under);
        (room, Some(own))
    }
}

impl Widget for TabsTop {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.tabs);
        if let Some(line) = &mut self.line {
            ctx.register_child(&mut line.strip);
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
        if axis == Axis::Horizontal {
            return given(len_req);
        }
        let count = ctx.get_raw(&mut self.tabs).0.tabs.len();
        let (_, line) = self.places(count, cross_length.map_or(0.0, Length::get));
        let under = line.map_or(0.0, |line| line.y1 + PANEL_MARGIN);
        WordTabs::high(count).max(under).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let count = ctx.get_raw(&mut self.tabs).0.tabs.len();
        let (room, own) = self.places(count, size.width);
        let tabs = Size::new((size.width - room).max(0.0), WordTabs::high(count));
        ctx.run_layout(&mut self.tabs, tabs);
        ctx.place_child(&mut self.tabs, Point::ORIGIN);
        if let (Some(line), Some(own)) = (&mut self.line, own) {
            ctx.run_layout(
                &mut line.strip,
                Size::new(own.width().max(0.0), own.height()),
            );
            ctx.place_child(&mut line.strip, own.origin());
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    /// The buttons are after the tabs: in the order of Tab, and over the free cell for the pointer.
    fn children_ids(&self) -> ChildrenIds {
        let line = self.line.iter().map(|line| line.strip.id());
        std::iter::once(self.tabs.id()).chain(line).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("TabsTop", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_ui::testing::{ask, nodes_of, properties, reader, rect_in};
    use masonry::core::WidgetTag;
    use masonry::core::keyboard::{Key, NamedKey};
    use masonry::properties::types::CrossAxisAlignment;
    use masonry::widgets::Checkbox;
    use masonry_testing::TestHarness;

    use super::*;

    const TABS: WidgetTag<WordTabs> = WidgetTag::named("the tabs");
    const TOP: WidgetTag<TabsTop> = WidgetTag::named("the tabs and the buttons");
    const UNDER: WidgetTag<Checkbox> = WidgetTag::named("under the tabs");
    /// The last one is wider than a cell of any width here.
    const WORDS: [&str; 6] = [
        "Inks",
        "Plates",
        "Marks",
        "Sheet",
        "Jobs",
        "Repeated labels of the web and where each of them stands on it",
    ];

    struct Bench {
        harness: TestHarness<Flex>,
        tabs: Vec<WordTab>,
    }

    impl Bench {
        /// The first `count` tabs of [`WORDS`] between two other stops, the third open.
        fn new(width: u32, count: usize) -> Bench {
            let stop = |name: &str| NewWidget::new(Checkbox::new(false, name));
            let tabs = NewWidget::new(WordTabs::new("Panels".to_string())).with_tag(TABS);
            let tabs = NewWidget::new(TabsTop::new(tabs)).with_tag(TOP);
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
            let tabs = WORDS[..count].iter().enumerate().map(tab).collect();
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

    /// the grid of the tabs in the narrowest column, in a usual one and in the widest: equal cells
    /// of whole pixels, three in a row, as wide as the column lets them be; and the "?" in the last row,
    /// at its right end and over no tab.
    #[test]
    fn the_tabs_stand_in_a_grid() {
        for (width, count, help) in [156, 356, 636].into_iter().flat_map(|width| {
            let counts = [1, 3, 4, 6].into_iter();
            counts.flat_map(move |count| [false, true].map(|help| (width, count, help)))
        }) {
            let of = format!("{count} in {width}, \"?\": {help}");
            let mut bench = Bench::new(width, count);
            let buttons = Buttons {
                name: "Marks".to_string(),
                mode: None,
                help: help.then(|| "Help".to_string()),
            };
            let [_, asks] = (bench.harness)
                .edit_widget(TOP, |mut top| TabsTop::set_buttons(&mut top, Some(buttons)));
            assert_eq!(asks.is_some(), help, "{of}");
            let own = rect_in(&bench.harness, bench.harness.get_widget(TOP).id());
            let place = |id| rect_in(&bench.harness, id) - own.origin().to_vec2();
            let tabs: Vec<Rect> = bench.ids().into_iter().map(place).collect();
            let last = tabs.last().expect("a tab");
            let mut right = own.width() - PANEL_MARGIN;
            if let Some(asks) = asks.map(place) {
                let square = Rect::new(right - BUTTON, last.y0, right, last.y1);
                assert_eq!(asks, square, "{of}");
                let apart = |tab: &Rect| !tab.overlaps(asks);
                assert!(tabs.iter().all(apart), "{of}");
                if count % 3 == 0 {
                    right -= BUTTON + GAP_SMALL;
                }
            }
            let cell = tabs[0].size();
            assert_eq!((cell.width.fract(), cell.height), (0.0, BUTTON), "{of}");
            for (at, tab) in tabs.iter().enumerate() {
                let y = PANEL_MARGIN + (at / 3) as f64 * (BUTTON + GAP_SMALL);
                assert_eq!((tab.y0, tab.size()), (y, cell), "{of}");
                // What is left over widens the gaps, the first one first.
                match at % 3 {
                    0 => assert_eq!(tab.x0, PANEL_MARGIN, "{of}"),
                    column => {
                        let gap = tab.x0 - tabs[at - 1].x1 - GAP_SMALL;
                        assert!([0.0, 1.0].contains(&gap), "{of}: {gap}");
                        let first = tabs[1].x0 - tabs[0].x1 - GAP_SMALL;
                        assert!(gap <= first, "{of}");
                        assert!(column < 2 || tab.x1 == right, "{of}: the right edge");
                    }
                }
            }
            assert_eq!(own.height(), last.y1 + PANEL_MARGIN, "{of}");
            let under = bench.harness.get_widget(UNDER).id();
            assert!(rect_in(&bench.harness, under).y0 >= own.y1, "{of}");
            assert!(width == 156 || !bench.is_cut(0), "{of}");
            assert!(count < 6 || bench.is_cut(5), "{of}");
        }
    }

    /// the arrows around the ends, one stop of Tab, and what a screen reader hears.
    #[test]
    fn the_tabs_are_one_stop_and_an_arrow_opens() {
        let mut bench = Bench::new(480, 5);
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
        for (key, words) in [
            // The third is alone in its column.
            (NamedKey::ArrowDown, &[][..]),
            (NamedKey::ArrowUp, &[]),
            (NamedKey::ArrowRight, &["Sheet"]),
            (NamedKey::ArrowRight, &["Jobs"]),
            (NamedKey::ArrowRight, &["Inks"]),
            (NamedKey::ArrowDown, &["Sheet"]),
            (NamedKey::ArrowDown, &["Inks"]),
            (NamedKey::ArrowUp, &["Sheet"]),
            (NamedKey::ArrowUp, &["Inks"]),
            (NamedKey::ArrowLeft, &["Jobs"]),
        ] {
            let stood = reader(&mut bench.harness);
            assert_eq!(bench.key(key), words, "{key:?} from {stood:?}");
            let stands = words.first().map_or(stood, |word| tab(word));
            assert_eq!(reader(&mut bench.harness), stands);
        }
        assert_eq!(bench.ids(), ids, "no widget is made anew");

        // Another one opened by something else: the focus stays, and is on a tab when its own goes.
        bench.opens("a.0");
        assert_eq!(
            (bench.ids(), reader(&mut bench.harness)),
            (ids, tab("Jobs"))
        );
        bench.tabs.remove(4);
        bench.set();
        assert_eq!(reader(&mut bench.harness), tab("Inks"));

        let list = nodes_of(&mut bench.harness, &[Role::TabList]);
        let list: Vec<_> = (list
            .iter()
            .map(|(_, node)| (node.label(), node.size_of_set())))
        .collect();
        assert_eq!(list, [(Some("Panels"), Some(4))]);
        let tabs = nodes_of(&mut bench.harness, &[Role::Tab]);
        for (at, ((_, node), tab)) in tabs.iter().zip(&bench.tabs).enumerate() {
            let told = (node.label(), node.is_selected(), node.position_in_set());
            assert_eq!(told, (Some(&*tab.title), Some(tab.open), Some(at + 1)));
        }

        // A press opens and leaves no focus behind; a screen reader's focus stands on the tab it asked.
        let last = bench.ids()[3];
        let at = rect_in(&bench.harness, last).center();
        bench.harness.mouse_move(at);
        (bench.harness).mouse_button_press(Some(PointerButton::Primary));
        (bench.harness).mouse_button_release(Some(PointerButton::Primary));
        assert_eq!(bench.pressed(), ["Sheet"]);
        assert_eq!(bench.harness.focused_widget_id(), None);
        let first = bench.ids()[0];
        ask(&mut bench.harness, first, Action::Focus);
        assert_eq!(
            (reader(&mut bench.harness), bench.pressed()),
            (tab("Inks"), vec![])
        );
    }
}
