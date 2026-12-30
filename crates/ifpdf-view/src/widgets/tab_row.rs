//! The row of the documents open in a window: one tab
//! for each, all equally wide, under the toolbar and as wide as the window; the one shown lighter with
//! a line under it. Where they do not fit at [`LEAST`] each, a button at the right end tells how many are
//! out of sight and opens the list of all. The row is one stop of Tab, its arrows go along it. A press
//! turns to the tab at once; dragged along the row from there, it stands at the pointer and the others
//! make room.

use std::cell::Cell;
use std::rc::Rc;

use ifpdf_view_commands::{Icon, Mods, WindowId as Document};
use masonry::accesskit::{Action, Node, Role};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, BrushIndex, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget,
    PaintCtx, PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx,
    StyleProperty, StyleSet, TextEvent, Update, UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
    render_text,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Line, Point, Rect, RoundedRect, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::parley::Layout;
use masonry::peniko::Color;
use masonry::theme;
use tracing::{Span, trace_span};

use super::elided::lay_text;
use super::icon::{CURRENT, HOVER, INK, Keys, path_of, presses};
use super::tip::{self, Side};
use super::{choice, ring, strip};
use crate::content::SECONDARY;
use crate::frame::{BAR, HAIRLINE};
use crate::keys::mods;

/// The row's height.
pub(crate) const TABS: f64 = 30.0;
/// The least width of a tab, and the width of the button that opens the list.
pub(crate) const LEAST: f64 = 160.0;
const LIST: f64 = 44.0;
/// The size of a name.
const FONT: f32 = 13.0;
/// The line under the tab shown.
const LINE: f64 = 2.0;
/// How far the pointer goes along the row before the tab goes with it.
const WAY: f64 = 4.0;
/// The cross: its side, and how far it stands from the tab's right edge.
const CROSS: f64 = 16.0;
const CROSS_EDGE: f64 = 7.0;
/// Before a name, and between it and the cross.
const EDGE: f64 = 8.0;
const CLOSE: Icon = Icon("M7 7L17 17M17 7L7 17");
/// The sign of a list that opens.
const LIST_SIGN: Icon = Icon("M6 9L12 15L18 9");
/// The side of that sign, and the gap between the number and it.
const SIGN: f64 = 16.0;
const GAP: f64 = 4.0;

/// A tab as the frame shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TabShown {
    pub document: Document,
    /// Its name, numbered where another document has the same.
    pub name: String,
    /// What a resting pointer is shown: the whole name and the folder.
    pub tip: String,
    /// The same over its cross.
    pub close: String,
    pub shown: bool,
    /// Told to a screen reader as selected: the one shown, and of two that blink both.
    pub selected: bool,
}

/// The row as the frame shows it: no tabs, no row.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TabsShown {
    pub tabs: Vec<TabShown>,
    /// The row, and the button at its right end, for a screen reader.
    pub name: String,
    pub all: String,
}

/// What was done with the row; a box is in the window's coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TabAct {
    Show(Document),
    Close(Document),
    /// Option (Alt) and the cross: every other one closes.
    CloseOthers(Document),
    /// Dragged to this place among the tabs of the row, from 0.
    Place(Document, usize),
    /// Dragged off the row and let go at this point of the window's inside or past it.
    Away(Document, Point),
    /// Its menu opens at this box.
    Menu(Document, Rect),
    /// The list of all opens at this box.
    All(Rect),
}

/// `text` in one line of [`FONT`], its middle cut out where it is wider than `room`.
fn name_within(ctx: &mut LayoutCtx<'_>, text: &str, room: f64) -> Layout<BrushIndex> {
    let mut styles = StyleSet::new(FONT);
    theme::default_text_styles(&mut styles);
    styles.insert(StyleProperty::FontSize(FONT));
    let (font, layout) = ctx.text_contexts();
    let mut lay = |text: &str| lay_text(font, layout, &styles, text, None);
    let whole = lay(text);
    let fits = |laid: &Layout<BrushIndex>| f64::from(laid.width()) <= room + 0.01;
    if fits(&whole) {
        return whole;
    }
    let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let at = |index: usize| ends.get(index).copied().unwrap_or(text.len());
    let (mut low, mut high) = (0, ends.len().saturating_sub(1));
    let mut best = lay("…");
    while low < high {
        let kept = (low + high).div_ceil(2);
        let tail = kept / 2;
        let start = text.get(..at(kept - tail)).unwrap_or_default();
        let end = text.get(at(ends.len() - tail)..).unwrap_or_default();
        let tried = lay(&format!("{}…{end}", start.trim_end()));
        if fits(&tried) {
            best = tried;
            low = kept;
        } else {
            high = kept - 1;
        }
    }
    best
}

/// The box of the widget in the window.
fn in_window(ctx: &EventCtx<'_>) -> Rect {
    let origin = ctx.to_window(Point::ZERO);
    Rect::from_origin_size(origin, ctx.content_box().size())
}

fn icon(painter: &mut Painter<'_>, icon: Icon, at: Rect, ink: Color) {
    if let Some(path) = path_of(icon) {
        let place = Affine::translate((at.x0, at.y0)) * Affine::scale(at.width() / 24.0);
        painter.stroke(place * path, &Stroke::new(1.5), ink).draw();
    }
}

/// One tab of the row.
pub(crate) struct Tab {
    of: TabShown,
    /// Its place from 0, and how many there are.
    place: (usize, usize),
    keys: Keys,
    name: Option<Layout<BrushIndex>>,
    /// The document whose cross is held down.
    pressed: Option<Document>,
    on_cross: bool,
}

impl Tab {
    fn new(of: TabShown, place: (usize, usize)) -> Tab {
        Tab {
            keys: Tab::keys(&of),
            of,
            place,
            name: None,
            pressed: None,
            on_cross: false,
        }
    }

    /// Tab stops at the one shown.
    fn keys(of: &TabShown) -> Keys {
        match of.shown {
            true => Keys::Stop,
            false => Keys::Arrows,
        }
    }

    fn cross(size: Size) -> Rect {
        let at = Point::new(
            size.width - CROSS_EDGE - CROSS,
            ((size.height - CROSS) / 2.0).round(),
        );
        Rect::from_origin_size(at, (CROSS, CROSS))
    }
}

impl Widget for Tab {
    type Action = TabAct;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let cross = Tab::cross(ctx.content_box().size());
        match event {
            PointerEvent::Down(down) => {
                let held = mods(down.state.modifiers);
                let menu = down.button == Some(PointerButton::Secondary)
                    || cfg!(target_os = "macos") && held.control;
                if menu {
                    ctx.submit_action::<TabAct>(TabAct::Menu(self.of.document, in_window(ctx)));
                    ctx.set_handled();
                } else if matches!(down.button, None | Some(PointerButton::Primary)) {
                    if cross.contains(ctx.local_position(down.state.position)) {
                        self.pressed = Some(self.of.document);
                        ctx.set_handled();
                    } else {
                        // The row has the press too: a drag may come of it.
                        ctx.submit_action::<TabAct>(TabAct::Show(self.of.document));
                    }
                    ctx.capture_pointer();
                }
            }
            PointerEvent::Move(moved) => {
                let on = cross.contains(ctx.local_position(moved.current.position));
                if std::mem::replace(&mut self.on_cross, on) != on {
                    ctx.request_render();
                }
            }
            PointerEvent::Up(up) => {
                let on = cross.contains(ctx.local_position(up.state.position));
                let pressed = self.pressed.take();
                if pressed == Some(self.of.document) && on {
                    let act = match mods(up.state.modifiers).alt {
                        true => TabAct::CloseOthers(self.of.document),
                        false => TabAct::Close(self.of.document),
                    };
                    ctx.submit_action::<TabAct>(act);
                }
            }
            PointerEvent::Cancel(_) => self.pressed = None,
            _ => {}
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let TextEvent::Keyboard(key) = event else {
            return;
        };
        let act = if presses(key) {
            TabAct::Show(self.of.document)
        } else if key.key == Key::Named(NamedKey::Delete) && mods(key.modifiers) == Mods::NONE {
            TabAct::Close(self.of.document)
        } else {
            return;
        };
        // At the key's release, as a button: what comes then takes the keys after it.
        if key.state.is_up() {
            ctx.submit_action::<TabAct>(act);
        }
        ctx.set_handled();
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == Action::Click {
            ctx.submit_action::<TabAct>(TabAct::Show(self.of.document));
        }
    }

    fn accepts_focus(&self) -> bool {
        self.keys.tabbed()
    }

    fn accepts_tooltips(&self) -> bool {
        true
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::HoveredChanged(on) => {
                self.on_cross &= on;
                ctx.request_render();
            }
            Update::FocusChanged(_) => ctx.request_render(),
            Update::TooltipRequested(_) => {
                let tip = if self.on_cross {
                    &self.of.close
                } else {
                    &self.of.tip
                };
                tip::show_beside(ctx, tip, Side::Under, ctx.content_box());
            }
            _ => {}
        }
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
            Axis::Horizontal => LEAST.px(),
            Axis::Vertical => TABS.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let room = (Tab::cross(size).x0 - 2.0 * EDGE).max(0.0);
        self.name = Some(name_within(ctx, &self.of.name, room));
        ctx.set_clip_path(size.to_rect());
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let area = ctx.content_box();
        let (shown, hovered) = (self.of.shown, ctx.is_hovered());
        if shown {
            painter.fill(area, HOVER).draw();
            let line = Rect::new(0.0, area.y1 - LINE, area.x1, area.y1);
            painter.fill(line, CURRENT).draw();
        } else if hovered {
            painter.fill(area, choice::HOVER).draw();
        }
        let cross = Tab::cross(area.size());
        if let Some(name) = &self.name {
            let (width, height) = (f64::from(name.width()), f64::from(name.height()));
            let last = cross.x0 - EDGE - width;
            let x = ((area.width() - width) / 2.0).min(last).max(EDGE);
            let at = Affine::translate((x, (area.height() - height) / 2.0));
            let ink = if shown { theme::TEXT_COLOR } else { SECONDARY };
            render_text(painter, at, name, &[ink.into()], true);
        }
        if shown || hovered {
            if self.on_cross {
                let ground = RoundedRect::from_rect(cross, 3.0);
                painter.fill(ground, choice::BORDER).draw();
            }
            icon(painter, CLOSE, cross, INK);
        }
        if ctx.is_focus_target() {
            ring::draw(painter, area);
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Tab
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        let (at, count) = self.place;
        node.set_label(self.of.name.clone());
        node.set_selected(self.of.selected);
        node.set_position_in_set(at + 1);
        node.set_size_of_set(count);
        node.add_action(Action::Click);
        node.add_action(Action::Focus);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Tab", id = id.trace())
    }
}

/// The button at the right end: how many tabs are out of sight, and the sign of a list.
struct All {
    title: String,
    hidden: usize,
    number: Option<Layout<BrushIndex>>,
}

impl Widget for All {
    type Action = TabAct;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if let PointerEvent::Down(down) = event
            && matches!(down.button, None | Some(PointerButton::Primary))
        {
            ctx.submit_action::<TabAct>(TabAct::All(in_window(ctx)));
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
            && presses(key)
        {
            if key.state.is_up() {
                ctx.submit_action::<TabAct>(TabAct::All(in_window(ctx)));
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
        if event.action == Action::Click {
            ctx.submit_action::<TabAct>(TabAct::All(in_window(ctx)));
        }
    }

    fn accepts_tooltips(&self) -> bool {
        true
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::HoveredChanged(_) | Update::FocusChanged(_) => ctx.request_render(),
            Update::TooltipRequested(_) if !ctx.is_stashed() => {
                tip::show_beside(ctx, &self.title, Side::Under, ctx.content_box());
            }
            _ => {}
        }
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
            Axis::Horizontal => LIST.px(),
            Axis::Vertical => TABS.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {
        self.number = Some(name_within(ctx, &self.hidden.to_string(), LIST));
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let area = ctx.content_box();
        if ctx.is_hovered() {
            painter.fill(area, choice::HOVER).draw();
        }
        if let Some(number) = &self.number {
            let (width, height) = (f64::from(number.width()), f64::from(number.height()));
            let x = (area.width() - width - GAP - SIGN) / 2.0;
            let at = Affine::translate((x, (area.height() - height) / 2.0));
            render_text(painter, at, number, &[theme::TEXT_COLOR.into()], true);
            let at = Point::new(x + width + GAP, (area.height() - SIGN) / 2.0);
            icon(
                painter,
                LIST_SIGN,
                Rect::from_origin_size(at, (SIGN, SIGN)),
                INK,
            );
        }
        if ctx.is_focus_target() {
            ring::draw(painter, area);
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Button
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.title.clone());
        node.add_action(Action::Click);
        node.add_action(Action::Focus);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("All", id = id.trace())
    }
}

/// A press on a tab, and the drag that comes of it.
#[derive(Clone, Copy)]
struct Drag {
    /// Its place, and its document.
    tab: usize,
    document: Document,
    /// Where the pointer was pressed along the row, and how far it is from there.
    from: f64,
    by: f64,
    /// The pointer went [`WAY`]: the tab goes with it.
    going: bool,
    /// The pointer is over the row.
    over: bool,
}

pub(crate) struct TabRow {
    tabs: Vec<WidgetPod<Tab>>,
    documents: Vec<Document>,
    drag: Option<Drag>,
    /// A tab is being dragged, shared with the frame: Escape is the drag's then.
    dragging: Rc<Cell<bool>>,
    /// How wide a tab is with the line after it, by the last layout.
    step: f64,
    all: WidgetPod<All>,
    name: String,
    /// The first tab in sight, and the one that must be: the one shown, or that with the focus.
    first: usize,
    needed: usize,
    /// How many are in sight, by the last layout.
    in_sight: usize,
    /// How many its button was told are not.
    hidden: usize,
    /// Several tabs are selected: two that blink.
    several: bool,
}

impl TabRow {
    pub(crate) fn new(dragging: Rc<Cell<bool>>) -> TabRow {
        let all = All {
            title: String::new(),
            hidden: 0,
            number: None,
        };
        TabRow {
            tabs: Vec::new(),
            documents: Vec::new(),
            drag: None,
            dragging,
            step: 0.0,
            all: NewWidget::new(all).to_pod(),
            name: String::new(),
            first: 0,
            needed: 0,
            in_sight: 0,
            hidden: 0,
            several: false,
        }
    }

    /// Brings it to `shown`, each tab in its place: the one with the keyboard's focus keeps it.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, shown: &TabsShown) {
        let count = shown.tabs.len();
        this.widget.documents = shown.tabs.iter().map(|tab| tab.document).collect();
        // Another row under the pointer: what was dragged is no longer there.
        let same = |drag: Drag| this.widget.documents.get(drag.tab) == Some(&drag.document);
        if !this.widget.drag.is_none_or(same) {
            TabRow::stop(this);
        }
        while this.widget.tabs.len() > count {
            if let Some(tab) = this.widget.tabs.pop() {
                this.ctx.remove_child(tab);
            }
        }
        for (at, of) in shown.tabs.iter().enumerate() {
            let place = (at, count);
            let Some(tab) = this.widget.tabs.get_mut(at) else {
                let tab = NewWidget::new(Tab::new(of.clone(), place));
                this.widget.tabs.push(tab.to_pod());
                this.ctx.children_changed();
                continue;
            };
            let mut tab = this.ctx.get_mut(tab);
            if tab.widget.of != *of || tab.widget.place != place {
                tab.widget.keys = Tab::keys(of);
                tab.widget.of = of.clone();
                tab.widget.place = place;
                tab.ctx.request_layout();
                tab.ctx.request_render();
                tab.ctx.request_accessibility_update();
            }
        }
        let selected = shown.tabs.iter().filter(|tab| tab.selected).count();
        this.widget.several = selected > 1;
        this.widget.name = shown.name.clone();
        if let Some(at) = shown.tabs.iter().position(|tab| tab.shown) {
            this.widget.needed = at;
        }
        let mut all = this.ctx.get_mut(&mut this.widget.all);
        all.widget.title = shown.all.clone();
        all.ctx.request_accessibility_update();
        drop(all);
        this.ctx.request_layout();
        this.ctx.request_accessibility_update();
    }

    /// Ends a drag, the tab back in its place.
    pub(crate) fn stop(this: &mut WidgetMut<'_, Self>) {
        if this.widget.drag.take().is_some() {
            this.widget.dragging.set(false);
            this.ctx.children_changed();
            this.ctx.request_layout();
        }
    }

    /// The place among the tabs that `drag` is over: its own while it is off the row.
    fn place(&self, drag: &Drag) -> usize {
        if !drag.going || !drag.over || self.in_sight == 0 {
            return drag.tab;
        }
        let at = (drag.tab as f64 + (drag.by / self.step.max(1.0)).round()).max(0.0) as usize;
        at.clamp(self.first, self.first + self.in_sight - 1)
    }

    /// The place a tab of another window gets here, let go at `x` along the row: before the tab whose
    /// first half is there. None while there is no row.
    pub(crate) fn slot(&self, x: f64) -> Option<usize> {
        let at = self.first + (x / self.step.max(1.0)).round().max(0.0) as usize;
        (!self.documents.is_empty()).then_some(at.min(self.first + self.in_sight))
    }

    /// The tabs' widgets, and those of them in sight.
    #[cfg(test)]
    pub(crate) fn tabs(&self) -> (Vec<WidgetId>, std::ops::Range<usize>) {
        let tabs = self.tabs.iter().map(WidgetPod::id).collect();
        (tabs, self.first..self.first + self.in_sight)
    }

    /// The button at the right end of the tabs.
    #[cfg(test)]
    pub(crate) fn all(&self) -> WidgetId {
        self.all.id()
    }
}

impl Widget for TabRow {
    type Action = TabAct;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(down) => {
                let target = ctx.target();
                let tab = self.tabs.iter().position(|tab| tab.id() == target);
                let Some(tab) = tab else {
                    return;
                };
                if matches!(down.button, None | Some(PointerButton::Primary))
                    && let Some(&document) = self.documents.get(tab)
                {
                    self.drag = Some(Drag {
                        tab,
                        document,
                        from: ctx.local_position(down.state.position).x,
                        by: 0.0,
                        going: false,
                        over: true,
                    });
                }
                ctx.set_handled();
            }
            PointerEvent::Move(moved) => {
                let Some(mut drag) = self.drag else {
                    return;
                };
                let at = ctx.local_position(moved.current.position);
                drag.by = at.x - drag.from;
                drag.going |= drag.by.abs() >= WAY;
                drag.over = (0.0..=ctx.content_box().height()).contains(&at.y);
                // Let go where no window heard of it.
                let held = moved.current.buttons.contains(PointerButton::Primary);
                self.drag = held.then_some(drag);
                let going = held && drag.going;
                if self.dragging.replace(going) != going {
                    ctx.children_changed();
                }
                ctx.request_layout();
                ctx.set_handled();
            }
            PointerEvent::Up(_) | PointerEvent::Cancel(_) => {
                if let Some(drag) = self.drag.take() {
                    let to = self.place(&drag);
                    let act = match event {
                        PointerEvent::Up(up) if drag.going && !drag.over => {
                            let at = up.state.position;
                            let at = at.to_logical(up.state.scale_factor);
                            Some(TabAct::Away(drag.document, Point::new(at.x, at.y)))
                        }
                        PointerEvent::Up(_) if to != drag.tab => {
                            Some(TabAct::Place(drag.document, to))
                        }
                        _ => None,
                    };
                    if let Some(act) = act {
                        ctx.submit_action::<TabAct>(act);
                    }
                    self.dragging.set(false);
                    ctx.children_changed();
                    ctx.request_layout();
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
        let Some(on) = strip::arrow(event, Axis::Horizontal) else {
            return;
        };
        let mut stops: Vec<WidgetId> = self.tabs.iter().map(WidgetPod::id).collect();
        if self.in_sight < stops.len() {
            stops.push(self.all.id());
        }
        if let Some(at) = stops.iter().position(|id| *id == ctx.target()) {
            let next = if on { at + 1 } else { at.saturating_sub(1) };
            if next < self.tabs.len() {
                self.needed = next;
                ctx.request_layout();
            }
        }
        strip::step(ctx, event, Axis::Horizontal, &stops);
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for tab in &mut self.tabs {
            ctx.register_child(tab);
        }
        ctx.register_child(&mut self.all);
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
            (Axis::Vertical, _) => TABS.px(),
            (_, LenReq::FitContent(space)) => space,
            _ => Length::ZERO,
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let count = self.tabs.len();
        let fits = |room: f64| (room / LEAST).floor().max(1.0) as usize;
        let list = if count > fits(size.width) { LIST } else { 0.0 };
        let room = (size.width - list).max(0.0);
        self.in_sight = if list > 0.0 {
            fits(room).min(count)
        } else {
            count
        };
        // It moves only as far as the needed one asks.
        let last = self.needed.saturating_add(1).saturating_sub(self.in_sight);
        self.first = (self.first.max(last))
            .min(self.needed)
            .min(count - self.in_sight);
        let step = room / self.in_sight.max(1) as f64;
        let height = size.height - 1.0;
        self.step = step;
        let sight = self.first..self.first + self.in_sight;
        let drag = self.drag.filter(|drag| drag.going);
        let to = drag.map(|drag| (drag, self.place(&drag)));
        for (own, tab) in self.tabs.iter_mut().enumerate() {
            // The others make room for the one dragged.
            let at = match to {
                Some((drag, to)) if own > drag.tab && own <= to => own - 1,
                Some((drag, to)) if own < drag.tab && own >= to => own + 1,
                _ => own,
            };
            let from = at as f64 - self.first as f64;
            let (x0, x1) = ((from * step).round(), ((from + 1.0) * step).round());
            // One out of sight takes no press and shows nothing, but an arrow comes to it.
            let past = if at >= sight.end { LIST + 1.0 } else { 0.0 };
            let line = if at + 1 < count || list > 0.0 {
                1.0
            } else {
                0.0
            };
            ctx.run_layout(tab, Size::new((x1 - x0 - line).max(0.0), height));
            let x = match drag.filter(|drag| drag.tab == own) {
                Some(drag) => (x0 + drag.by).clamp(0.0, (room - step).max(0.0)),
                None => x0 + past,
            };
            ctx.place_child(tab, Point::new(x, 0.0));
        }
        ctx.set_stashed(&mut self.all, list == 0.0);
        if list > 0.0 {
            let hidden = count - self.in_sight;
            if std::mem::replace(&mut self.hidden, hidden) != hidden {
                ctx.mutate_later(self.all.id(), move |mut all| {
                    all.downcast::<All>().widget.hidden = hidden;
                    all.ctx.request_layout();
                });
            }
            ctx.run_layout(&mut self.all, Size::new(LIST, height));
            ctx.place_child(&mut self.all, Point::new(room, 0.0));
        }
        ctx.set_clip_path(size.to_rect());
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let size = ctx.content_box().size();
        painter.fill(size.to_rect(), BAR).draw();
        let line = |painter: &mut Painter<'_>, a: (f64, f64), b: (f64, f64)| {
            let line = Line::new(Point::from(a), Point::from(b));
            painter.stroke(line, &Stroke::new(1.0), HAIRLINE).draw();
        };
        for at in 1..=self.in_sight {
            let x = (at as f64 * self.step).round() - 0.5;
            if x < size.width - 1.0 {
                line(painter, (x, 0.0), (x, size.height));
            }
        }
        let y = size.height - 0.5;
        line(painter, (0.0, y), (size.width, y));
    }

    fn accessibility_role(&self) -> Role {
        Role::TabList
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        strip::tell(node, &self.name, Axis::Horizontal);
        if self.several {
            node.set_multiselectable();
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut tabs: Vec<WidgetId> = self.tabs.iter().map(WidgetPod::id).collect();
        // The one dragged is drawn over the others.
        if let Some(drag) = self.drag.filter(|drag| drag.going && drag.tab < tabs.len()) {
            let tab = tabs.remove(drag.tab);
            tabs.push(tab);
        }
        tabs.into_iter().chain([self.all.id()]).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("TabRow", id = id.trace())
    }
}
