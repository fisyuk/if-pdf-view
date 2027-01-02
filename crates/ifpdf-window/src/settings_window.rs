//! The Settings window: an application window
//! with the tab row (View's own and behind them those of the
//! extensions that ask for one, `Session::settings_tabs`) and the shown tab's form, the session's
//! `Content` built by `content::build`. A page of an extension's settings
//! (`Session::settings_pages`) stands in place of the Extensions tab's list, under a head with the
//! button back and the extension's name. The Controls tab has two parts, told
//! apart by a switch in the head: the page of the keyboard shortcuts (`shortcuts_page`),
//! which it opens with, and the tab's content, the mouse's rows. At every round the
//! shown tab's content is built and compared with the last: a change of shape (another tab, another
//! language, another list of options) builds the body again with its bindings; a change of values alone sets them in place (a
//! choice's chosen option, a toggle's state, a field's value, a note's text), so the focus stays
//! where it was. What is in hand stays: a change waits while the body is pressed, a list
//! of it is open or a text half typed ([`refresh`]), and after the body is built anew the focus is
//! on the control it was on, or on a field that asks for it as it appears. The tab is the
//! window's own view state, as the log window's chips are: it opens on View and keeps its tab
//! while open. What a setting does is under an icon after its control,
//! a state in a line under it; Escape closes the open box first ([`hears`]).

use std::mem::Discriminant;
use std::rc::Rc;
use std::time::Instant;

use ifpdf_ui::look;
use ifpdf_ui::look::size::{BUTTON, CORNERS_CELL, GAP, GAP_LARGE, GAP_SMALL, LINE, by_text};
use ifpdf_view_commands::log_rows::EVERY;
use ifpdf_view_commands::{
    APP_EXTENSION, APP_EXTENSIONS, APP_SETTINGS, Chord, Content, DISPLAY_CALIBRATE, DisplayShown,
    Invocation, KeyEvent, Language, Session, SettingNote, SettingsPage, SettingsTab, TextKey,
    Texts,
};
use masonry::accesskit::{Action, ActionRequest, Node, Role, TreeId};
use masonry::app::RenderRoot;
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, CollectionWidget, ErasedAction, EventCtx, KeyboardEvent,
    LayoutCtx, MeasureCtx, NewWidget, PaintCtx, PointerButton, PointerEvent, PropertiesMut,
    PropertiesRef, RegisterCtx, Subwindow, TextEvent, Update, UpdateCtx, Widget, WidgetId,
    WidgetMut, WidgetPod, WidgetTag,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, RoundedRect, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length, SizeDef};
use masonry::peniko::Color;
use masonry::properties::types::CrossAxisAlignment;
use masonry::properties::{ContentColor, Gap, Padding};
use masonry::widgets::{Checkbox, Flex, Label};
use tracing::{Span, trace_span};

use crate::content::{self, Bound, ROW_GAP, Ran, Read, run_of};
#[cfg(target_os = "macos")]
use crate::frame::typed_into;
use crate::frame::{
    Entered, Focus, areas, asked_by, closing_run, field_chord, of_field, step_in, stepped,
    typed_run,
};
use crate::gray;
use crate::hold::Pointer;
use crate::menu::{RowAsked, RowMenu};
use crate::shell::Input;
use crate::shortcuts_page::{self, KeysFocus, Page};
use crate::toolbar_page;
use crate::view::Tree;
use crate::widgets::amount::{Amount, AmountAct, Typed};
use crate::widgets::choice::{Choice, Fill};
use crate::widgets::combo_box::{ComboAct, ComboBox};
use crate::widgets::elided::Elided;
use crate::widgets::explain::{Explain, ExplainAct};
use crate::widgets::list_row::RowAct;
use crate::widgets::listing::{Lay, Listing};
use crate::widgets::menu_bar::Row;
use crate::widgets::ring;
use crate::widgets::scroll::Scroll;
use crate::widgets::tool_menu::Closed;

/// The window's first inner size and its least: as wide as the row of View's own tabs in
/// Russian with the updates, in one line, with a reserve for the systems' fonts; a
/// program whose extensions have tabs in the row is as wide as [`size`] says.
///
///
pub(crate) const SIZE: (f64, f64) = (by_text(1056.0), 670.0);
/// The width with an extension's tab in the row.
pub(crate) const WIDER: f64 = by_text(1186.0);

/// The window's first inner size and its least, by the tabs in its row.
pub(crate) fn size(session: &Session) -> (f64, f64) {
    let tabs = session.settings_tabs();
    let more = (tabs.iter()).any(|(tab, _)| matches!(tab, SettingsTab::Module(_)));
    (if more { WIDER } else { SIZE.0 }, SIZE.1)
}

/// The layout's colors.
pub(crate) const WINDOW: Color = look::color::WINDOW;
const TEXT: Color = look::color::TEXT;
const CURRENT: Color = look::color::CHOSEN;
const CURRENT_TEXT: Color = look::color::ON_CHOSEN;
const RULE: Color = look::color::RULE;
const HOVER: Color = look::color::settings::HOVER;

/// The tab row's room around the tabs, a tab's height, its text's room on each side and the gap
/// between tabs; the row's height with its rule (the layout's).
const ROW_PAD_X: f64 = GAP_LARGE;
const ROW_PAD_Y: f64 = GAP;
const TAB: f64 = BUTTON;
const TAB_PAD: f64 = GAP;
const TAB_GAP: f64 = GAP_SMALL;
const ROW: f64 = 2.0 * ROW_PAD_Y + TAB + LINE.get();
/// The body's room.
const BODY_PAD_X: f64 = 18.0;
const BODY_PAD_Y: f64 = 14.0;
/// Between the head's button back and the extension's name.
const HEAD_GAP: f64 = GAP_LARGE;

pub(crate) const ROOT: WidgetTag<SettingsRoot> = WidgetTag::named("settings root");
pub(crate) const TABS: WidgetTag<TabRow> = WidgetTag::named("settings tabs");
/// The head of a page of an extension's settings, over what scrolls; empty over a tab.
pub(crate) const HEAD: WidgetTag<Flex> = WidgetTag::named("settings head");
pub(crate) const BODY: WidgetTag<Flex> = WidgetTag::named("settings body");
/// The room over and under the switch.
const PART_PAD_Y: f64 = GAP;
/// The box the body scrolls in.
pub(crate) const SCROLL: WidgetTag<Scroll<Flex>> = WidgetTag::named("settings scroll");

/// A tab pressed: the tab to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TabPicked(pub(crate) SettingsTab);

/// One tab of the row: it takes the focus; a click, or Space or Enter while it has the focus,
/// shows its tab.
pub(crate) struct Tab {
    label: WidgetPod<Label>,
    tab: SettingsTab,
    text: String,
    current: bool,
}

impl Tab {
    fn new(tab: SettingsTab, text: String, current: bool) -> Tab {
        let color = if current { CURRENT_TEXT } else { TEXT };
        let label = NewWidget::new(look::label(text.clone())).with_props(ContentColor::new(color));
        Tab {
            label: label.to_pod(),
            tab,
            text,
            current,
        }
    }

    fn set(this: &mut WidgetMut<'_, Tab>, text: &str, current: bool) {
        if this.widget.text != text {
            this.widget.text = text.to_string();
            let mut label = this.ctx.get_mut(&mut this.widget.label);
            Label::set_text(&mut label, text.to_string());
        }
        if this.widget.current != current {
            this.widget.current = current;
            let color = if current { CURRENT_TEXT } else { TEXT };
            this.ctx
                .get_mut(&mut this.widget.label)
                .insert_prop(ContentColor::new(color));
        }
        this.ctx.request_render();
    }
}

impl Widget for Tab {
    type Action = TabPicked;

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
                    ctx.submit_action::<TabPicked>(TabPicked(self.tab));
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
        if let TextEvent::Keyboard(key) = event
            && key.state.is_up()
            && (matches!(&key.key, Key::Character(c) if c == " ")
                || key.key == Key::Named(NamedKey::Enter))
        {
            ctx.submit_action::<TabPicked>(TabPicked(self.tab));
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
            ctx.submit_action::<TabPicked>(TabPicked(self.tab));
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
                (text.get() + 2.0 * TAB_PAD).px()
            }
            Axis::Vertical => TAB.px(),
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
        let shape = RoundedRect::from_rect(area, CORNERS_CELL);
        if self.current {
            painter.fill(shape, CURRENT).draw();
        } else if ctx.is_hovered() {
            painter.fill(shape, HOVER).draw();
        }
        if ctx.is_focus_target() {
            ring::draw(painter, area);
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Tab
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        node.set_label(self.text.clone());
        node.set_selected(self.current);
        node.add_action(Action::Click);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.label.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Tab", id = id.trace())
    }
}

/// Where tabs of `widths` stand in a row `width` wide: each one's x and line. A tab that does not
/// fit what is left of a line opens the next one.
fn tab_places(widths: &[f64], width: f64) -> Vec<(f64, usize)> {
    let (mut x, mut line) = (ROW_PAD_X, 0);
    (widths.iter())
        .map(|&w| {
            if x > ROW_PAD_X && x + w > width - ROW_PAD_X {
                (x, line) = (ROW_PAD_X, line + 1);
            }
            let at = (x, line);
            x += w + TAB_GAP;
            at
        })
        .collect()
}

/// The tab row: the tabs side by side, in further lines where they do not fit, a rule under them.
pub(crate) struct TabRow {
    /// The tabs offered, one a widget of `tabs`.
    offered: Vec<SettingsTab>,
    tabs: Vec<WidgetPod<Tab>>,
}

impl TabRow {
    fn new(tabs: &[(SettingsTab, String)], current: SettingsTab) -> TabRow {
        let (offered, tabs) = (tabs.iter())
            .map(|(tab, title)| {
                let widget = Tab::new(*tab, title.clone(), *tab == current);
                (*tab, NewWidget::new(widget).to_pod())
            })
            .unzip();
        TabRow { offered, tabs }
    }

    /// The button of the tab `id`; none where it is not offered.
    pub(crate) fn button(&self, id: &str) -> Option<WidgetId> {
        let at = self.offered.iter().position(|tab| tab.id() == id)?;
        self.tabs.get(at).map(WidgetPod::id)
    }

    /// The tabs offered, their titles and the current one: a widget whose tab stays at its place is
    /// kept, those from the first that differs on are made anew.
    fn set(this: &mut WidgetMut<'_, TabRow>, tabs: &[(SettingsTab, String)], current: SettingsTab) {
        let same = (this.widget.offered.iter().zip(tabs))
            .take_while(|(had, (tab, _))| *had == tab)
            .count();
        this.widget.offered.truncate(same);
        for gone in this.widget.tabs.split_off(same) {
            this.ctx.remove_child(gone);
        }
        for (pod, (tab, title)) in this.widget.tabs.iter_mut().zip(tabs) {
            Tab::set(&mut this.ctx.get_mut(pod), title, *tab == current);
        }
        let more = TabRow::new(tabs.get(same..).unwrap_or_default(), current);
        this.widget.offered.extend(more.offered);
        this.widget.tabs.extend(more.tabs);
        this.ctx.children_changed();
        this.ctx.request_layout();
    }
}

impl Widget for TabRow {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for tab in &mut self.tabs {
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
        match (axis, len_req) {
            (Axis::Vertical, _) => {
                let widths: Vec<f64> = (self.tabs.iter_mut())
                    .map(|tab| {
                        let (def, across) = (LenDef::MaxContent, Some(TAB.px()));
                        ctx.compute_length(tab, def, LayoutSize::NONE, Axis::Horizontal, across)
                            .get()
                    })
                    .collect();
                let width = cross_length.map_or(f64::INFINITY, Length::get);
                let last = tab_places(&widths, width)
                    .last()
                    .map_or(0, |&(_, line)| line);
                (ROW + last as f64 * (TAB + TAB_GAP)).px()
            }
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let widths: Vec<f64> = (self.tabs.iter_mut())
            .map(|tab| ctx.compute_size(tab, SizeDef::fit(size), size.into()).width)
            .collect();
        let places = tab_places(&widths, size.width);
        for ((tab, width), (x, line)) in self.tabs.iter_mut().zip(widths).zip(places) {
            ctx.run_layout(tab, Size::new(width, TAB));
            let y = ROW_PAD_Y + line as f64 * (TAB + TAB_GAP);
            ctx.place_child(tab, Point::new(x, y));
        }
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let size = ctx.content_box().size();
        let rule = Rect::new(0.0, size.height - LINE.get(), size.width, size.height);
        painter.fill_rect(rule, RULE);
    }

    fn accessibility_role(&self) -> Role {
        Role::TabList
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        self.tabs.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("TabRow", id = id.trace())
    }
}

/// The window's root: the window's color, the tab row on top, a page's head and the body under it.
pub(crate) struct SettingsRoot {
    tabs: WidgetPod<TabRow>,
    head: WidgetPod<Flex>,
    body: WidgetPod<Scroll<Flex>>,
    /// Tells the body that the pointer is over it.
    pointer: Rc<Pointer>,
}

/// Sees where the pointer is before the widget under it.
impl Subwindow for SettingsRoot {
    fn capture_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        self.pointer.capture(ctx, event);
    }
}

impl Widget for SettingsRoot {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.tabs);
        ctx.register_child(&mut self.head);
        ctx.register_child(&mut self.body);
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
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (context, width) = (size.into(), Some(size.width.px()));
        let (least, down) = (LenDef::MinContent, Axis::Vertical);
        let row = ctx.compute_length(&mut self.tabs, least, context, down, width);
        let row = row.get();
        ctx.run_layout(&mut self.tabs, Size::new(size.width, row));
        ctx.place_child(&mut self.tabs, Point::ORIGIN);
        let head = ctx.compute_length(&mut self.head, least, context, down, width);
        let head = head.get();
        ctx.run_layout(&mut self.head, Size::new(size.width, head));
        ctx.place_child(&mut self.head, Point::new(0.0, row));
        let over = row + head;
        let body = Size::new(size.width, (size.height - over).max(0.0));
        ctx.run_layout(&mut self.body, body);
        ctx.place_child(&mut self.body, Point::new(0.0, over));
        let place = Rect::from_origin_size((0.0, over), body);
        self.pointer.placed(ctx, vec![(self.body.id(), place)]);
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        painter.fill_rect(ctx.content_box(), WINDOW);
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.tabs.id(), self.head.id(), self.body.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("SettingsRoot", id = id.trace())
    }

    fn as_subwindow(&mut self) -> Option<&mut dyn Subwindow> {
        Some(self)
    }
}

/// What the window keeps beside its widgets: the tab asked, what the body shows (its tab, its
/// language, its content), the body's bindings, when it repaints with no change of its own.
#[derive(Default)]
pub(crate) struct State {
    tab: SettingsTab,
    /// The display the window is on, as the Window reports it.
    display: Option<ifpdf_view_commands::Display>,
    /// The View tab shows the ruler's line and its field, until Done, a length taken by
    /// Enter or another tab.
    measuring: bool,
    /// The field that last took the focus was ended by Enter, not left, and Calibrate… was not
    /// pressed since.
    entered: bool,
    /// The field Enter was given in last, shared with the root.
    pointer: Rc<Pointer>,
    /// The session's count of lengths taken this one has seen.
    taken: u64,
    shown: Option<(SettingsTab, Language, Content)>,
    /// The page of the keys while the keyboard's part of the tab Controls shows.
    pub(crate) page: Option<Page>,
    /// The page of the toolbar, while its tab is shown.
    pub(crate) toolbar: Option<toolbar_page::Page>,
    /// The switch of the parts while that tab shows.
    switch: Option<Switch>,
    /// The body shows the mouse's part of it.
    shown_mouse: bool,
    /// A part pressed in the switch, the mouse's where true, taken by the next round.
    picked: Option<bool>,
    /// The program's name, for its commands of that tab.
    app: String,
    bound: Vec<(WidgetId, Bound)>,
    /// The head of the page of an extension's settings the body shows.
    head: Option<Head>,
    /// Where the Extensions tab's list was scrolled to as a page took its place.
    place: Option<f64>,
    repaint: Option<Instant>,
    /// The field typed into that has the focus ([`takes_key`], [`gives_key`]).
    field: Option<WidgetId>,
    /// A field that took the focus, to be scrolled into view ([`into_view`]).
    focused: Option<WidgetId>,
    /// The field made anew that Tab goes on from, whose next `Focused` is that anchor's: no one came to
    /// it, and the person may have scrolled away.
    anchored: Option<WidgetId>,
    /// The menu of a row, by the menu key.
    menu: RowMenu,
    /// The session's count of shows of the window this one has seen.
    asked: u64,
    /// What the tab row shows.
    tabs: Vec<(SettingsTab, String)>,
    /// A change of the shown tab waits for a press to be let go or for a list to close, which may
    /// bring no round of their own ([`wake`]).
    waits: bool,
    /// The icon whose box is open: Escape closes it first ([`hears`]).
    open: Option<WidgetId>,
}

/// The switch of the parts of the tab Controls: its segments, Keyboard's first, and the language of
/// their words.
struct Switch {
    choice: WidgetId,
    ids: [WidgetId; 2],
    language: Language,
}

/// A page's head: its page, the words of its button back and the extension's name, and the button
/// with what it runs.
struct Head {
    page: SettingsPage,
    words: [String; 2],
    back: (WidgetId, Bound),
}

impl State {
    /// The switch of the two parts of the tab Controls, Keyboard and Mouse, in the head.
    #[cfg(test)]
    pub(crate) fn switch(&self) -> Option<WidgetId> {
        self.switch.as_ref().map(|switch| switch.choice)
    }

    /// The widgets of the head and the body that act, each with its binding.
    pub(crate) fn bound(&self) -> impl Iterator<Item = (WidgetId, &Bound)> {
        let back = self.head.iter().map(|head| &head.back);
        (back.chain(&self.bound)).map(|(widget, bound)| (*widget, bound))
    }
}

/// The window's root, opening on View; its tab row and the body are filled by the first `refresh`.
/// Made at `now`, it asks its repaint (`fronted`).
pub(crate) fn root(now: Instant) -> (NewWidget<SettingsRoot>, State) {
    let row = NewWidget::new(TabRow::new(&[], SettingsTab::View)).with_tag(TABS);
    let body = NewWidget::new(Flex::column().cross_axis_alignment(CrossAxisAlignment::Start))
        .with_tag(BODY)
        .with_props(Padding {
            top: BODY_PAD_Y.px(),
            bottom: BODY_PAD_Y.px(),
            left: BODY_PAD_X.px(),
            right: BODY_PAD_X.px(),
        })
        // The spacers are the gaps, on every tab alike.
        .with_props(Gap::ZERO);
    let root = SettingsRoot {
        tabs: row.to_pod(),
        head: NewWidget::new(Flex::column()).with_tag(HEAD).to_pod(),
        body: NewWidget::new(Scroll::new(body)).with_tag(SCROLL).to_pod(),
        pointer: Rc::default(),
    };
    let mut state = State {
        pointer: root.pointer.clone(),
        ..State::default()
    };
    fronted(&mut state, now);
    (NewWidget::new(root).with_tag(ROOT), state)
}

/// The window made, focused or fronted at `now`: one repaint asked `EVERY` later, with no change
/// of its own.
///
pub(crate) fn fronted(state: &mut State, now: Instant) {
    state.repaint = Some(now + EVERY);
}

/// The window's repaint asked once it is due at `now` (`fronted`).
pub(crate) fn repaint(tree: &mut impl Tree, state: &mut State, now: Instant) {
    if state.repaint.is_some_and(|at| at <= now) {
        state.repaint = None;
        tree.edit(ROOT, |mut root| root.ctx.request_render());
    }
}

/// The display the window is on, read by the Window: the View tab is built again at the next
/// `refresh` where its content changed.
pub(crate) fn set_display(state: &mut State, display: Option<ifpdf_view_commands::Display>) {
    state.display = display;
}

/// The window's title in `language`.
pub(crate) fn title(texts: &Texts, language: &Language) -> String {
    (texts.get(language, &TextKey::message("settings-title"), &[])).unwrap_or_default()
}

/// The window's round after any other: it is refreshed and the tab it shows then told, for the news
/// of a tab goes by what is seen.
pub(crate) fn round(
    tree: &mut (impl Tree + Focus),
    state: &mut State,
    shell: &mut crate::shell::Shell,
) {
    if state.app != shell.name() {
        state.app = shell.name().to_string();
    }
    if let Some(mouse) = state.picked.take() {
        shell.choose_controls_part(mouse);
    }
    if state.page.as_mut().is_some_and(Page::take_put) {
        shell.session_mut().put_keys_note_away();
    }
    refresh(tree, state, shell.session(), shell.texts());
    state.menu.refresh(tree, ROOT, shell.texts());
    if state.page.as_ref().is_some_and(Page::is_noted) {
        shell.session_mut().keys_note_shown();
    }
    shell.settings_shown(Some(state.tab));
}

/// The window refreshed from the session: the shown tab's content built and compared with
/// the last; the tab row set again where its tabs, their titles or the one shown changed. A shown
/// tab that is offered no more gives way to View, a page of an extension's settings to the
/// Extensions tab, whose list stands again where it was as the page took its place.
///
/// What is in hand stays, in the same tab and language. A change of shape waits, the window as it
/// was with its bindings, while a widget of the body is pressed,
/// a list of it is open or a text is half typed; a change of
/// values waits for an open list alone, and a field with a typed text keeps it. The focus goes to
/// the control at the same place of the body built anew, unless a field appears there that asks for
/// it ([`appeared`]); from the list to a page and back, to the button back and to the page's own
/// ([`focus_back`]); from what is gone with another tab, to the button of the tab that comes.
pub(crate) fn refresh(
    tree: &mut (impl Tree + Focus),
    state: &mut State,
    session: &Session,
    texts: &Texts,
) {
    // The interface's language is the stored one also when this follows `app.language` before
    // the driver's next round has set it.
    let language = session.language();
    content::set_language(language.clone());
    // The tab a command asked for.
    let (asked, tab) = session.settings_asked();
    let mut from_top = false;
    if asked != state.asked {
        state.asked = asked;
        state.tab = tab.unwrap_or(state.tab);
        // `app.settings` asks for the language too by View, whose first row it is.
        from_top = tab == Some(SettingsTab::View);
    }
    let tabs: Vec<_> = (session.settings_tabs().into_iter())
        .map(|(tab, title)| (tab, content::text(texts, &title)))
        .collect();
    let pages = session.settings_pages();
    let page = pages.iter().find(|page| page.tab == state.tab);
    if page.is_some_and(|page| !page.on) {
        state.tab = SettingsTab::Extensions;
    } else if page.is_none() && !tabs.iter().any(|(tab, _)| *tab == state.tab) {
        state.tab = SettingsTab::View;
    }
    let page = page.filter(|page| page.on);
    let taken = session.lengths_taken();
    if taken != state.taken {
        state.taken = taken;
        state.measuring &= !state.entered;
    }
    state.measuring &= state.tab == SettingsTab::View;
    let measuring = state.measuring;
    let display = (state.display.as_ref()).map(|display| DisplayShown { display, measuring });
    let on_controls = state.tab == SettingsTab::Controls;
    let mouse = on_controls && session.controls_mouse();
    // The keyboard's part is its page, not the tab's content.
    let keys = on_controls && !mouse;
    // So is the tab Toolbar.
    let on_toolbar = state.tab == SettingsTab::Toolbar;
    let mut content = match keys || on_toolbar {
        true => Content::List(Vec::new()),
        false => session.settings_content(state.tab, display),
    };
    content.mark_stops();
    gray::dim(session, [&mut content]);
    let last = state.shown.take();
    let (same_tab, same_language) = match &last {
        // Another part of a tab is as another tab.
        Some((tab, shown, _)) => (
            *tab == state.tab && state.shown_mouse == mouse,
            *shown == language,
        ),
        None => (false, false),
    };
    state.shown_mouse = mouse;
    let had_focus = !same_tab && tree.focused().is_some();
    if !same_tab {
        shut(tree, state);
    }
    if !same_tab || state.tabs != tabs {
        let current = page.map_or(state.tab, |_| SettingsTab::Extensions);
        tree.edit(TABS, |mut row| TabRow::set(&mut row, &tabs, current));
        state.tabs = tabs;
    }
    let place = match &last {
        Some((SettingsTab::Extensions, ..)) if !same_tab && page.is_some() => {
            Some(tree.edit(SCROLL, |scroll| scroll.widget.offset()))
        }
        _ => state.place.take(),
    };
    // Another tab opens at its top, not at the last one's place.
    if !same_tab || from_top {
        tree.edit(SCROLL, |mut scroll| Scroll::to_top(&mut scroll));
    }
    // The list of the keys ends where the switch and the find field do, the bar in the padding.
    tree.edit(SCROLL, |mut scroll| Scroll::overlay(&mut scroll, keys));
    let left = if on_controls {
        show_switch(tree, state, texts, &language, mouse);
        if mouse {
            if state.page.take().is_some() {
                tree.edit(HEAD, |mut head| Flex::remove(&mut head, 1));
            }
            state.waits = false;
        } else {
            state.waits =
                shortcuts_page::refresh(tree, &mut state.page, session, texts, &state.app);
        }
        None
    } else {
        state.page = None;
        state.switch = None;
        let left = set_head(tree, state, texts, page);
        state.waits = on_toolbar && toolbar_page::refresh(tree, &mut state.toolbar, session, texts);
        left
    };
    if !on_toolbar {
        state.toolbar = None;
    }
    // A row made anew under its open menu.
    if (state.menu.row()).is_some_and(|row| on_toolbar && tree.look(row, |_| ()).is_none()) {
        state.menu.follows(None);
    }
    // The place is of the list the shown page stands for.
    state.place = place.filter(|_| page.is_some());
    let place = place.filter(|_| page.is_none() && state.tab == SettingsTab::Extensions);
    let mut focused = None;
    if let Some((_, _, old)) = last.as_ref().filter(|_| same_tab && !same_language) {
        focused = focused_control(tree, &state.bound, &controls(texts, old, &state.bound));
    }
    if let Some((tab, shown, old)) = last.filter(|_| same_tab && same_language) {
        if old == content {
            state.shown = Some((tab, shown, old));
            return;
        }
        let hand = in_hand(tree, &state.bound);
        if !hand.list
            && blank(&old) == blank(&content)
            && set_in_place(tree, &mut state.bound, texts, &old, &content)
        {
            state.shown = Some((tab, shown, content));
            return;
        }
        if hand.pressed || hand.list || hand.typed {
            // The end of an edit is an action of its own, and so a round.
            state.waits |= hand.pressed || hand.list;
            state.shown = Some((tab, shown, old));
            return;
        }
        focused = focused_control(tree, &state.bound, &controls(texts, &old, &state.bound));
    }
    // A field that Enter took the text of: Tab goes on from it.
    let entered = (state
        .pointer
        .entered()
        .filter(|_| same_tab && tree.focused().is_none()))
    .and_then(|field| Entered::of(&state.bound, field, false));
    // The box goes with its icon.
    shut(tree, state);
    let rows = match &content {
        Content::List(items) => items.as_slice(),
        other => std::slice::from_ref(other),
    };
    let mut bound = Vec::new();
    // The body of the keyboard's part is its page's list, that of the toolbar its page.
    if !keys && !on_toolbar {
        let build = match mouse {
            true => content::build_wheel_row,
            false => content::build_in_settings,
        };
        let title = (state.tabs.iter()).find(|(tab, _)| *tab == state.tab);
        let _titled = content::titled(title.map_or("", |(_, title)| title));
        // An extension's rows stand in one list of all its tab's items.
        let listed = rows.iter().any(|row| matches!(row, Content::Row { .. }));
        let list = listed.then(|| {
            let item = |row| content::listed(row, build(texts, row, &mut bound));
            let items = rows.iter().map(item).collect();
            let (stretch, gap) = (false, ROW_GAP.px());
            NewWidget::new(Listing::new(content::title(), Lay { stretch, gap }, items))
        });
        let rows = if listed { &[][..] } else { rows };
        tree.edit(BODY, |mut body| {
            Flex::clear(&mut body);
            if let Some(list) = list {
                Flex::add_fixed(&mut body, list);
            }
            for (at, row) in rows.iter().enumerate() {
                if at > 0 {
                    Flex::add_fixed_spacer(&mut body, ROW_GAP.px());
                }
                Flex::add_fixed(&mut body, build(texts, row, &mut bound));
            }
        });
    }
    // What had the focus went with the tab, and the toolkit took the focus from it: what comes takes
    // it.
    let gone = had_focus && tree.focused().is_none();
    // The fields the tab had; another tab had none of them.
    let had = if same_tab {
        fields(&state.bound)
    } else {
        Vec::new()
    };
    if let Some(field) = appeared(&bound, &asking(texts, &content), had) {
        for area in areas(tree, std::slice::from_ref(field)) {
            tree.focus_text(area);
        }
    } else if let Some((control, before)) = focused {
        refocus(
            tree,
            &bound,
            &controls(texts, &content, &bound),
            &control,
            before,
        );
    } else if gone && let Some(head) = &state.head {
        tree.focus(head.back.0);
    } else if gone {
        // The tab has no head to take the focus.
        focus_tab(tree, state.tab);
    }
    let entered = entered.filter(|_| tree.focused().is_none());
    let entered = entered.and_then(|entered| entered.follow(tree, &bound));
    state.anchored = entered.filter(|_| state.pointer.entered() != entered);
    state.pointer.enter(entered);
    if let Some(left) = left.filter(|_| state.tab == SettingsTab::Extensions) {
        // The body is laid out by its own edit: the list has its height again.
        if let Some(place) = place {
            tree.edit(SCROLL, |mut scroll| Scroll::to(&mut scroll, place));
        }
        if gone {
            focus_back(tree, &bound, &left, place.is_none());
        }
    }
    state.field = state
        .field
        .filter(|field| bound.iter().any(|(id, _)| id == field));
    state.bound = bound;
    state.shown = Some((state.tab, language, content));
}

/// The switch of the parts of the tab Controls in the head, the mouse's chosen where `mouse`: made as
/// the tab comes, its words and the chosen one set in place from then on, so that it keeps the focus.
fn show_switch(
    tree: &mut (impl Tree + Focus),
    state: &mut State,
    texts: &Texts,
    language: &Language,
    mouse: bool,
) {
    let say =
        |id: &str| content::text(texts, &ifpdf_view_commands::Text::Key(TextKey::message(id)));
    let words = [say("settings-keys"), say("settings-mouse")];
    let name = (state.tabs.iter()).find(|(tab, _)| *tab == SettingsTab::Controls);
    let name = name.map(|(_, title)| title.clone()).unwrap_or_default();
    match &mut state.switch {
        Some(switch) => {
            let changed = switch.language != *language;
            switch.language.clone_from(language);
            tree.edit_id(switch.choice, |mut choice| {
                let mut choice = choice.downcast::<Choice>();
                if changed {
                    Choice::set_words(&mut choice, name, &words);
                }
                Choice::set_chosen(&mut choice, Some(usize::from(mouse)));
            });
        }
        None => {
            set_head(tree, state, texts, None);
            let (choice, ids) = Choice::new(&name, &words, Some(usize::from(mouse)));
            let Ok(ids) = <[WidgetId; 2]>::try_from(ids) else {
                return;
            };
            let choice = NewWidget::new(choice.filled(Fill::Equal));
            state.switch = Some(Switch {
                choice: choice.id(),
                ids,
                language: language.clone(),
            });
            let line = Flex::column()
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_fixed(choice);
            let line = NewWidget::new(line).with_props((
                Gap::ZERO,
                Padding {
                    top: PART_PAD_Y.px(),
                    bottom: PART_PAD_Y.px(),
                    left: BODY_PAD_X.px(),
                    right: BODY_PAD_X.px(),
                },
            ));
            tree.edit(HEAD, |mut head| Flex::add_fixed(&mut head, line));
        }
    }
}

/// Closes the open box: the toolkit keeps one whose icon is gone.
fn shut(tree: &mut impl Tree, state: &mut State) {
    if let Some(icon) = state.open.take() {
        tree.edit_id(icon, |mut icon| Explain::shut(&mut icon.downcast()));
    }
}

/// Shows the head of `page`, none over a tab; the page it was of where that one is shown no more. The
/// button back keeps the focus where its words change with the language.
fn set_head(
    tree: &mut (impl Tree + Focus),
    state: &mut State,
    texts: &Texts,
    page: Option<&SettingsPage>,
) -> Option<SettingsPage> {
    let words = page.map(|page| {
        let title = ifpdf_view_commands::Text::Key(TextKey::message("settings-tab-extensions"));
        [&title, &page.name].map(|word| content::text(texts, word))
    });
    let had = state.head.take();
    if let (Some(head), Some(page), Some(words)) = (&had, page, &words)
        && head.page.tab == page.tab
        && head.words == *words
    {
        state.head = had;
        return None;
    }
    let focused = tree.focused();
    let back = tree.edit(HEAD, |mut head| {
        Flex::clear(&mut head);
        let [title, name] = words.as_ref()?;
        let (button, id) = content::low_button(format!("‹ {title}"), title.clone(), true);
        let row = Flex::row()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .with_fixed(button)
            .with_fixed_spacer(HEAD_GAP.px())
            .with(NewWidget::new(Elided::told(name.clone())), 1.0);
        let row = NewWidget::new(row)
            .with_props(Gap::ZERO)
            .with_props(Padding {
                top: BODY_PAD_Y.px(),
                bottom: 0.0.px(),
                left: BODY_PAD_X.px(),
                right: BODY_PAD_X.px(),
            });
        Flex::add_fixed(&mut head, row);
        Some(id)
    });
    if let (Some(id), Some(page), Some(words)) = (back, page, words) {
        let run = Invocation::bare(APP_EXTENSIONS.as_str());
        if had.as_ref().is_some_and(|had| Some(had.back.0) == focused) {
            tree.focus(id);
        }
        state.head = Some(Head {
            page: page.clone(),
            words,
            back: (id, Bound::Run(run)),
        });
    }
    had.map(|head| head.page)
        .filter(|had| page.is_none_or(|page| page.tab != had.tab))
}

/// The focus given back to the Extensions tab from the page `left`: to the page's button, to the
/// switch of its extension where that is off, to the tab in the row where neither takes it. With
/// `show` the one that took it is scrolled into view.
fn focus_back(
    tree: &mut (impl Tree + Focus),
    bound: &[(WidgetId, Bound)],
    left: &SettingsPage,
    show: bool,
) {
    let runs = |id: &str, key: &str, value: &str| {
        let of = |bound: &Bound| match bound {
            Bound::Run(run) => {
                run.id == id && run.settings.get(key).is_some_and(|own| own == value)
            }
            _ => false,
        };
        (bound.iter()).find_map(|(widget, bound)| of(bound).then_some(*widget))
    };
    let button = runs(APP_SETTINGS.as_str(), "tab", left.tab.id());
    let switch = runs(APP_EXTENSION.as_str(), "id", left.extension);
    for widget in [button, switch].into_iter().flatten() {
        if tree.focus(widget) {
            if show {
                tree.show_widget(widget);
            }
            return;
        }
    }
    focus_tab(tree, SettingsTab::Extensions);
}

/// The focus given to the button of `tab` in the row of tabs.
fn focus_tab(tree: &mut (impl Tree + Focus), tab: SettingsTab) {
    if let Some(tab) = tree.edit(TABS, |row| row.widget.button(tab.id())) {
        tree.focus(tab);
    }
}

/// What of the body is in hand.
#[derive(Clone, Copy, Default)]
struct InHand {
    /// A widget of it is pressed.
    pressed: bool,
    /// A list of a field of it is open.
    list: bool,
    /// A text is half typed in a field of it.
    typed: bool,
}

fn in_hand(tree: &mut impl Tree, bound: &[(WidgetId, Bound)]) -> InHand {
    let mut hand = InHand {
        pressed: tree.edit(BODY, |body| body.ctx.has_active()),
        ..InHand::default()
    };
    for (id, bound) in bound {
        let of_field = tree.edit_id(*id, |mut field| match bound {
            Bound::Amount { .. } => (false, field.downcast::<Amount>().widget.typing()),
            Bound::Field { .. } => (false, field.downcast::<Typed>().widget.typing()),
            Bound::Entry { .. } | Bound::Pick => {
                let field = field.downcast::<ComboBox>();
                (field.widget.list().is_some(), field.widget.typing())
            }
            _ => (false, false),
        });
        let (list, typed) = of_field.unwrap_or_default();
        hand.list |= list;
        hand.typed |= typed;
    }
    hand
}

/// What tells a control of the body from the others when the body is built anew: the kind of its
/// binding and the command it runs, for a choice from a list that of the first row that runs one, for a
/// segmented choice that of its first segment, whose binding is right after its own.
type Control = ((Discriminant<Bound>, &'static str), Option<String>);

/// The controls of `bound`, the bindings of `content`, in their order.
fn controls(texts: &Texts, content: &Content, bound: &[(WidgetId, Bound)]) -> Vec<Control> {
    let mut all = Vec::new();
    slots(texts, content, &mut all);
    let mut picks = all.iter().filter_map(|slot| match slot {
        Slot::Pick(_, rows) => Some(rows.iter().find_map(|row| match row {
            Row::Run { run, .. } => run_of(run).map(|run| run.id.clone()),
            _ => None,
        })),
        _ => None,
    });
    let after = bound.iter().skip(1).map(|(_, next)| Some(next));
    (bound.iter().zip(after.chain([None])))
        .map(|((_, bound), next)| {
            let command = match bound {
                Bound::Pick => picks.next().flatten(),
                Bound::Choice => match next {
                    Some(Bound::Run(run)) => Some(run.id.clone()),
                    _ => None,
                },
                Bound::Run(run)
                | Bound::Field { run, .. }
                | Bound::Amount { run, .. }
                | Bound::Entry { run, .. } => Some(run.id.clone()),
                _ => None,
            };
            (bound.kind(), command)
        })
        .collect()
}

/// The control of `bound` with the focus, and how many alike stand before it.
fn focused_control(
    tree: &mut impl Tree,
    bound: &[(WidgetId, Bound)],
    controls: &[Control],
) -> Option<(Control, usize)> {
    let focused = tree.focused()?;
    let at = bound.iter().position(|one| {
        one.0 == focused || areas(tree, std::slice::from_ref(one)).contains(&focused)
    })?;
    let control = controls.get(at)?;
    let before = controls.iter().take(at).filter(|one| *one == control);
    Some((control.clone(), before.count()))
}

/// The focus given to the control of `bound` alike `control` with `before` such before it, as
/// `frame::refresh` gives it back among text areas; to none where there is none. A
/// disabled one takes no focus, and Tab goes on from it.
fn refocus(
    tree: &mut (impl Tree + Focus),
    bound: &[(WidgetId, Bound)],
    controls: &[Control],
    control: &Control,
    before: usize,
) {
    let mut alike = bound
        .iter()
        .zip(controls)
        .filter(|(_, one)| *one == control);
    let Some((one, _)) = alike.nth(before) else {
        return;
    };
    match areas(tree, std::slice::from_ref(one)).first() {
        Some(area) if tree.focus_text(*area) => {}
        Some(_) => tree.anchor(one.0),
        None => tree.give(one.0),
    }
}

/// What tells a field typed into from the others: what it runs, by the settings too, which name the
/// row of a field that moves from one to another, and at which key.
type Field = (Invocation, String);

fn field(bound: &Bound) -> Option<Field> {
    match bound {
        Bound::Entry { run, key, .. } => Some((run.clone(), key.clone())),
        _ => None,
    }
}

/// The fields typed into of `bound`, in their order.
fn fields(bound: &[(WidgetId, Bound)]) -> Vec<Field> {
    (bound.iter())
        .filter_map(|(_, bound)| field(bound))
        .collect()
}

/// The fields of `content` that ask for the focus when they appear.
fn asking(texts: &Texts, content: &Content) -> Vec<Field> {
    let mut all = Vec::new();
    slots(texts, content, &mut all);
    (all.iter())
        .filter_map(|slot| match slot {
            Slot::Entry(_, bound, true) => field(bound),
            _ => None,
        })
        .collect()
}

/// The first field of `bound` among those `asking` for the focus that was not among those the tab
/// `had`; of alike ones the later are the new ones, as [`refocus`] counts them.
fn appeared<'a>(
    bound: &'a [(WidgetId, Bound)],
    asking: &[Field],
    mut had: Vec<Field>,
) -> Option<&'a (WidgetId, Bound)> {
    bound.iter().find(|(_, bound)| {
        let Some(field) = field(bound) else {
            return false;
        };
        match had.iter().position(|old| *old == field) {
            Some(at) => {
                had.swap_remove(at);
                false
            }
            None => asking.contains(&field),
        }
    })
}

/// When the window asks a round with no event of its own: while the Memory tab is shown and the
/// disk store's thread has work in hand (after a Clear or a new Disk Cache bound, or writes), a
/// round every 250 ms, so that its in-use line follows the thread's count until it is idle;
/// the same while a change waits for a press or an open list, a release beside the widget and
/// a list closed by Escape bringing none; its repaint when one is asked (`fronted`).
pub(crate) fn wake(state: &State, session: &Session, now: Instant) -> Option<Instant> {
    let settling = state.tab == SettingsTab::Memory && session.disk_settling();
    let again = (settling || state.waits).then(|| now + EVERY);
    again.into_iter().chain(state.repaint).min()
}

/// What a widget's action asks: a tab pressed is shown at the next refresh and runs nothing; a
/// bound widget's invocation (a field's with its entered text at its key), or why its text is not taken.
pub(crate) fn act(
    tree: &mut (impl Tree + Focus),
    state: &mut State,
    widget: WidgetId,
    action: ErasedAction,
) -> Option<Input> {
    let action = match action.downcast::<TabPicked>() {
        Ok(picked) => {
            state.tab = picked.0;
            return None;
        }
        Err(action) => action,
    };
    if let Some(act) = action.downcast_ref::<ExplainAct>() {
        match act {
            ExplainAct::Came => state.focused = Some(widget),
            ExplainAct::Open(true) => {
                // One box at a time, whatever holds the other: Escape closes the one it finds.
                if state.open != Some(widget) {
                    shut(tree, state);
                }
                state.open = Some(widget);
            }
            ExplainAct::Open(false) => state.open = state.open.filter(|open| *open != widget),
        }
        return None;
    }
    if let Some(Closed(run)) = action.downcast_ref() {
        if let Some(row) = state.menu.closed() {
            tree.focus(row);
        }
        let run = run.as_ref().and_then(run_of).cloned();
        if let (Some(page), Some(run)) = (&mut state.toolbar, &run) {
            toolbar_page::ran(page, run);
        }
        return run.map(Input::Run);
    }
    if let Some(page) = &mut state.toolbar {
        let (menu, focused) = (&state.menu, &mut state.focused);
        return toolbar_page::act(tree, page, menu, focused, widget, &action).map(Input::Run);
    }
    let part =
        (state.switch.as_ref()).and_then(|switch| switch.ids.iter().position(|id| *id == widget));
    if let Some(part) = part {
        state.picked = Some(part == 1);
        return None;
    }
    if let Some(focus) = shortcuts_page::focus_of(&action) {
        if focus == KeysFocus::Came {
            state.focused = Some(widget);
        }
        if let Some(page) = &mut state.page {
            shortcuts_page::focus_moved(tree, page, focus);
        }
        return None;
    }
    if let Some(page) = &mut state.page
        && state.bound.iter().all(|(own, _)| *own != widget)
    {
        return shortcuts_page::act(tree, page, widget, action).map(Input::Run);
    }
    let bound = (state.bound())
        .find(|(id, _)| *id == widget)
        .map(|(_, bound)| bound.clone())?;
    match bound {
        Bound::Run(run) if run.id == DISPLAY_CALIBRATE => {
            state.measuring = run.settings.get("on").is_some_and(|on| on == true);
            state.entered = false;
            None
        }
        Bound::Run(run) => Some(Input::Run(run)),
        Bound::Pick => match *action.downcast::<ComboAct>().ok()? {
            ComboAct::List(run) => run_of(&run).cloned().map(Input::Run),
            _ => None,
        },
        Bound::Entry { .. } => {
            let (text, left) = match *action.downcast::<ComboAct>().ok()? {
                ComboAct::Entered(text) => {
                    state.pointer.enter(Some(widget));
                    (text, false)
                }
                ComboAct::Left(text) => {
                    state.field = state.field.filter(|field| *field != widget);
                    (text?, true)
                }
                ComboAct::List(run) => return run_of(&run).cloned().map(Input::Run),
                ComboAct::Focused => {
                    state.field = Some(widget);
                    if state.anchored.take() != Some(widget) {
                        state.focused = Some(widget);
                    }
                    return None;
                }
                ComboAct::Escape | ComboAct::Pressed => return None,
            };
            asked_by(typed_run(bound, &text, left))
        }
        // Enter, and the focus leaving with a typed text, as in the frame; an
        // amount's number, a length with its unit, the same way.
        Bound::Field { .. } | Bound::Amount { .. } => {
            match *action.downcast::<AmountAct>().ok()? {
                AmountAct::Entered(text) => {
                    state.entered = true;
                    state.pointer.enter(Some(widget));
                    asked_by(typed_run(bound, &text, false))
                }
                AmountAct::Left(text) => {
                    state.field = state.field.filter(|field| *field != widget);
                    asked_by(typed_run(bound, &text?, true))
                }
                AmountAct::Focused => {
                    state.field = Some(widget);
                    if state.anchored.take() != Some(widget) {
                        state.entered = false;
                        state.focused = Some(widget);
                    }
                    None
                }
            }
        }
        // A row, as in a panel's own window.
        Bound::Row {
            run,
            context,
            tree: branch,
            eye,
            fold,
            ..
        } => match *action.downcast::<RowAct>().ok()? {
            RowAct::Click(click) => {
                let secondary = click.secondary || (click.control && cfg!(target_os = "macos"));
                match context.filter(|_| secondary) {
                    Some(context) => Some(Input::Run(context)),
                    None => content::clicked(click, run, branch, (eye, fold)).map(Input::from),
                }
            }
            RowAct::Focused => {
                state.focused = Some(widget);
                None
            }
            RowAct::Step(step) => {
                let bound: Vec<_> = state.bound().collect();
                match content::step_among(&bound, widget, step)? {
                    Ok(row) => {
                        tree.focus(row);
                        None
                    }
                    Err(fold) => Some(Input::Run(fold)),
                }
            }
            RowAct::Menu(of, selected) => {
                state.menu.ask(RowAsked {
                    row: widget,
                    of,
                    context: context?,
                    selected,
                });
                None
            }
            RowAct::Hover(_) | RowAct::Left => None,
        },
        _ => None,
    }
}

/// What the window runs as it closes: the value typed and not taken yet, as at leaving its field.
///
pub(crate) fn closing(tree: &mut impl Tree, state: &State) -> Read<Ran> {
    if let Some(page) = &state.page {
        return Ok(shortcuts_page::take_name(tree, page).map(Ran::from));
    }
    closing_run(tree, state.bound.iter().map(|(id, bound)| (*id, bound)))
}

/// What is half typed in the window, before a command of the person's ([`crate::half_typed`]): as at its
/// close. So a name that Enter alone enters, a new printing method's, stays in its field.
pub(crate) fn half_typed(tree: &mut impl Tree, state: &State) -> Option<Input> {
    asked_by(closing(tree, state))
}

/// Whether a field of the window is typed into, the name of a shortcut set among them.
#[cfg(target_os = "macos")]
pub(crate) fn typing(tree: &impl Tree, state: &State) -> bool {
    let naming = state.page.as_ref().and_then(shortcuts_page::naming);
    let mut fields = (state.bound.iter().map(|(id, _)| *id)).chain(naming);
    fields.any(|id| typed_into(tree, id))
}

/// The field whose list a key opens before the window's widgets see it: Alt+Down, with the focus in a
/// field typed into. A choice takes the key itself.
pub(crate) fn takes_key(state: &State, chord: Chord) -> Option<WidgetId> {
    let entry = |field: &WidgetId| {
        let mut bound = state.bound.iter();
        bound.any(|(id, bound)| id == field && matches!(bound, Bound::Entry { .. }))
    };
    state
        .field
        .filter(|_| crate::keys::opens_list(chord))
        .filter(entry)
}

/// A key the window's field in use gives away before the window's widgets see it: the one that opens
/// its list ([`takes_key`]), a step of its number ([`step`]), and a chord by the document window's
/// rule ([`field_chord`]).
pub(crate) fn gives_key(
    state: &State,
    event: &KeyboardEvent,
    bound: impl Fn(Chord) -> bool,
) -> Option<(Chord, KeyEvent)> {
    if state.page.as_ref().is_some_and(Page::is_naming) {
        return field_chord(event, bound, ifpdf_ui::press::Platform::current());
    }
    state.field?;
    (crate::keys::of(event).filter(|(chord, _)| takes_key(state, *chord).is_some()))
        .or_else(|| stepped(of_field(state.bound(), state.field), event))
        .or_else(|| field_chord(event, bound, ifpdf_ui::press::Platform::current()))
}

/// What the window does with a key before its widgets.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Heard {
    /// Escape closes the open box of an icon, and that alone.
    Shut,
    /// The page of the keys takes it.
    Keys(shortcuts_page::Heard),
}

/// A key the window takes before its widgets: Escape with the box of an icon open, and what the page
/// of the keys takes ([`shortcuts_page::hears`]).
pub(crate) fn hears(state: &State, event: &KeyboardEvent) -> Option<Heard> {
    if state.open.is_some() && event.key == Key::Named(NamedKey::Escape) && event.state.is_down() {
        return Some(Heard::Shut);
    }
    let page = state.page.as_ref()?;
    shortcuts_page::hears(page, event).map(Heard::Keys)
}

/// Whether every key of the window goes to the page of the keys, and none to a menu.
#[cfg(any(target_os = "macos", target_os = "windows", test))]
pub(crate) fn takes_keys(state: &State) -> bool {
    state.page.as_ref().is_some_and(Page::takes_keys)
}

/// What a key [`hears`] took runs.
pub(crate) fn heard(
    tree: &mut (impl Tree + Focus),
    state: &mut State,
    heard: Heard,
) -> Option<Invocation> {
    match heard {
        Heard::Shut => {
            shut(tree, state);
            None
        }
        Heard::Keys(heard) => shortcuts_page::heard(tree, state.page.as_mut()?, heard),
    }
}

/// What a step of the number of the field in use runs, by [`step_in`].
pub(crate) fn step(
    tree: &mut impl Tree,
    state: &State,
    chord: Chord,
) -> Option<Option<Invocation>> {
    step_in(tree, state.bound(), state.field, chord)
}

/// The field that took the focus scrolled into view: the toolkit asks the
/// body's `Scroll` to pan only on a screen reader's request, not when Tab moves the focus, so the
/// window asks it as a screen reader would.
pub(crate) fn into_view(root: &mut RenderRoot, state: &mut State) {
    // A strip of the page of the keys may be gone again by now.
    let focused = state.focused.take();
    if let Some(widget) = focused.filter(|widget| root.has_widget(*widget)) {
        root.handle_access_event(ActionRequest {
            action: Action::ScrollIntoView,
            target_tree: TreeId::ROOT,
            target_node: widget.to_raw().into(),
            data: None,
        });
        // The box of an icon scrolled so stands by it again.
        let icon = root.get_widget(widget);
        if icon.is_some_and(|icon| icon.downcast::<Explain>().is_some()) {
            root.edit_widget(widget, |mut icon| Explain::follow(&mut icon.downcast()));
        }
    }
}

/// A value a bound widget shows, in the order `content::build` binds the widgets.
#[derive(Clone, Debug, PartialEq)]
enum Slot {
    /// A choice's chosen option.
    Chosen(Option<usize>),
    /// A choice from a list: its words and its list's rows.
    Pick(String, Vec<Row>),
    /// What a segment or a button runs.
    Run(Invocation),
    /// A toggle's state and what it runs.
    Toggle(bool, Invocation),
    /// A field's text, and what it runs at which key.
    Field(String, Bound),
    /// A note's or a warning's text.
    Note(String),
    /// An entry's given text, with what it runs ([`content::entry_bound`]), and whether it asks for
    /// the focus.
    Entry(String, Bound, bool),
    /// What an amount's number runs, at which key, read how.
    Amount(Bound),
    /// The number of a stepped field, as shown, with its steps.
    Stepped(String, Bound),
    /// A tip's (i).
    Tip,
    /// The icon of what a setting does.
    Explain,
    /// What a row runs, after its items' own.
    Row(Bound),
}

impl Slot {
    fn bound(self) -> Bound {
        match self {
            Slot::Chosen(_) => Bound::Choice,
            Slot::Pick(..) => Bound::Pick,
            Slot::Run(run) | Slot::Toggle(_, run) => Bound::Run(run),
            Slot::Note(_) => Bound::Note,
            Slot::Field(_, bound)
            | Slot::Entry(_, bound, _)
            | Slot::Amount(bound)
            | Slot::Stepped(_, bound)
            | Slot::Row(bound) => bound,
            Slot::Tip => Bound::Tip,
            Slot::Explain => Bound::Explain,
        }
    }
}

/// The values of `content`'s bound widgets, in their binding order.
fn slots(texts: &Texts, item: &Content, out: &mut Vec<Slot>) {
    match item {
        Content::List(items) => {
            for item in items {
                slots(texts, item, out);
            }
        }
        Content::Setting { control, note, .. } => {
            slots(texts, control, out);
            match note {
                Some(SettingNote::InSight(note)) => {
                    out.push(Slot::Note(content::text(texts, note)));
                }
                Some(SettingNote::About(_)) => out.push(Slot::Explain),
                // Under the icon of the row before.
                Some(SettingNote::Shared(_)) | None => {}
            }
        }
        Content::Explained { text, .. } => {
            out.push(Slot::Note(content::text(texts, text)));
            out.push(Slot::Explain);
        }
        Content::Choice {
            options, chosen, ..
        } => {
            out.push(Slot::Chosen(*chosen));
            out.extend(options.iter().map(|(_, run)| Slot::Run(run.clone())));
        }
        Content::Pick {
            options, chosen, ..
        } => {
            let (given, rows) = content::picked(texts, options, *chosen);
            out.push(Slot::Pick(given, rows));
        }
        Content::Toggle { on, run, .. } => out.push(Slot::Toggle(*on, run.clone())),
        // The Extensions tab's rows.
        Content::Row {
            items,
            run,
            context,
            hover,
            ..
        } => {
            for item in items {
                slots(texts, item, out);
            }
            out.push(Slot::Row(Bound::Row {
                run: run.clone(),
                context: context.clone(),
                hover: hover.clone(),
                // Its keys run nothing in this window.
                tree: None,
                eye: None,
                fold: None,
                under: false,
            }));
        }
        Content::Field {
            value, run, key, ..
        } => {
            let shown = match value {
                serde_json::Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            let (run, key, many) = (run.clone(), key.clone(), false);
            out.push(Slot::Field(shown, Bound::Field { run, key, many }));
        }
        Content::Lines {
            value, run, key, ..
        } => {
            let (run, key, many) = (run.clone(), key.clone(), true);
            out.push(Slot::Field(value.clone(), Bound::Field { run, key, many }));
        }
        // One with a tooltip is bound twice: its button, and what tells the tooltip.
        Content::Button { run, tip, .. } => {
            out.extend(tip.iter().map(|_| Slot::Run(run.clone())));
            out.push(Slot::Run(run.clone()));
        }
        Content::Note(note) | Content::Warning(note) => {
            out.push(Slot::Note(content::text(texts, note)));
        }
        Content::Entry { value, focus, .. } => out.extend(
            content::entry_bound(texts, item)
                .map(|bound| Slot::Entry(content::text(texts, value), bound, *focus)),
        ),
        // In `content::build`'s order: the check's run, the tip, the number.
        Content::Amount { tip, check, .. } => {
            if let Some((_, Some(run))) = check {
                out.push(Slot::Run(run.clone()));
            }
            if tip.is_some() {
                out.push(Slot::Tip);
            }
            out.extend(content::amount_bound(texts, item).map(Slot::Amount));
        }
        Content::Stepped { amount, step } => {
            slots(texts, amount, out);
            if let Content::Amount {
                value, decimals, ..
            } = amount.as_ref()
            {
                let shown = crate::widgets::amount::shown(*value, *decimals);
                out.push(Slot::Stepped(shown, Bound::Stepped(*value, *step)));
            }
        }
        _ => {}
    }
}

/// `content` with its values blanked: equal blanks differ only in values set in place.
fn blank(item: &Content) -> Content {
    let none = || ifpdf_view_commands::Text::Plain(String::new());
    let mut out = item.clone();
    match &mut out {
        Content::List(items) | Content::Row { items, .. } => {
            for item in items.iter_mut() {
                *item = blank(item);
            }
        }
        Content::Setting { control, note, .. } => {
            let blanked = blank(control);
            **control = blanked;
            // Another explanation is another shape: the control is described by it too.
            if let Some(SettingNote::InSight(note)) = note {
                *note = none();
            }
        }
        Content::Choice { chosen, .. } => *chosen = None,
        Content::Pick {
            options, chosen, ..
        } => {
            *chosen = 0;
            for option in options {
                option.run.settings = serde_json::Value::Null;
            }
        }
        Content::Stepped { amount, .. } => {
            if let Content::Amount { value, run, .. } = amount.as_mut() {
                *value = 0.0;
                run.settings = serde_json::Value::Null;
            }
        }
        Content::Toggle { on, run, .. } => {
            *on = false;
            run.settings = serde_json::Value::Null;
        }
        Content::Field { value, run, .. } => {
            *value = serde_json::Value::Null;
            run.settings = serde_json::Value::Null;
        }
        Content::Lines { value, run, .. } => {
            value.clear();
            run.settings = serde_json::Value::Null;
        }
        Content::Entry {
            value, run, focus, ..
        } => {
            *value = none();
            run.settings = serde_json::Value::Null;
            *focus = false;
        }
        Content::Note(note) | Content::Warning(note) => *note = none(),
        _ => {}
    }
    out
}

/// The changed values of `old` to `new` set in place and the bindings replaced (a toggle's and a
/// field's invocation carry the value); `false`, nothing done, when the bindings do not match.
fn set_in_place(
    tree: &mut impl Tree,
    bound: &mut [(WidgetId, Bound)],
    texts: &Texts,
    old: &Content,
    new: &Content,
) -> bool {
    let (mut before, mut now) = (Vec::new(), Vec::new());
    slots(texts, old, &mut before);
    slots(texts, new, &mut now);
    if before.len() != bound.len() || now.len() != bound.len() {
        return false;
    }
    for ((id, binding), (before, now)) in bound.iter_mut().zip(before.into_iter().zip(now)) {
        if before != now {
            let id = *id;
            match &now {
                Slot::Chosen(chosen) => {
                    tree.edit_id(id, |mut widget| {
                        Choice::set_chosen(&mut widget.downcast::<Choice>(), *chosen);
                    });
                }
                Slot::Pick(given, rows) => {
                    let (given, rows) = (given.clone(), rows.clone());
                    tree.edit_id(id, |mut widget| {
                        ComboBox::set_chosen(&mut widget.downcast(), given, rows);
                    });
                }
                Slot::Toggle(on, _) => {
                    tree.edit_id(id, |mut widget| {
                        Checkbox::set_checked(&mut widget.downcast::<Checkbox>(), *on);
                    });
                }
                Slot::Field(text, ..) => {
                    tree.edit_id(id, |mut widget| {
                        Typed::set_given(&mut widget.downcast::<Typed>(), text);
                    });
                }
                Slot::Entry(text, ..) => {
                    tree.edit_id(id, |mut widget| {
                        ComboBox::set_given(&mut widget.downcast::<ComboBox>(), text);
                    });
                }
                Slot::Stepped(text, _) => {
                    tree.edit_id(id, |mut widget| {
                        Amount::set_given(&mut widget.downcast::<Amount>(), text);
                    });
                }
                Slot::Note(text) => {
                    tree.edit_id(id, |mut widget| {
                        if let Some(mut cut) = widget.try_downcast::<Elided>() {
                            return Elided::set_text(&mut cut, text.clone());
                        }
                        Label::set_text(&mut widget.downcast::<Label>(), text.clone());
                    });
                }
                Slot::Run(_) | Slot::Amount(_) | Slot::Tip | Slot::Explain | Slot::Row(_) => {}
            }
        }
        *binding = now.bound();
    }
    true
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use ifpdf_view_commands::log_rows::EVERY;
    use ifpdf_view_commands::{
        AbsentRow, Action, Availability, Display, GuestMaker, Invocation, MethodKind, Origin,
        Platform, Refused, Registrar, SettingsTab, Text, Unavailable, ViewExtension, ViewWithout,
        WindowId, WindowRequest,
    };
    use ifpdf_view_extension as wire;
    use masonry::accesskit::Role;
    use masonry::core::keyboard::{Code, Key, KeyState, NamedKey};
    use masonry::core::{
        KeyboardEvent, Modifiers, PointerButton, TextEvent, Widget, WidgetId, WidgetMut, WidgetRef,
        WindowEvent,
    };
    use masonry::dpi::PhysicalSize;
    use masonry::kurbo::{Point, Rect, Vec2};
    use masonry::widgets::{Checkbox, Label};
    use masonry_testing::{TestHarness, TestHarnessParams, assert_render_snapshot};
    use serde_json::json;

    use super::{
        DISPLAY_CALIBRATE, SCROLL, SIZE, SettingsRoot, State, TABS, WINDOW, act, closing, fronted,
        into_view, refresh, repaint, root, set_display, size, wake,
    };
    use crate::content::{self, Bound};
    use crate::frame::tests::{Dye, kept_methods};
    use crate::shell::Shell;
    use crate::shortcuts_page::Page;
    use crate::testing::{SettingsBench, default_property_set, options, reader};
    use crate::view::tests::{File, Stub};
    use crate::widgets::amount::{Amount, Typed};
    use crate::widgets::choice::Segment;
    use crate::widgets::elided::Elided;
    use crate::widgets::ruler::Ruler;
    use crate::widgets::text_edit::TextBox;
    use ifpdf_ui::pair::GAP;
    use ifpdf_ui::tree::IconMark;

    /// A shell with one empty window (English, the defaults, no disk store) and the Settings
    /// window at its first size, made at `made`, refreshed once; the harness has no display.
    struct Bench {
        harness: TestHarness<SettingsRoot>,
        shell: Shell,
        window: WindowId,
        state: State,
        made: Instant,
    }

    fn bench() -> Bench {
        bench_on(None)
    }

    /// [`bench`] with the Settings window on `display`.
    fn bench_on(display: Option<Display>) -> Bench {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        bench_of(registrar, display)
    }

    /// The bench over `registrar`, the Settings window on `display`.
    fn bench_of(registrar: Registrar, display: Option<Display>) -> Bench {
        bench_at(registrar, display, 1.0)
    }

    /// [`bench_of`] at `scale` device pixels a pixel.
    fn bench_at(registrar: Registrar, display: Option<Display>, scale: f64) -> Bench {
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        // What the Memory tab offers, and so its picture, follows the machine.
        shell.set_machine_memory(128 << 30);
        let window = shell.open_window();
        let made = Instant::now();
        let (root, mut state) = root(made);
        set_display(&mut state, display);
        let mut params = TestHarnessParams::default();
        let (wide, high) = size(shell.session());
        params.window_size = (wide as u32, high as u32).into();
        params.scale_factor = scale;
        params.background_color = WINDOW;
        params.max_screenshot_size = 256 * TestHarnessParams::KIBIBYTE;
        let harness = TestHarness::create_with(default_property_set(), root, params);
        let mut bench = Bench {
            harness,
            shell,
            window,
            state,
            made,
        };
        round(&mut bench);
        bench
    }

    /// [`bench`] with Custom Ink Opacity switched off: the library of printing methods is read.
    fn read_methods_bench() -> Bench {
        let mut bench = bench();
        let off = json!({ "id": "view.opacity", "on": false });
        bench.shell.run(bench.window, run("app.extension", off));
        round(&mut bench);
        bench
    }

    /// [`bench`] with an extension that opens the library of printing methods, in the place of
    /// View's own.
    fn methods_bench() -> Bench {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewWithout(&["view.opacity"]))
            .expect("View's extension registers");
        (registrar.guest_module(Dye::made().0)).expect("the dye");
        bench_of(registrar, None)
    }

    /// The driver's round for the window: each widget's action mapped (a tab shown, an
    /// invocation run), then the window refreshed; the invocations run.
    fn round(bench: &mut Bench) -> Vec<Invocation> {
        let mut ran = Vec::new();
        while let Some((action, widget)) = bench.harness.pop_action_erased() {
            let input = act(&mut bench.harness, &mut bench.state, widget, action);
            into_view(bench.harness.render_root(), &mut bench.state);
            if let Some(input) = input {
                if let crate::shell::Input::Run(run) = &input {
                    ran.push(run.clone());
                }
                bench.shell.input(bench.window, input);
            }
        }
        bench.shell.settle();
        super::round(&mut bench.harness, &mut bench.state, &mut bench.shell);
        ran
    }

    /// A click on the widget's center, then the round.
    fn click(bench: &mut Bench, widget: WidgetId) -> Vec<Invocation> {
        let widget = bench.harness.get_widget_with_id(widget);
        let center = (widget.ctx().window_transform())
            .transform_rect_bbox(widget.ctx().border_box())
            .center();
        bench.harness.mouse_move(center);
        let button = Some(PointerButton::Primary);
        bench.harness.mouse_button_press(button);
        bench.harness.mouse_button_release(button);
        round(bench)
    }

    /// The window made `high`, its width kept.
    fn lower(bench: &mut Bench, high: f64) {
        let size = PhysicalSize::new(SIZE.0 as u32, high as u32);
        (bench.harness.render_root()).handle_window_event(WindowEvent::Resize(size));
    }

    /// The tab's widget.
    fn tab(bench: &Bench, tab: SettingsTab) -> WidgetId {
        let row = bench.harness.get_widget(TABS).inner();
        let at = row.offered.iter().position(|other| *other == tab);
        row.tabs[at.expect("a tab")].id()
    }

    /// The option shown as `text`, found in the widget tree (not by the window's bindings).
    fn option(bench: &Bench, text: &str) -> WidgetId {
        fn find(widget: WidgetRef<'_, dyn Widget>, text: &str) -> Option<WidgetId> {
            if widget.downcast::<Segment>().is_some()
                && (widget.children().into_iter()).any(|label| {
                    label
                        .downcast::<Elided>()
                        .is_some_and(|l| &**l.text() == text)
                })
            {
                return Some(widget.id());
            }
            (widget.children().into_iter()).find_map(|child| find(child, text))
        }
        let root = bench.harness.root_widget();
        find(root.as_dyn(), text).unwrap_or_else(|| panic!("an option {text}"))
    }

    /// The choice the option shown as `text` is of: one stop of Tab.
    fn choice_of(bench: &Bench, text: &str) -> WidgetId {
        let option = option(bench, text);
        let mut choices = bench.state.bound.iter().filter(|(id, bound)| {
            let choice = || bench.harness.get_widget_with_id(*id);
            *bound == Bound::Choice && choice().children().iter().any(|one| one.id() == option)
        });
        choices.next().expect("its choice").0
    }

    fn run(id: &str, settings: serde_json::Value) -> Invocation {
        Invocation {
            id: id.to_string(),
            settings,
        }
    }

    /// the form in English at the defaults; the tab row,
    /// the labels and the chosen option in Russian after a click on Русский, the texts built
    /// right after `app.language` with no driver round between; a click maps to its invocation
    /// also after a rebuild; an arrow to an option not chosen runs it and its change of
    /// value keeps the focus.
    ///
    #[test]
    fn the_settings_window() {
        let mut bench = bench();
        let widget = tab(&bench, SettingsTab::Memory);
        click(&mut bench, widget);
        assert_render_snapshot!(bench.harness, "settings_4_memory");
        // The language is the first row of View, where the id its tab had still leads.
        let widget = tab(&bench, SettingsTab::View);
        click(&mut bench, widget);
        let place = |bench: &Bench| bench.harness.get_widget(SCROLL).inner().offset();
        // View fits the window; a lower one scrolls it.
        lower(&mut bench, 400.0);
        bench.harness.mouse_move((360.0, 300.0));
        bench.harness.mouse_wheel(Vec2::new(0.0, -10_000.0));
        assert!(place(&bench) > 0.0, "the form is scrolled");
        let asks = run("app.settings", json!({ "tab": "language" }));
        bench.shell.run(bench.window, asks);
        round(&mut bench);
        assert_eq!((bench.state.tab, place(&bench)), (SettingsTab::View, 0.0));
        lower(&mut bench, SIZE.1);
        let russian = run("app.language", json!({ "language": "ru" }));
        let widget = option(&bench, "Русский");
        let ran = click(&mut bench, widget);
        assert_eq!(ran, [russian], "a click on Русский runs its invocation");
        assert_eq!(bench.state.tab, SettingsTab::View, "the tab stays");
        let focused = Some(choice_of(&bench, "Русский"));
        assert_eq!(bench.harness.focused_widget_id(), focused, "and the focus");
        let titled = |bench: &Bench, at: SettingsTab| {
            let widget = bench.harness.get_widget_with_id(tab(bench, at));
            let widget = widget.downcast::<super::Tab>().expect("a tab");
            widget.inner().text.clone()
        };
        assert_eq!(
            titled(&bench, SettingsTab::View),
            "Вид",
            "the tab row in the language just chosen"
        );
        assert_render_snapshot!(bench.harness, "settings_3_language");

        let english = run("app.language", json!({ "language": "en" }));
        let widget = option(&bench, "English");
        let ran = click(&mut bench, widget);
        assert_eq!(
            ran,
            [english],
            "after the rebuild a click maps to its invocation"
        );
        assert_eq!(titled(&bench, SettingsTab::View), "View");

        let piece = run("app.piece", json!({ "size": "256" }));
        let choice = choice_of(&bench, "256");
        assert!(bench.harness.render_root().focus_on(Some(choice)));
        let ran = press(
            &mut bench,
            Key::Named(NamedKey::ArrowRight),
            Code::ArrowRight,
        );
        assert_eq!(ran, [piece], "an arrow to the option runs it");
        assert_eq!(
            bench.harness.focused_widget_id(),
            Some(choice),
            "the choice set in place keeps the focus"
        );
    }

    /// The Memory tab's three choices from lists, in their order.
    fn picks(bench: &Bench) -> [WidgetId; 3] {
        let picks: Vec<WidgetId> = (bench.state.bound.iter())
            .filter(|(_, bound)| *bound == Bound::Pick)
            .map(|(widget, _)| *widget)
            .collect();
        picks
            .try_into()
            .expect("Memory Cache, Disk Cache and its location")
    }

    /// What a choice from a list says to a screen reader: its value, and whether it is expanded.
    fn says(bench: &mut Bench, pick: WidgetId) -> (String, bool) {
        use masonry::accesskit::{NodeId, TreeId};
        bench.harness.redraw();
        let tree = bench.harness.access_tree();
        let node = (tree.state()).node_by_tree_local_id(NodeId::from(pick), TreeId::ROOT);
        let node = node.expect("an accessibility node");
        let expanded = node.data().is_expanded().expect("a state");
        (node.value().expect("a value"), expanded)
    }

    /// A key pressed and let go, then the driver's round.
    fn press(bench: &mut Bench, key: Key, code: Code) -> Vec<Invocation> {
        for state in [KeyState::Down, KeyState::Up] {
            bench
                .harness
                .process_text_event(TextEvent::Keyboard(KeyboardEvent {
                    state,
                    key: key.clone(),
                    code,
                    ..KeyboardEvent::default()
                }));
        }
        round(bench)
    }

    /// Memory Cache and Disk Cache by the keys alone: Tab comes to the one and the other,
    /// Space, Enter and Down open the list, the arrows and Enter pick, Escape closes. A screen
    /// reader hears the choice, and with the list open that it is and each row marked; the focus
    /// stays through every size and Unlimited.
    #[test]
    fn the_cache_lists_by_the_keys() {
        let named = |key: NamedKey| Key::Named(key);
        let space = || (Key::Character(" ".into()), Code::Space);
        let enter = || (named(NamedKey::Enter), Code::Enter);
        let down = || (named(NamedKey::ArrowDown), Code::ArrowDown);
        let mut bench = bench();
        let widget = tab(&bench, SettingsTab::Memory);
        click(&mut bench, widget);
        let [memory, disk, _] = picks(&bench);
        assert!(bench.harness.render_root().focus_on(Some(memory)));
        let unlimited = || "Unlimited".to_string();
        assert_eq!(says(&mut bench, memory), (unlimited(), false));
        let mut chosen = unlimited();
        for (open, up, mib) in [
            (space(), &["16 GB"][..], 16384),
            (enter(), &["8 GB", "4 GB"], 4096),
            (down(), &["2 GB"], 2048),
            (space(), &["1 GB", "512 MB", "Unlimited"], 0),
        ] {
            assert_eq!(press(&mut bench, open.0, open.1), []);
            assert_eq!(says(&mut bench, memory), (chosen.clone(), true));
            for row in up {
                press(&mut bench, named(NamedKey::ArrowUp), Code::ArrowUp);
                // The choice says the option in effect, its open list the marked row.
                assert_eq!(says(&mut bench, memory), (chosen.clone(), true));
                let marked = (Role::ListBoxOption, row.to_string());
                assert_eq!(reader(&mut bench.harness), marked);
                let rows = options(&mut bench.harness).into_iter();
                let (told, others): (Vec<_>, Vec<_>) =
                    rows.partition(|(_, _, on)| *on == Some(true));
                let told: Vec<String> = told.into_iter().map(|(_, name, _)| name).collect();
                assert_eq!(told, [chosen.clone()], "the chosen one alone");
                // on macOS a reader selects what can be selected wherever it comes, which is
                // a press: an arrow is to pick nothing.
                let meant = (!cfg!(target_os = "macos")).then_some(false);
                assert!(others.iter().all(|(_, _, on)| *on == meant), "{others:?}");
            }
            chosen = up[up.len() - 1].to_string();
            let ran = press(&mut bench, enter().0, enter().1);
            assert_eq!(ran, [run("app.cache.memory", json!({ "mib": mib }))]);
            assert_eq!(says(&mut bench, memory), (chosen.clone(), false));
            assert_eq!(bench.harness.focused_widget_id(), Some(memory));
        }
        press(&mut bench, space().0, space().1);
        press(&mut bench, named(NamedKey::ArrowUp), Code::ArrowUp);
        press(&mut bench, named(NamedKey::Escape), Code::Escape);
        assert_eq!(says(&mut bench, memory), (unlimited(), false));
        assert_eq!(bench.harness.focused_widget_id(), Some(memory));
        tab_key(&mut bench);
        assert_eq!(bench.harness.focused_widget_id(), Some(disk));
        press(&mut bench, down().0, down().1);
        press(&mut bench, down().0, down().1);
        let ran = press(&mut bench, enter().0, enter().1);
        assert_eq!(ran, [run("app.cache.disk", json!({ "gib": 16 }))]);
        assert_eq!(says(&mut bench, disk), ("16 GB".to_string(), false));
    }

    /// in the Memory tab the row's label stands on one line with its checkbox's text;
    /// the disk's checkbox stands below it, under the same label.
    /// Defect: the label 3 lower, as it stands beside a control of 26.
    #[test]
    fn a_checkbox_and_its_label_on_one_line() {
        /// Every label, each with whether a checkbox holds it, its text and its baseline.
        fn lines(
            widget: WidgetRef<'_, dyn Widget>,
            held: bool,
            all: &mut Vec<(bool, String, f64)>,
        ) {
            if let Some(label) = widget.downcast::<Label>() {
                let base = Point::new(0.0, label.ctx().first_baseline());
                let at = label.ctx().window_transform() * base;
                all.push((held, label.text().to_string(), at.y));
            }
            let held = widget.downcast::<Checkbox>().is_some();
            for child in widget.children() {
                lines(child, held, all);
            }
        }
        let mut bench = bench();
        let widget = tab(&bench, SettingsTab::Memory);
        click(&mut bench, widget);
        let mut all = Vec::new();
        lines(bench.harness.root_widget().as_dyn(), false, &mut all);
        let label = all.iter().find(|(_, text, _)| text == "On Close:");
        let (_, _, label) = label.expect("the row's label");
        let checks: Vec<_> = all.iter().filter(|(held, ..)| *held).collect();
        let [(_, _, memory), (_, _, disk)] = checks[..] else {
            panic!("the tab's two checkboxes: {checks:?}");
        };
        assert!((label - memory).abs() <= 0.5, "{label} and {memory}");
        assert!(disk > memory, "{disk} below {memory}");
    }

    /// the Memory tab in Russian, the longest: both checkboxes stand whole in the window.
    #[test]
    fn the_memory_tab_fits_in_russian() {
        let mut bench = bench();
        let widget = tab(&bench, SettingsTab::Memory);
        click(&mut bench, widget);
        let russian = run("app.language", json!({ "language": "ru" }));
        bench.shell.run(bench.window, russian);
        round(&mut bench);
        assert_render_snapshot!(bench.harness, "settings_4_memory_russian");
    }

    /// the Tools tab in Russian, the longest: its labels and its rows stand whole in the window.
    #[test]
    fn the_tools_tab_fits_in_russian() {
        let mut bench = tools_bench();
        let russian = run("app.language", json!({ "language": "ru" }));
        bench.shell.run(bench.window, russian);
        round(&mut bench);
        assert_render_snapshot!(bench.harness, "settings_25_tools_russian");
    }

    /// the Color tab, where the display's profile is chosen and where the system applies it:
    /// no word stands out of the buttons' column.
    #[test]
    fn the_color_tab_fits_in_both_languages() {
        let shown = |platform: Platform, language: &str| {
            let mut bench = bench();
            bench.shell.session_mut().set_platform(platform);
            let speaks = run("app.language", json!({ "language": language }));
            bench.shell.run(bench.window, speaks);
            round(&mut bench);
            let widget = tab(&bench, SettingsTab::Color);
            click(&mut bench, widget);
            bench
        };
        let mut bench = shown(Platform::Windows, "en");
        assert_render_snapshot!(bench.harness, "settings_22_color");
        let mut bench = shown(Platform::MacOs, "ru");
        assert_render_snapshot!(bench.harness, "settings_22_color_russian");
    }

    /// [`Own`] with rows on the Color tab: a choice of three with a note, a list, a button under it.
    struct Colored(Own);

    impl wire::Guest for Colored {
        fn declare(&self) -> wire::Declaration {
            let mut declaration = self.0.declare();
            declaration.commands = vec![wire::CommandDecl {
                id: "sample.paper".to_string(),
                settings: json!({ "type": "object" }),
                output: json!({ "type": "object" }),
                ..Default::default()
            }];
            declaration.texts[0].ftl += "command-sample-paper = Paper\nsample-paper = Paper:\n";
            declaration.texts.push(wire::TextTable {
                language: "ru".to_string(),
                ftl: "sample-paper = Бумага:\nsample-paper-about = Цвет бумаги под точками.\n\
                      sample-white = Белая\nsample-cream = Кремовая\nsample-gray = Серая\n\
                      sample-size = Размер точек:\nsample-small = Мелкие\nsample-large = Крупные\n\
                      sample-back = Вернуть белую бумагу\n"
                    .to_string(),
            });
            declaration.settings_tabs = vec![wire::SettingsTabDecl {
                id: "sample.colors".to_string(),
                title: "sample-name".to_string(),
                place: wire::SettingsPlace::Color,
            }];
            declaration
        }

        fn handle(
            &mut self,
            _: &mut dyn wire::Reach,
            request: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            let wire::Request::SettingsTab { .. } = request else {
                return Ok(wire::Response::Done);
            };
            let text = |id: &str| wire::Text::Key(format!("sample-{id}"));
            let run = |to: &str| wire::Invocation {
                id: "sample.paper".to_string(),
                settings: json!({ "to": to }),
            };
            let row = |label, control, note: Option<&str>| wire::Content::Setting {
                label,
                control: Box::new(control),
                note: note.map(text),
            };
            let option = |id: &str| wire::PickOption {
                name: text(id),
                note: wire::Text::Plain(String::new()),
                enabled: true,
                run: run(id),
            };
            let rows = vec![
                row(
                    text("paper"),
                    wire::Content::Choice {
                        label: text("paper"),
                        options: (["white", "cream", "gray"].map(|id| (text(id), run(id)))).into(),
                        chosen: Some(1),
                    },
                    Some("paper-about"),
                ),
                row(
                    text("size"),
                    wire::Content::Pick {
                        label: text("size"),
                        options: vec![option("small"), option("large")],
                        chosen: 0,
                    },
                    None,
                ),
                row(
                    wire::Text::Plain(String::new()),
                    wire::Content::Button {
                        label: text("back"),
                        run: run("white"),
                        enabled: true,
                        tip: None,
                    },
                    None,
                ),
            ];
            Ok(wire::Response::Content(Some(wire::Content::List(rows))))
        }
    }

    /// the rows of an extension stand on the Color tab as View's own; the button of
    /// them in the extension's row opens the tab and gives the focus to its button in the row of tabs.
    #[test]
    fn an_extensions_rows_stand_as_views_own() {
        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        registrar
            .guest_module(Arc::new(|| Box::new(Colored(Own("sample", "Sample Dots")))))
            .expect("the module's registers");
        let mut bench = bench_of(registrar, None);
        bench.shell.session_mut().set_platform(Platform::Windows);
        let russian = run("app.language", json!({ "language": "ru" }));
        bench.shell.run(bench.window, russian);
        (bench.shell).run(bench.window, run("app.extensions", json!({})));
        round(&mut bench);
        let opens = page_button(&bench, "sample.colors").expect("its button");
        bench.state.focused = Some(opens);
        into_view(bench.harness.render_root(), &mut bench.state);
        click(&mut bench, opens);
        assert_eq!(bench.state.tab, SettingsTab::Color);
        let color = tab(&bench, SettingsTab::Color);
        assert_eq!(bench.harness.focused_widget_id(), Some(color));
        assert_render_snapshot!(bench.harness, "settings_24_color_rows");
    }

    /// the open list of Memory Cache; a click on a row runs it and closes the list.
    #[test]
    fn the_cache_list_by_the_pointer() {
        let mut bench = bench();
        let widget = tab(&bench, SettingsTab::Memory);
        click(&mut bench, widget);
        let [memory, _, _] = picks(&bench);
        assert_eq!(click(&mut bench, memory), []);
        assert_render_snapshot!(bench.harness, "settings_8_memory_open");
        let field = placed(&bench, memory);
        bench.harness.mouse_move((field.x0 + 40.0, field.y1 + 16.0));
        let button = Some(PointerButton::Primary);
        bench.harness.mouse_button_press(button);
        bench.harness.mouse_button_release(button);
        let ran = round(&mut bench);
        assert_eq!(ran, [run("app.cache.memory", json!({ "mib": 512 }))]);
        assert_eq!(says(&mut bench, memory), ("512 MB".to_string(), false));
        assert_eq!(bench.harness.focused_widget_id(), Some(memory));
    }

    /// An outside extension as the loader gives one: its name, version, author, what it does
    /// and a tool with an icon; it answers nothing.
    struct Dots;

    impl wire::Guest for Dots {
        fn declare(&self) -> wire::Declaration {
            let text = |text: &str| text.to_string();
            wire::Declaration {
                about: wire::About {
                    id: text("sample"),
                    version: text("0.1.0"),
                    author: text("Example Author"),
                    name: text("sample-name"),
                    about: text("sample-about"),
                },
                commands: Vec::new(),
                tools: vec![wire::ToolDecl {
                    id: text("sample.dot"),
                    chord: None,
                    icon: wire::Icon(text("M12 7A5 5 0 1 0 12 17A5 5 0 1 0 12 7Z")),
                    toolbar: None,
                    shape: wire::PointerShape::Cross,
                    aim: false,
                    twice: None,
                    ..Default::default()
                }],
                texts: vec![wire::TextTable {
                    language: text("en"),
                    ftl: text(
                        "sample-name = Sample Dots\n\
                         sample-about = Puts a dot where you click.\n\
                         tool-sample-dot = Dot\n",
                    ),
                }],
                ..Default::default()
            }
        }

        fn handle(
            &mut self,
            _: &mut dyn wire::Reach,
            _: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            Ok(wire::Response::Done)
        }
    }

    /// `app.extensions` shows the Extensions tab, in English
    /// its rows apart and inside the window: the built-in extensions, then "Other
    /// extensions" with a ready one, on, and a refused one given directly, its switch disabled.
    #[test]
    fn the_extensions_tab() {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        (registrar.guest(Origin::Outside, Box::new(Dots))).expect("the outside one registers");
        registrar.refused(Refused {
            name: "Old Checker".to_string(),
            version: Some("0.3.0".to_string()),
            author: Some("Someone".to_string()),
            reason: Text::Plain("Made for interface 0.3; View has 0.1.".to_string()),
        });
        let mut bench = bench_of(registrar, None);
        bench
            .shell
            .run(bench.window, run("app.extensions", json!({})));
        round(&mut bench);
        assert_render_snapshot!(bench.harness, "settings_5_extensions");
        // The form scrolls: the built-ins and the other group run under the window's
        // bottom, and the wheel brings the last row whole into view.
        let middle = (super::SIZE.0 / 2.0, super::SIZE.1 / 2.0);
        bench.harness.mouse_move(middle);
        bench.harness.mouse_wheel(Vec2::new(0.0, -10_000.0));
        let body = bench.harness.get_widget(super::BODY);
        let ends = (body.children().last())
            .map(|list| {
                (list.ctx().window_transform()).transform_rect_bbox(list.ctx().border_box())
            })
            .expect("the tab's rows")
            .y1;
        let bottom = super::SIZE.1 - super::BODY_PAD_Y;
        assert!(ends <= bottom, "the rows end at {ends}, over {bottom}");
        // In Russian, longer: no text of the tab may end in "…", its note, its descriptions and the
        // reasons wrap.
        (bench.shell).run(
            bench.window,
            run("app.language", json!({ "language": "ru" })),
        );
        round(&mut bench);
        fn cut(widget: WidgetRef<'_, dyn Widget>) -> usize {
            let own = widget.downcast::<Elided>();
            let own = usize::from(own.is_some_and(|text| text.is_cut()));
            own + (widget.children().into_iter()).map(cut).sum::<usize>()
        }
        let body = bench.harness.get_widget(super::BODY);
        assert_eq!(cut(body.as_dyn()), 0, "texts that would be cut");
        bench.harness.mouse_wheel(Vec2::new(0.0, 10_000.0));
        assert_render_snapshot!(bench.harness, "settings_5_extensions_russian");
    }

    /// The button of the page `id` in the Extensions tab's list.
    fn page_button(bench: &Bench, id: &str) -> Option<WidgetId> {
        let opens = |bound: &Bound| match bound {
            Bound::Run(run) => run.id == "app.settings" && run.settings["tab"] == id,
            _ => false,
        };
        (bench.state.bound.iter()).find_map(|(widget, bound)| opens(bound).then_some(*widget))
    }

    /// the page of the DXF drawings, opened by the button of its row; in Russian,
    /// the longest, the row of tabs and the three backgrounds stand whole within the window's width.
    #[test]
    fn the_background_of_drawings_fits_in_russian() {
        let mut bench = bench();
        (bench.shell).run(bench.window, run("app.extensions", json!({})));
        round(&mut bench);
        let opens = page_button(&bench, "dxf.background").expect("the button of its page");
        bench.state.focused = Some(opens);
        into_view(bench.harness.render_root(), &mut bench.state);
        click(&mut bench, opens);
        assert_render_snapshot!(bench.harness, "settings_12_dxf");
        let russian = run("app.language", json!({ "language": "ru" }));
        bench.shell.run(bench.window, russian);
        round(&mut bench);
        let row = bench.harness.get_widget(TABS).inner();
        let last = (row.tabs.last()).expect("the tabs").id();
        let longest = option(&bench, "Белый, светлые линии темнее");
        for widget in [last, longest] {
            let widget = placed(&bench, widget);
            assert!(widget.x1 <= SIZE.0, "{widget:?}");
        }
        assert_render_snapshot!(bench.harness, "settings_12_dxf_russian");
    }

    /// A module's extension `id` named `name`, with a tool; it answers nothing.
    struct Own(&'static str, &'static str);

    impl wire::Guest for Own {
        fn declare(&self) -> wire::Declaration {
            let Own(id, name) = *self;
            let mut declaration = Dots.declare();
            declaration.about.id = id.to_string();
            declaration.about.name = format!("{id}-name");
            declaration.about.about = format!("{id}-about");
            declaration.tools[0].id = format!("{id}.dot");
            declaration.texts[0].ftl =
                format!("{id}-name = {name}\n{id}-about = Puts a dot where you click.\n");
            declaration
        }

        fn handle(
            &mut self,
            _: &mut dyn wire::Reach,
            _: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            Ok(wire::Response::Done)
        }
    }

    /// [`Own`] with a page of settings, its title given, in the row of tabs or behind its button.
    struct Paged(Own, &'static str, wire::SettingsPlace);

    impl wire::Guest for Paged {
        fn declare(&self) -> wire::Declaration {
            let Paged(own, title, place) = self;
            let id = own.0;
            let mut declaration = own.declare();
            declaration.texts[0].ftl += &format!("{id}-tab = {title}\n");
            declaration.settings_tabs = vec![wire::SettingsTabDecl {
                id: format!("{id}.settings"),
                title: format!("{id}-tab"),
                place: *place,
            }];
            declaration
        }

        fn handle(
            &mut self,
            _: &mut dyn wire::Reach,
            _: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            Ok(wire::Response::Content(None))
        }
    }

    /// Says that the extension "second" cannot be used and that the program lacks a third.
    struct Lacks;

    impl Lacks {
        /// A button that asks for a page of the help.
        fn help(label: &str) -> Action {
            Action {
                label: Text::Plain(label.to_string()),
                run: run("help.show", json!({ "page": "keyboard-shortcuts" })),
            }
        }

        fn why(reason: &str, label: &str) -> Unavailable {
            Unavailable {
                reason: Text::Plain(reason.to_string()),
                more: None,
                action: Some(Action {
                    label: Text::Plain(label.to_string()),
                    run: run("app.settings", json!({})),
                }),
            }
        }
    }

    impl Availability for Lacks {
        fn unavailable(&self, id: &str) -> Option<Unavailable> {
            (id == "second").then(|| Unavailable {
                more: Some(Lacks::help("About Dots")),
                ..Lacks::why("Not ready yet.", "Open Settings")
            })
        }

        fn absent(&self) -> Vec<AbsentRow> {
            vec![AbsentRow {
                id: "third".to_string(),
                name: Text::Plain("Third Dots".to_string()),
                author: "Example Author".to_string(),
                why: Unavailable {
                    more: Some(Lacks::help(
                        "Read in the Help about Third Dots and Everything That It Does for You and Your Work",
                    )),
                    ..Lacks::why(
                        "Not in this program.",
                        "Learn More about the Extension Named Third Dots on Its Page",
                    )
                },
            }]
        }

        fn revision(&self) -> u64 {
            0
        }
    }

    /// behind the built-in extensions a module's own, one of
    /// them that cannot be used, its box empty and dimmed, and one the program
    /// lacks, with no switch: the reason in place of what it does, the button of its action under it.
    /// two with settings, one of them off and its button dimmed; the button makes a row no
    /// higher than one without.
    /// a second button beside the first, under it where the two do not fit, in the window;
    /// Tab goes from the first to it, and a press asks the help for its page.
    #[test]
    fn a_modules_rows_of_the_extensions_tab() {
        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        let extensions = [
            ("first", "First Dots", false),
            ("fourth", "Fourth Dots", true),
            ("fifth", "Fifth Dots", true),
            ("second", "Second Dots", true),
        ];
        for (id, name, has_page) in extensions {
            let make: GuestMaker = match has_page {
                true => Arc::new(move || {
                    Box::new(Paged(Own(id, name), "Dots", wire::SettingsPlace::Page))
                }),
                false => Arc::new(move || Box::new(Own(id, name))),
            };
            registrar
                .guest_module(make)
                .expect("the module's registers");
        }
        (registrar.availability(Arc::new(Lacks))).expect("one a program");
        let mut bench = bench_of(registrar, None);
        let off = json!({ "id": "fifth", "on": false });
        (bench.shell).run(bench.window, run("app.extension", off));
        (bench.shell).run(bench.window, run("app.extensions", json!({})));
        round(&mut bench);
        let middle = (super::SIZE.0 / 2.0, super::SIZE.1 / 2.0);
        bench.harness.mouse_move(middle);
        bench.harness.mouse_wheel(Vec2::new(0.0, -10_000.0));
        let dimmed = |id: &str| {
            let button = page_button(&bench, &format!("{id}.settings"))?;
            let button = bench.harness.get_widget_with_id(button);
            Some(button.ctx().is_disabled())
        };
        let ids = ["first", "fourth", "fifth", "second"];
        assert_eq!(ids.map(dimmed), [None, Some(false), Some(true), None]);
        let tops = ["First Dots", "Fourth Dots", "Fifth Dots", "Second Dots"]
            .map(|name| placed(&bench, switch(&bench, name)).center().y);
        let [first, fourth, fifth] = [0, 1, 2].map(|at| tops[at + 1] - tops[at]);
        assert!((first - fourth).abs() < 0.5 && (fourth - fifth).abs() < 0.5);
        assert_render_snapshot!(bench.harness, "settings_5_extensions_module");

        let [open, about, learn, read] = [
            "Open Settings",
            "About Dots",
            "Learn More about the Extension Named Third Dots on Its Page",
            "Read in the Help about Third Dots and Everything That It Does for You and Your Work",
        ]
        .map(|label| button_of(&bench, label));
        let [a, b, c, d] = [open, about, learn, read].map(|button| placed(&bench, button));
        assert!((a.y0 - b.y0).abs() < 0.5, "{a:?} {b:?}");
        assert!((b.x0 - a.x1 - GAP).abs() < 0.5, "{a:?} {b:?}");
        assert!(d.y0 >= c.y1 && (d.x0 - c.x0).abs() < 0.5, "{c:?} {d:?}");
        let wide = size(bench.shell.session()).0;
        assert!([a, b, c, d].iter().all(|at| at.x1 <= wide), "{wide}");
        assert!(bench.harness.render_root().focus_on(Some(open)));
        press(&mut bench, Key::Named(NamedKey::Tab), Code::Tab);
        assert_eq!(bench.harness.focused_widget_id(), Some(about));
        let _ = bench.shell.take_requests();
        let asked = run("help.show", json!({ "page": "keyboard-shortcuts" }));
        assert_eq!(click(&mut bench, about), [asked]);
        let help = WindowRequest::Help {
            window: Some(bench.window),
            page: Some("keyboard-shortcuts".to_string()),
        };
        assert_eq!(bench.shell.take_requests(), [help]);
    }

    /// An extension with a page of settings behind its button for each title.
    struct Titled(Own, &'static [&'static str]);

    impl wire::Guest for Titled {
        fn declare(&self) -> wire::Declaration {
            let Titled(own, titles) = self;
            let mut declaration = own.declare();
            for (at, title) in titles.iter().enumerate() {
                let id = own.0;
                declaration.texts[0].ftl += &format!("{id}-tab-{at} = {title}\n");
                declaration.settings_tabs.push(wire::SettingsTabDecl {
                    id: format!("{id}.settings{at}"),
                    title: format!("{id}-tab-{at}"),
                    place: wire::SettingsPlace::Page,
                });
            }
            declaration
        }

        fn handle(
            &mut self,
            _: &mut dyn wire::Reach,
            _: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            Ok(wire::Response::Content(None))
        }
    }

    /// a name that does not fit beside its button has it on the next line, a longer one
    /// wraps, and so do two buttons that do not fit beside each other; a short name stands beside its
    /// button at the right edge. Defects: a name cut with nothing that tells the rest; a second button
    /// past the edge.
    #[test]
    fn long_names_of_extensions_are_read_whole() {
        const FITS: &str = "Dots with a Rather Long Name That Fits the Line but Not Beside Its Button, Which Stands at the Right Edge of It All";
        const LONGER: &str = "Dots with a Name That Is Longer than a Whole Line of the Extensions \
                              Tab and So Goes On in the Next One, However Wide the Window Is";
        const PAGE: &str = "The Settings of These Dots";
        const TWO: [&str; 2] = [
            "The First Page of Settings with a Title of Nearly a Whole Line of the Tab",
            "The Second Page of Settings with a Title of Nearly a Whole Line of the Tab",
        ];
        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        let extensions: [(_, _, &'static [&'static str]); 4] = [
            ("fits", FITS, &[PAGE]),
            ("longer", LONGER, &[PAGE]),
            ("two", "Two Pages", &TWO),
            ("short", "Short Dots", &[PAGE]),
        ];
        for (id, name, titles) in extensions {
            let make: GuestMaker = Arc::new(move || Box::new(Titled(Own(id, name), titles)));
            (registrar.guest_module(make)).expect("the module's registers");
        }
        let mut bench = bench_of(registrar, None);
        (bench.shell).run(bench.window, run("app.extensions", json!({})));
        round(&mut bench);

        fn within(widget: WidgetRef<'_, dyn Widget>, out: &mut Vec<(String, WidgetId)>) {
            if let Some(label) = widget.downcast::<Label>() {
                out.push((label.text().to_string(), widget.id()));
            }
            for child in widget.children() {
                within(child, out);
            }
        }
        // The row of a switch: its box, the place of its name (the author after it), its buttons'.
        let row = |name: &str, id: &str, pages: usize| {
            let row = (bench.state.bound.iter())
                .filter(|(_, bound)| matches!(bound, Bound::Row { .. }))
                .map(|(row, _)| *row)
                .find(|row| {
                    let mut said = Vec::new();
                    within(bench.harness.get_widget_with_id(*row), &mut said);
                    said.iter().any(|(text, _)| text.starts_with(name))
                })
                .expect("the extension's row");
            let mut said = Vec::new();
            within(bench.harness.get_widget_with_id(row), &mut said);
            let (_, words) =
                (said.iter().find(|(text, _)| text.starts_with(name))).expect("its name");
            let buttons: Vec<_> = (0..pages)
                .map(|at| page_button(&bench, &format!("{id}.settings{at}")).expect("its button"))
                .map(|button| placed(&bench, button))
                .collect();
            let (row, words) = (placed(&bench, row), placed(&bench, *words));
            for (at, place) in [&words].into_iter().chain(&buttons).enumerate() {
                assert!(
                    place.x1 <= row.x1 + 0.01,
                    "{name}, {at}: {place:?} in {row:?}"
                );
                assert!(
                    place.y1 <= row.y1 + 0.01,
                    "{name}, {at}: {place:?} in {row:?}"
                );
            }
            for (at, button) in buttons.iter().enumerate() {
                let over = [&words].into_iter().chain(&buttons[..at]);
                for one in over {
                    let meet = one.intersect(*button);
                    assert!(meet.area() <= 0.0, "{name}: {one:?} and {button:?}");
                }
            }
            (row, words, buttons)
        };
        let (_, one, _) = row("Short Dots", "short", 1);
        let (fits, words, buttons) = row(FITS, "fits", 1);
        assert_eq!(words.height(), one.height(), "one line");
        assert!(buttons[0].y0 >= words.y1, "{buttons:?} under {words:?}");
        let (longer, words, buttons) = row(LONGER, "longer", 1);
        assert!(words.height() > 1.5 * one.height(), "{words:?}: more lines");
        assert!(buttons[0].y0 >= words.y1, "{buttons:?} under {words:?}");
        let (two, _, buttons) = row("Two Pages", "two", 2);
        assert!(buttons[1].y0 >= buttons[0].y1, "{buttons:?}");
        let (short, words, buttons) = row("Short Dots", "short", 1);
        assert_eq!(buttons[0].center().y, short.center().y);
        assert!((words.center().y - short.center().y).abs() <= 1.0);
        assert_eq!(buttons[0].x1, short.x1, "at the right edge");
        for pair in [fits, longer, two, short].windows(2) {
            assert!(pair[1].y0 >= pair[0].y1, "{pair:?}");
        }
    }

    /// The text button that says `label`.
    fn button_of(bench: &Bench, label: &str) -> WidgetId {
        fn find(widget: WidgetRef<'_, dyn Widget>, text: &str) -> Option<WidgetId> {
            let says = |child: WidgetRef<'_, dyn Widget>| {
                (child.downcast::<Elided>()).is_some_and(|label| &**label.text() == text)
            };
            if widget.downcast::<masonry::widgets::Button>().is_some()
                && widget.children().into_iter().any(says)
            {
                return Some(widget.id());
            }
            (widget.children().into_iter()).find_map(|child| find(child, text))
        }
        let root = bench.harness.root_widget();
        find(root.as_dyn(), label).unwrap_or_else(|| panic!("a button {label}"))
    }

    /// The switch of the extension named `name` on the Extensions tab.
    fn switch(bench: &Bench, name: &str) -> WidgetId {
        fn find(widget: WidgetRef<'_, dyn Widget>, name: &str) -> Option<WidgetId> {
            let named = |label: WidgetRef<'_, dyn Widget>| {
                (label.downcast::<Label>()).is_some_and(|label| label.text().starts_with(name))
            };
            if widget.downcast::<masonry::widgets::Checkbox>().is_some()
                && widget.children().into_iter().any(named)
            {
                return Some(widget.id());
            }
            (widget.children().into_iter()).find_map(|child| find(child, name))
        }
        let root = bench.harness.root_widget();
        (root.children().into_iter())
            .find_map(|child| find(child, name))
            .expect("the extension's switch")
    }

    /// in the program a press and its release are two events, each with a round of its
    /// own, by the mouse and by Space. The tab built its rows anew at every round, so the release
    /// met a widget that never saw the press and no extension could be switched.
    #[test]
    fn an_extension_switches_by_a_press_and_a_release_in_two_rounds() {
        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        let mut bench = bench_of(registrar, None);
        (bench.shell).run(bench.window, run("app.extensions", json!({})));
        round(&mut bench);
        let on = |bench: &Bench| bench.shell.session().offers("view.barcodes");
        assert!(on(&bench), "on at first");

        for wanted in [false, true] {
            let at = bench.harness.get_widget_with_id(switch(&bench, "Barcodes"));
            let center = (at.ctx().window_transform())
                .transform_rect_bbox(at.ctx().border_box())
                .center();
            bench.harness.mouse_move(center);
            round(&mut bench);
            let button = Some(PointerButton::Primary);
            bench.harness.mouse_button_press(button);
            round(&mut bench);
            bench.harness.mouse_button_release(button);
            round(&mut bench);
            assert_eq!(on(&bench), wanted, "by the mouse");
        }
        for wanted in [false, true] {
            let at = switch(&bench, "Barcodes");
            assert!(bench.harness.render_root().focus_on(Some(at)));
            for state in [KeyState::Down, KeyState::Up] {
                bench
                    .harness
                    .process_text_event(TextEvent::Keyboard(KeyboardEvent {
                        state,
                        key: Key::Character(" ".into()),
                        code: Code::Space,
                        ..KeyboardEvent::default()
                    }));
                round(&mut bench);
            }
            assert_eq!(on(&bench), wanted, "by Space");
        }
    }

    /// a round that changes nothing builds no widget anew, on any tab.
    #[test]
    fn a_round_with_no_change_keeps_every_tab_s_widgets() {
        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        let mut bench = bench_of(registrar, None);
        for shown in SettingsTab::ALL {
            let at = tab(&bench, shown);
            click(&mut bench, at);
            let ids = |bench: &Bench| -> Vec<WidgetId> {
                let page = bench.state.page.iter().flat_map(Page::widgets);
                let bound = bench.state.bound.iter().map(|(id, _)| *id);
                let toolbar = bench.state.toolbar.iter().flat_map(|page| {
                    let (rows, buttons) = page.widgets(&bench.harness);
                    rows.into_iter().flatten().chain(buttons)
                });
                bound.chain(page).chain(toolbar).collect()
            };
            let before = ids(&bench);
            assert!(!before.is_empty(), "{shown:?}: a tab with nothing to press");
            round(&mut bench);
            assert_eq!(ids(&bench), before, "{shown:?}");
        }
    }

    /// a tab left and opened again by the pointer shows what it showed the first time.
    /// Defect: a widget made anew under a tag of the toolkit, which keeps the tag of the one that is
    /// gone and takes no second one: the program ended.
    #[test]
    fn every_tab_opens_again() {
        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        let mut bench = bench_of(registrar, None);
        let mut walk = || {
            SettingsTab::ALL.map(|shown| {
                let at = tab(&bench, shown);
                click(&mut bench, at);
                assert_eq!(bench.state.tab, shown);
                let mut texts = Vec::new();
                labels(bench.harness.get_widget(super::ROOT).as_dyn(), &mut texts);
                texts
            })
        };
        let first = walk();
        assert_eq!(walk(), first);
    }

    /// [`bench`] with the tab Tools shown.
    fn tools_bench() -> Bench {
        let mut bench = bench();
        let widget = tab(&bench, SettingsTab::Tools);
        click(&mut bench, widget);
        bench
    }

    /// [`bench`] while the display "Test" is measured.
    fn ruler_bench() -> Bench {
        let mut bench = bench();
        set_display(&mut bench.state, Some(test_display(96.0)));
        round(&mut bench);
        measure(&mut bench);
        bench
    }

    /// The text area of the Tools tab's Inkspector Resolution field.
    fn resolution(bench: &Bench) -> WidgetId {
        let field = (bench.state.bound.iter())
            .find(|(_, bound)| matches!(bound, Bound::Field { .. }))
            .map(|(widget, _)| *widget)
            .expect("the resolution field");
        let field = bench.harness.get_widget_with_id(field);
        let field = field.downcast::<Typed>().expect("a form's field");
        field.inner().area()
    }

    /// The resolution field focused, its text selected, `text` typed, then `key`.
    fn typed(bench: &mut Bench, text: &str, key: NamedKey, modifiers: Modifiers) {
        let area = resolution(bench);
        typed_in(bench, area, text, key, modifiers);
    }

    /// The text `area` focused, its text selected, `text` typed, the edit left open.
    fn typed_open(bench: &mut Bench, area: WidgetId, text: &str) {
        assert!(bench.harness.render_root().focus_on(Some(area)));
        bench.harness.edit_widget_with_id(area, |mut area| {
            crate::widgets::text_edit::select_all(area.downcast())
        });
        bench.harness.keyboard_type_chars(text);
    }

    /// [`typed_open`], then `key`.
    fn typed_in(
        bench: &mut Bench,
        area: WidgetId,
        text: &str,
        key: NamedKey,
        modifiers: Modifiers,
    ) {
        typed_open(bench, area, text);
        let code = match key {
            NamedKey::Enter => Code::Enter,
            NamedKey::Escape => Code::Escape,
            _ => Code::Tab,
        };
        for state in [KeyState::Down, KeyState::Up] {
            bench
                .harness
                .process_text_event(TextEvent::Keyboard(KeyboardEvent {
                    state,
                    key: Key::Named(key),
                    code,
                    modifiers,
                    ..KeyboardEvent::default()
                }));
        }
    }

    /// The resolution field's shown text.
    fn shown(bench: &Bench) -> String {
        text_in(bench, resolution(bench))
    }

    /// The text of the text area `area`.
    fn text_in(bench: &Bench, area: WidgetId) -> String {
        let area = bench.harness.get_widget_with_id(area);
        let area = area.downcast::<crate::widgets::text_edit::TextEdit>();
        area.expect("a text area").inner().text()
    }

    /// the window that closes runs what Tab runs of the value typed, and shows the
    /// value in effect: the resolution, a form's text; the ruler's length, an amount with its unit.
    /// Letters it does not take; nothing with nothing typed, after Escape, and of a printing method's name, which
    /// Enter alone adds. Defects: a kind of field left out; a half-typed method added.
    #[test]
    fn a_typed_value_is_taken_as_the_window_closes() {
        let closes = |bench: &mut Bench| closing(&mut bench.harness, &bench.state);
        type Field = fn(&Bench) -> WidgetId;
        let length: Field = |bench| measured(bench).expect("the length field");
        for (made, field, text) in [
            (tools_bench as fn() -> Bench, resolution as Field, "600"),
            (ruler_bench, length, "4 in"),
        ] {
            let mut tabbed = made();
            let area = field(&tabbed);
            typed_open(&mut tabbed, area, text);
            tab_key(&mut tabbed);
            let left = round(&mut tabbed);

            let mut bench = made();
            let area = field(&bench);
            let given = text_in(&bench, area);
            assert_eq!(closes(&mut bench), Ok(None), "{text}: nothing typed");
            typed_open(&mut bench, area, text);
            let run = closes(&mut bench).expect("a value");
            assert_eq!(Vec::from_iter(run.map(|ran| ran.run)), left, "{text}");
            assert_eq!(left.len(), 1, "{text}: a value");
            assert_eq!(text_in(&bench, area), given, "{text}: the value in effect");
            typed_open(&mut bench, area, "wide");
            assert!(closes(&mut bench).is_err(), "{text}: letters");
            let escape = NamedKey::Escape;
            typed_in(&mut bench, area, text, escape, Modifiers::empty());
            assert_eq!(closes(&mut bench), Ok(None), "{text}: Escape");
        }

        let mut bench = methods_bench();
        let widget = tab(&bench, SettingsTab::Methods);
        click(&mut bench, widget);
        let field = method_field(&bench);
        typed_open(&mut bench, field, "Other");
        assert_eq!(closes(&mut bench), Ok(None), "a method's name");
    }





    #[test]
    fn a_chord_from_a_field_of_settings() {
        use crate::testing::acme::primary;
        use crate::testing::bench_at;

        let gives = |bench: &Bench, code, text, bound: bool| {
            super::gives_key(&bench.state, &primary(code, text), |_| bound).is_some()
        };
        type Field = fn(&Bench) -> WidgetId;
        let length: Field = |bench| measured(bench).expect("the length field");
        for (made, field) in [
            (tools_bench as fn() -> Bench, resolution as Field),
            (ruler_bench, length),
        ] {
            let mut bench = made();
            assert!(!gives(&bench, Code::KeyW, "w", true), "no field in use");
            let area = field(&bench);
            typed_open(&mut bench, area, "4");
            round(&mut bench);
            assert!(gives(&bench, Code::KeyW, "w", true));
            assert!(!gives(&bench, Code::KeyW, "w", false), "nobody's");
            assert!(!gives(&bench, Code::KeyX, "x", true), "the field's own");
            tab_key(&mut bench);
            round(&mut bench);
            assert!(!gives(&bench, Code::KeyW, "w", true), "it is left");
        }

        let typed = || {
            let mut registrar = Registrar::new();
            registrar.add(&ViewExtension).expect("View registers");
            let mut bench = bench_at("View", registrar, Arc::new(Stub), (900, 600), 1.0, None);
            bench.run("app.settings", json!({ "tab": "tools" }));
            bench.ran();
            let mut settings = bench.settings().expect("it is open");
            let field = settings.find("meter.ppi", &json!({}))[0];
            settings.click(field);
            settings.type_text("5");
            bench
        };
        let mut tabbed = typed();
        tabbed
            .settings()
            .expect("open")
            .key(ifpdf_view_commands::Key::Tab);
        let left = tabbed.ran();
        assert_eq!(left.len(), 1, "a value");
        let mut bench = typed();
        let mut settings = bench.settings().expect("it is open");
        settings.key_event(primary(Code::KeyW, "w"));
        assert_eq!(bench.ran(), left);
        assert!(bench.settings().is_none(), "closed");
    }

    /// a printing method's name typed by half stays in its field at a command by a hot key; Enter
    /// adds it after. Defect: the name taken before the command without the mark of Enter, and lost.
    #[test]
    fn a_method_typed_by_half_outlives_a_command() {
        use crate::testing::acme::primary;
        use crate::testing::bench_at;

        let mut registrar = Registrar::new();
        (registrar.add(&ViewWithout(&["view.opacity"]))).expect("View registers");
        registrar.guest_module(Dye::made().0).expect("the dye");
        let mut bench = bench_at("View", registrar, Arc::new(Stub), (900, 600), 1.0, None);
        bench.run("app.settings", json!({ "tab": "methods" }));
        let mut settings = bench.settings().expect("it is open");
        let field = settings.find("app.method.add", &json!({}))[0];
        settings.click(field);
        settings.type_text("Other");
        bench.ran();
        let mut settings = bench.settings().expect("open");
        settings.key_event(primary(Code::Equal, "="));
        let ran = bench.ran();
        assert!(ran.iter().all(|run| run.id != "app.method.add"), "{ran:?}");
        let mut settings = bench.settings().expect("open");
        settings.key(ifpdf_view_commands::Key::Enter);
        let added = json!({ "name": "Other", "entered": true });
        assert_eq!(bench.ran(), [run("app.method.add", added)]);
    }

    /// 600 typed in the Tools tab's Inkspector Resolution field, then Return,
    /// runs `meter.ppi` with the number 600, and the window's resolution is 600.
    #[test]
    fn a_typed_resolution_sets_the_meter() {
        let mut bench = tools_bench();
        typed(&mut bench, "600", NamedKey::Enter, Modifiers::empty());
        let ran = round(&mut bench);
        assert_eq!(
            ran,
            [run("meter.ppi", json!({ "ppi": 600 }))],
            "the typed resolution runs as a number"
        );
        let arrangement = (bench.shell.session())
            .arrangement(bench.window)
            .expect("the window's arrangement");
        assert_eq!(arrangement.meter_ppi, 600);
    }

    /// Tab takes the typed resolution, the focus where Tab took it and
    /// still there after the round; Escape drops a typed one and shows the value in effect. A half
    /// typed one outlives another value of the field, which comes with the end of the edit.
    #[test]
    fn a_resolution_left_or_escaped() {
        let mut bench = tools_bench();
        typed(&mut bench, "600", NamedKey::Tab, Modifiers::empty());
        let next = bench.harness.focused_widget_id();
        assert!(
            next.is_some_and(|next| next != resolution(&bench)),
            "{next:?}"
        );
        assert_eq!(round(&mut bench), [run("meter.ppi", json!({ "ppi": 600 }))]);
        assert_eq!(bench.harness.focused_widget_id(), next, "the focus stays");
        assert_eq!(shown(&bench), "600");
        typed(&mut bench, "700", NamedKey::Escape, Modifiers::empty());
        assert_eq!(round(&mut bench), [], "Escape");
        assert_eq!(shown(&bench), "600");
        // Past the range: the end of it is in effect, and shown.
        typed(&mut bench, "5000", NamedKey::Enter, Modifiers::empty());
        round(&mut bench);
        let kept = bench.shell.session().arrangement(bench.window);
        let kept = kept
            .expect("the window's arrangement")
            .meter_ppi
            .to_string();
        assert_ne!(kept, "5000");
        assert_eq!(shown(&bench), kept, "past the range");

        let area = resolution(&bench);
        typed_open(&mut bench, area, "700");
        (bench.shell).run(bench.window, run("meter.ppi", json!({ "ppi": 450 })));
        assert_eq!(round(&mut bench), []);
        assert_eq!(shown(&bench), "700", "another value");
        let ran = press(&mut bench, Key::Named(NamedKey::Escape), Code::Escape);
        assert_eq!(ran, []);
        assert_eq!(shown(&bench), "450", "the value in effect");
    }




    #[test]
    fn the_window_repaints_after_its_making_and_a_focus() {
        let mut bench = bench();
        let root = masonry::accesskit::NodeId::from(bench.harness.root_id());
        let painted = |bench: &mut Bench| {
            let (_, update) = bench.harness.redraw();
            update.nodes.iter().any(|(node, _)| *node == root)
        };
        let due = bench.made + EVERY;
        let session = bench.shell.session();
        assert_eq!(wake(&bench.state, session, bench.made), Some(due), "made");
        painted(&mut bench);
        repaint(
            &mut bench.harness,
            &mut bench.state,
            due - Duration::from_millis(1),
        );
        assert!(!painted(&mut bench), "no repaint before it is due");
        repaint(&mut bench.harness, &mut bench.state, due);
        assert!(painted(&mut bench), "the repaint when due");
        assert_eq!(wake(&bench.state, bench.shell.session(), due), None, "once");
        let focused = due + Duration::from_secs(1);
        fronted(&mut bench.state, focused);
        let session = bench.shell.session();
        assert_eq!(
            wake(&bench.state, session, focused),
            Some(focused + EVERY),
            "focused"
        );
        repaint(&mut bench.harness, &mut bench.state, focused + EVERY);
        assert!(painted(&mut bench), "the repaint after the focus");
    }

    /// The display "Test" at `ppi` pixels an inch: 1920 × 1080 over its millimeters.
    fn test_display(ppi: f64) -> Display {
        Display {
            name: "Test".to_string(),
            logical: [1920.0, 1080.0],
            reported: Some([1920.0 * 25.4 / ppi, 1080.0 * 25.4 / ppi]),
            model: None,
        }
    }

    /// Every label's text under `widget`, in the tree's order.
    fn labels(widget: WidgetRef<'_, dyn Widget>, out: &mut Vec<String>) {
        if let Some(label) = widget.downcast::<Label>() {
            out.push(label.text().to_string());
        }
        if let Some(label) = widget.downcast::<Elided>() {
            out.push(label.inner().text().to_string());
        }
        for child in widget.children() {
            labels(child, out);
        }
    }

    /// The label whose text is `text`.
    fn labeled(bench: &Bench, text: &str) -> WidgetId {
        fn find(widget: WidgetRef<'_, dyn Widget>, text: &str) -> Option<WidgetId> {
            let mut own = Vec::new();
            if widget.downcast::<Label>().is_some() || widget.downcast::<Elided>().is_some() {
                labels(widget, &mut own);
            }
            if own.first().is_some_and(|own| own == text) {
                return Some(widget.id());
            }
            (widget.children().into_iter()).find_map(|child| find(child, text))
        }
        let root = bench.harness.root_widget();
        find(root.as_dyn(), text).unwrap_or_else(|| panic!("a label {text}"))
    }

    /// The place of Display Size among the View tab's rows.
    const DISPLAY: usize = 5;

    /// The labels of the form's row `at`.
    fn row_texts(bench: &Bench, at: usize) -> Vec<String> {
        let body = bench.harness.get_widget(super::BODY);
        let mut out = Vec::new();
        labels(body.children()[at], &mut out);
        out
    }

    /// The form's ruler: the centers of its end marks apart, and its caption.
    fn ruler(bench: &Bench) -> Option<(f64, String)> {
        fn find(widget: WidgetRef<'_, dyn Widget>) -> Option<(f64, String)> {
            if let Some(ruler) = widget.downcast::<Ruler>() {
                let [left, right] = ruler.inner().marks();
                let mut caption = Vec::new();
                labels(widget, &mut caption);
                return Some((right - left, caption.concat()));
            }
            widget.children().into_iter().find_map(find)
        }
        find(bench.harness.root_widget().as_dyn())
    }

    /// The text area of the ruler's length field.
    fn measured(bench: &Bench) -> Option<WidgetId> {
        let line = (bench.state.bound.iter())
            .find(|(_, bound)| matches!(bound, Bound::Amount { .. }))
            .map(|(widget, _)| *widget)?;
        let line = bench.harness.get_widget_with_id(line);
        Some(line.downcast::<Amount>().expect("an amount").inner().area())
    }

    /// The button Calibrate… of the row, Done while the display is measured: its widget and its text.
    fn calibrate(bench: &Bench) -> (WidgetId, String) {
        let button = (bench.state.bound.iter())
            .find(|(_, bound)| matches!(bound, Bound::Run(run) if run.id == DISPLAY_CALIBRATE))
            .map(|(widget, _)| *widget)
            .expect("the button");
        let mut text = Vec::new();
        labels(bench.harness.get_widget_with_id(button), &mut text);
        (button, text.concat())
    }

    /// The button pressed: what measures the display shows, or hides.
    fn measure(bench: &mut Bench) {
        let (button, _) = calibrate(bench);
        assert_eq!(click(bench, button), [], "no command runs");
    }

    /// What the control with the focus is bound to.
    fn on_focus(bench: &Bench) -> Option<Bound> {
        let focused = bench.harness.focused_widget_id()?;
        let mut bound = bench.state.bound.iter();
        (bound.find(|(widget, _)| *widget == focused)).map(|(_, bound)| bound.clone())
    }

    /// The Use the System's Size button: its widget and whether it is enabled.
    fn system_size(bench: &Bench) -> (WidgetId, bool) {
        let button = (bench.state.bound.iter())
            .find(|(_, bound)| matches!(bound, Bound::Run(run) if run.id == "app.display.size"))
            .map(|(widget, _)| *widget)
            .expect("the button");
        let enabled = !bench.harness.get_widget_with_id(button).ctx().is_disabled();
        (button, enabled)
    }

    /// A widget's rectangle in the window.
    fn placed(bench: &Bench, widget: WidgetId) -> masonry::kurbo::Rect {
        let widget = bench.harness.get_widget_with_id(widget);
        (widget.ctx().window_transform()).transform_rect_bbox(widget.ctx().border_box())
    }

    /// the Display Size rows of the Settings window's own
    /// display, the ruler's line at its pixels per inch, the length typed and the system's size
    /// again, one half typed while the display changes; the form scrolls to its last row and to a
    /// field taking the focus.
    #[test]
    fn the_display_row() {
        let mut bench = bench_on(Some(test_display(96.0)));
        assert_eq!(
            row_texts(&bench, DISPLAY),
            [
                "Display Size:",
                "Test: 508 × 286 mm, as the system reports",
                "Calibrate…"
            ]
        );
        assert_eq!((ruler(&bench), measured(&bench)), (None, None), "one row");
        assert_render_snapshot!(bench.harness, "settings_1_view");
        measure(&mut bench);
        assert_eq!(calibrate(&bench).1, "Done");
        // 100 mm at 96 pixels an inch.
        let (apart, caption) = ruler(&bench).expect("the ruler");
        assert!((apart - 100.0 * 96.0 / 25.4).abs() < 1e-9, "{apart}");
        assert_eq!(caption, "100 mm");
        assert_render_snapshot!(bench.harness, "settings_13_calibrating");

        assert!(!system_size(&bench).1, "no width kept");
        let area = measured(&bench).expect("the length field");
        typed_in(&mut bench, area, "98", NamedKey::Enter, Modifiers::empty());
        let ran = round(&mut bench);
        let [size] = ran.as_slice() else {
            panic!("one run: {ran:?}")
        };
        assert_eq!(size.id, "app.display.size");
        assert_eq!(size.settings["display"]["name"], "Test");
        assert_eq!(size.settings["drawn"].as_f64(), Some(100.0));
        assert_eq!(size.settings["length"].as_f64(), Some(98.0));
        let row = row_texts(&bench, DISPLAY);
        assert!(row[1].ends_with("mm wide, by your ruler"), "{row:?}");
        assert_eq!((ruler(&bench), measured(&bench)), (None, None), "hidden");
        measure(&mut bench);
        let (button, enabled) = system_size(&bench);
        assert!(enabled, "a width kept");
        let ran = click(&mut bench, button);
        let [size] = ran.as_slice() else {
            panic!("one run: {ran:?}")
        };
        assert_eq!(size.id, "app.display.size");
        assert_eq!(size.settings.get("length"), None, "{size:?}");
        assert!(!system_size(&bench).1, "the width forgotten");

        // A length half typed at the change of the display: the rows stay as they were until Tab
        // takes it, for the display it was measured on; the focus stays where Tab brought it.
        let area = measured(&bench).expect("the length field");
        typed_open(&mut bench, area, "98");
        set_display(&mut bench.state, Some(test_display(200.0)));
        assert_eq!(round(&mut bench), []);
        let (apart, caption) = ruler(&bench).expect("the ruler");
        assert!((apart - 100.0 * 96.0 / 25.4).abs() < 1e-9, "{apart}");
        assert_eq!(caption, "100 mm");
        assert_eq!(text_in(&bench, area), "98");
        tab_key(&mut bench);
        let reached = on_focus(&bench);
        assert!(reached.is_some(), "Tab reached a control");
        let ran = round(&mut bench);
        let [size] = ran.as_slice() else {
            panic!("one run: {ran:?}")
        };
        assert_eq!(size.id, "app.display.size");
        assert_eq!(size.settings["display"], json!(test_display(96.0)));
        assert_eq!(size.settings["length"].as_f64(), Some(98.0));
        assert_eq!(on_focus(&bench), reached, "the focus stays");

        // 100 mm would be 787 at 200 pixels an inch: 50 mm.
        let (apart, caption) = ruler(&bench).expect("the ruler");
        assert!((apart - 50.0 * 200.0 / 25.4).abs() < 1e-9, "{apart}");
        assert_eq!(caption, "50 mm");

        set_display(&mut bench.state, None);
        round(&mut bench);
        assert_eq!(
            row_texts(&bench, DISPLAY),
            [
                "Display Size:",
                "The system names no display for this window."
            ]
        );
        assert_eq!(ruler(&bench), None);
        assert_eq!(measured(&bench), None);

        // The form scrolls in a lower window: the last row under its bottom, reached by the wheel.
        set_display(&mut bench.state, Some(test_display(96.0)));
        round(&mut bench);
        let bottom = 500.0;
        lower(&mut bench, bottom);
        let last = labeled(&bench, "Prepare on Open:");
        let below = placed(&bench, last).y1;
        assert!(below > bottom, "the last row at {below}, in the window");
        let middle = (super::SIZE.0 / 2.0, bottom / 2.0);
        bench.harness.mouse_move(middle);
        // The wheel turned toward the user: the content up.
        bench.harness.mouse_wheel(Vec2::new(0.0, -10_000.0));
        let reached = placed(&bench, last).y1;
        assert!(reached <= bottom, "the last row at {reached}");
        bench.harness.mouse_wheel(Vec2::new(0.0, 10_000.0));
        lower(&mut bench, super::SIZE.1);
        // In Russian, and in a window lower still, Tab into the field of the ruler's length from the
        // form's first control brings it into view.
        bench.shell.run(
            bench.window,
            run("app.language", json!({ "language": "ru" })),
        );
        round(&mut bench);
        assert_eq!(calibrate(&bench).1, "Готово");
        assert_render_snapshot!(bench.harness, "settings_13_calibrating_russian");
        let bottom = 300.0;
        lower(&mut bench, bottom);
        let field = measured(&bench).expect("the length field");
        let under = placed(&bench, field).y1;
        assert!(under > bottom, "the field at {under}, in the window");
        let first = option(&bench, "English");
        assert!(bench.harness.render_root().focus_on(Some(first)));
        let mut tabs = 0;
        while bench.harness.focused_widget_id() != Some(field) {
            assert!(tabs < 40, "Tab reached no field");
            tab_key(&mut bench);
            tabs += 1;
        }
        round(&mut bench);
        let shown = placed(&bench, field);
        assert!(
            shown.y0 >= 0.0 && shown.y1 <= bottom,
            "the field at {shown:?}"
        );
        // Tab in the Memory tab, whose form fits, then the View tab.
        let memory = tab(&bench, SettingsTab::Memory);
        click(&mut bench, memory);
        let first = (bench.state.bound.iter())
            .find_map(|(widget, bound)| matches!(bound, Bound::Pick).then_some(*widget))
            .expect("the Memory tab's first choice");
        assert!(bench.harness.render_root().focus_on(Some(first)));
        tab_key(&mut bench);
        let view = tab(&bench, SettingsTab::View);
        click(&mut bench, view);
        let _ = bench.harness.render();
        let scroll = bench.harness.get_widget(SCROLL);
        let thumb = scroll.inner().thumb().expect("the bar");
        assert!(thumb.y0.is_finite() && thumb.y1.is_finite(), "{thumb:?}");
    }

    /// a page at its end gets shorter by the button under the pointer, and the button
    /// stays there; the page goes to its end as the pointer leaves it.
    #[test]
    fn a_page_shorter_at_its_end_stays_under_the_pointer() {
        let mut bench = bench_on(Some(test_display(96.0)));
        lower(&mut bench, 500.0);
        measure(&mut bench);
        bench.harness.mouse_wheel(Vec2::new(0.0, -10_000.0));
        let offset = |bench: &Bench| bench.harness.get_widget(SCROLL).inner().offset();
        let (end, stood) = (offset(&bench), placed(&bench, calibrate(&bench).0));
        assert!(end > 0.0, "the page is higher than the window");
        measure(&mut bench);
        assert!(measured(&bench).is_none(), "it is shorter");
        let stands = placed(&bench, calibrate(&bench).0);
        assert_eq!((offset(&bench), stands.y0), (end, stood.y0));
        let tab = placed(&bench, tab(&bench, SettingsTab::View));
        bench.harness.mouse_move(tab.center());
        assert!(offset(&bench) < end, "left at {end}");
    }

    /// The widget of type `W` that stands first under the window's root.
    fn first<W: Widget>(bench: &Bench) -> Option<WidgetId> {
        fn find<W: Widget>(widget: WidgetRef<'_, dyn Widget>) -> Option<WidgetId> {
            if widget.downcast::<W>().is_some() {
                return Some(widget.id());
            }
            widget.children().into_iter().find_map(find::<W>)
        }
        find::<W>(bench.harness.root_widget().as_dyn())
    }

    /// The end marks' centers in the window.
    fn line_ends(bench: &Bench) -> [f64; 2] {
        let id = first::<Ruler>(bench).expect("the ruler");
        let left = placed(bench, id).x0;
        let ruler = bench.harness.get_widget_with_id(id);
        let ruler = ruler.downcast::<Ruler>().expect("the ruler");
        ruler.inner().marks().map(|x| left + x)
    }

    /// what measures the display is hidden by Done, by another tab and with the window, and
    /// stays when a length is refused; it is no command of the registry and never stored.
    #[test]
    fn what_measures_the_display_shows_and_hides() {
        let mut bench = bench_on(Some(test_display(96.0)));
        let stored = |bench: &Bench| bench.shell.session().start_arrangement().to_json();
        let before = stored(&bench);
        let open = |bench: &Bench| {
            let shown = ruler(bench).is_some();
            assert_eq!(measured(bench).is_some(), shown, "the field with the line");
            let word = if shown { "Done" } else { "Calibrate…" };
            assert_eq!(calibrate(bench).1, word);
            shown
        };
        assert!(!open(&bench));
        measure(&mut bench);
        assert!(open(&bench));
        measure(&mut bench);
        assert!(!open(&bench), "Done");

        measure(&mut bench);
        assert_eq!(stored(&bench), before, "never stored");
        let area = measured(&bench).expect("the length field");
        typed_in(&mut bench, area, "3", NamedKey::Enter, Modifiers::empty());
        assert_eq!(round(&mut bench).len(), 1, "the length is asked");
        assert_eq!(bench.shell.session().kept_displays(), [], "and refused");
        assert!(open(&bench), "a length refused");
        // One taken as the field is left stays to be checked by the line drawn anew.
        let area = measured(&bench).expect("the length field");
        typed_in(&mut bench, area, "98", NamedKey::Tab, Modifiers::empty());
        round(&mut bench);
        assert_eq!(bench.shell.session().kept_displays().len(), 1);
        assert!(open(&bench), "a length left with the field");

        for shown in [SettingsTab::Log, SettingsTab::View] {
            let at = tab(&bench, shown);
            click(&mut bench, at);
        }
        assert!(!open(&bench), "another tab");
        // Only an Enter pressed since they opened hides them, not a length taken from elsewhere.
        measure(&mut bench);
        let area = measured(&bench).expect("the length field");
        typed_in(&mut bench, area, "97", NamedKey::Enter, Modifiers::empty());
        round(&mut bench);
        assert!(!open(&bench), "a length taken by Enter");
        measure(&mut bench);
        let other = json!({ "display": test_display(120.0), "drawn": 100.0, "length": 99.0 });
        bench
            .shell
            .run(bench.window, run("app.display.size", other));
        round(&mut bench);
        assert_eq!(bench.shell.session().kept_displays().len(), 2);
        assert!(open(&bench), "a length taken from elsewhere");
        let (root, state) = root(bench.made);
        bench.harness =
            TestHarness::create_with(default_property_set(), root, TestHarnessParams::default());
        bench.state = state;
        set_display(&mut bench.state, Some(test_display(96.0)));
        round(&mut bench);
        assert!(!open(&bench), "the window closed and opened again");
        let mut specs = bench.shell.registrar().registry().specs();
        assert!(specs.all(|spec| spec.id.as_str() != DISPLAY_CALIBRATE));
    }

    /// the line starts at the column of the values where 100 mm fits there, else it stands in
    /// the middle of the form, shorter.
    #[test]
    fn the_line_stands_in_the_column_or_in_the_middle() {
        for (ppi, mm, column) in [
            (96.0, 100.0, true),
            (168.0, 100.0, true),
            (210.0, 50.0, false),
            (330.0, 50.0, false),
        ] {
            let mut bench = bench_on(Some(test_display(ppi)));
            measure(&mut bench);
            let [left, right] = line_ends(&bench);
            assert!((right - left - mm * ppi / 25.4).abs() < 1e-9, "{ppi}");
            let form = placed(&bench, first::<Ruler>(&bench).expect("the ruler"));
            if column {
                let field = placed(&bench, first::<Amount>(&bench).expect("the field"));
                assert_eq!(left - 0.5, field.x0, "{ppi}: the column of the values");
            } else {
                let middle = (left + right) / 2.0;
                assert!((middle - form.center().x).abs() < 1e-9, "{ppi}: {middle}");
            }
            assert!(
                left >= form.x0 && right <= form.x1,
                "{ppi}: {left}, {right}"
            );
            if ppi == 210.0 {
                assert_render_snapshot!(bench.harness, "settings_14_calibrating_middle");
            }
        }
    }

    /// the line on the screen is as long as reckoned, to the pixel, wherever it stands: the
    /// marks' pixels of the picture, at the scales of usual displays.
    #[test]
    fn the_line_is_as_long_on_the_screen() {
        for (ppi, scale) in [96.0, 130.0]
            .into_iter()
            .flat_map(|ppi| [1.0, 1.25, 2.0].map(|scale| (ppi, scale)))
        {
            let mut registrar = Registrar::new();
            (registrar.add(&ViewExtension)).expect("View's extension registers");
            let mut bench = bench_at(registrar, Some(test_display(ppi)), scale);
            measure(&mut bench);
            let line = placed(&bench, first::<Ruler>(&bench).expect("the ruler"));
            let picture = bench.harness.render();
            // A row of pixels through the marks, above the line.
            let y = ((line.y0 + 3.0) * scale).round() as u32;
            let ground = picture.get_pixel(0, y).0[0];
            let lit: Vec<(f64, f64)> = ((line.x0 * scale) as u32..(line.x1 * scale) as u32)
                .map(|x| {
                    let light = picture.get_pixel(x, y).0[0].saturating_sub(ground);
                    (f64::from(x), f64::from(light))
                })
                .filter(|(_, light)| *light > 0.0)
                .collect();
            let first = lit.first().expect("a mark").0;
            let (left, right): (Vec<_>, Vec<_>) =
                lit.iter().partition(|(x, _)| x - first < 10.0 * scale);
            let center = |mark: &[(f64, f64)]| {
                let all: f64 = mark.iter().map(|(_, light)| light).sum();
                mark.iter().map(|(x, light)| x * light).sum::<f64>() / all
            };
            let long = center(&right) - center(&left);
            let reckoned = 100.0 * ppi / 25.4 * scale;
            assert!(
                (long - reckoned).abs() < 0.5,
                "{ppi} at {scale}: {long}, not {reckoned}"
            );
        }
    }

    /// the yellow triangle stands before the text of a display whose size the system does not
    /// give, until a ruler gives it.
    #[test]
    fn a_display_of_no_size_has_the_triangle() {
        let known = bench_on(Some(test_display(96.0)));
        assert_eq!(first::<IconMark>(&known), None, "a size the system gives");
        let mut bench = bench_on(Some(Display {
            reported: None,
            ..test_display(96.0)
        }));
        let text = "Test: the system gives no usable size; 72 pixels an inch assumed";
        let mark = first::<IconMark>(&bench).expect("the triangle");
        let (mark, said) = (placed(&bench, mark), placed(&bench, labeled(&bench, text)));
        assert!(mark.x1 <= said.x0 && mark.y0 < said.y1 && said.y0 < mark.y1);
        assert_render_snapshot!(bench.harness, "settings_15_display_unknown");
        measure(&mut bench);
        assert!(first::<IconMark>(&bench).is_some(), "while it is measured");
        let area = measured(&bench).expect("the length field");
        typed_in(&mut bench, area, "80", NamedKey::Enter, Modifiers::empty());
        round(&mut bench);
        assert_eq!(first::<IconMark>(&bench), None, "a size by the ruler");
    }

    /// Tab pressed and let go.
    fn tab_key(bench: &mut Bench) {
        for state in [KeyState::Down, KeyState::Up] {
            bench
                .harness
                .process_text_event(TextEvent::Keyboard(KeyboardEvent {
                    state,
                    key: Key::Named(NamedKey::Tab),
                    code: Code::Tab,
                    ..KeyboardEvent::default()
                }));
        }
    }

    /// The box of the label that says `text`, in the window's coordinates.
    fn label_box(bench: &Bench, text: &str) -> Option<masonry::kurbo::Rect> {
        fn find(widget: WidgetRef<'_, dyn Widget>, text: &str) -> Option<WidgetId> {
            let label = widget.downcast::<Label>().map(|label| label.text().clone());
            let cut = || (widget.downcast::<Elided>()).map(|cut| cut.text().clone());
            if label.or_else(cut).is_some_and(|own| *own == *text) {
                return Some(widget.id());
            }
            (widget.children().into_iter()).find_map(|child| find(child, text))
        }
        let found = find(bench.harness.root_widget().as_dyn(), text);
        found.map(|id| placed(bench, id))
    }

    /// The text area of the field that adds a printing method.
    fn method_field(bench: &Bench) -> WidgetId {
        let mut bound = bench.state.bound.iter();
        let found = bound.find(
            |(_, bound)| matches!(bound, Bound::Entry { run, .. } if run.id == "app.method.add"),
        );
        let field = bench
            .harness
            .get_widget_with_id(found.expect("the field").0);
        let field = field.downcast::<crate::widgets::combo_box::ComboBox>();
        let area = field.expect("a field").inner().text_area();
        area.expect("its text area")
    }

    /// on Printing Methods a name typed and Enter gives its row under the
    /// field, the field empty again; a name typed and left by a click on a button adds nothing;
    /// an own name of 64 wide letters wraps inside the label column.
    #[test]
    fn a_method_is_added_by_enter_alone() {
        let mut bench = methods_bench();
        let widget = tab(&bench, SettingsTab::Methods);
        click(&mut bench, widget);
        let field = method_field(&bench);
        typed_in(
            &mut bench,
            field,
            "Stamp",
            NamedKey::Enter,
            Modifiers::empty(),
        );
        let added = json!({ "name": "Stamp", "entered": true });
        assert_eq!(round(&mut bench), [run("app.method.add", added)]);
        let (own, offset) = (label_box(&bench, "Stamp:"), label_box(&bench, "Offset:"));
        let field = method_field(&bench);
        assert!(own.expect("its row").y0 > placed(&bench, field).y1);
        assert!(own.expect("its row").y1 < offset.expect("Offset").y0);
        let shown = bench.harness.get_widget_with_id(field);
        let shown = shown.downcast::<crate::widgets::text_edit::TextEdit>();
        let shown: String = shown.expect("a text area").inner().text();
        assert_eq!(shown, "");

        typed_open(&mut bench, field, "Other");
        let widget = removes(&bench);
        click(&mut bench, widget);
        assert_eq!(label_box(&bench, "Other:"), None, "a name not entered");

        let wide = "W".repeat(64);
        let added = json!({ "name": wide, "entered": true });
        (bench
            .shell
            .try_run(bench.window, run("app.method.add", added)))
        .expect("added");
        round(&mut bench);
        let long = label_box(&bench, &format!("{wide}:")).expect("its row");
        let offset = label_box(&bench, "Offset:").expect("Offset");
        // Both end at the column's right edge; the long one starts where the column does.
        assert!((long.x1 - offset.x1).abs() < 0.5, "{long:?} {offset:?}");
        assert!(long.x0 >= offset.x1 - 190.5, "{long:?} {offset:?}");
        assert!(long.height() > 2.0 * offset.height(), "{long:?} {offset:?}");
    }

    /// The button that removes the first of the user's own methods.
    fn removes(bench: &Bench) -> WidgetId {
        let button =
            bench.state.bound.iter().find(
                |(_, bound)| matches!(bound, Bound::Run(run) if run.id == "app.method.remove"),
            );
        button.expect("a button").0
    }

    /// The Printing Methods tab with the user's own method at 60 %, one kept at 35 %, a name of an
    /// open document no entry has, and a built-in at Opaque.
    fn shown_methods(bench: &mut Bench) -> File {
        let kept = [
            ("Stamp", MethodKind::NotSet, Some(60)),
            ("flexo", MethodKind::NotSet, Some(35)),
            ("screen", MethodKind::Opaque, None),
        ];
        kept_methods(&mut bench.shell, &kept);
        let file = File::new("methods", &ifpdf_view_document::testing::methods_pdf(true));
        let path = file.path().to_str().expect("a Unicode path");
        bench.shell.run(bench.window, Invocation::open_path(path));
        let widget = tab(bench, SettingsTab::Methods);
        click(bench, widget);
        assert!(label_box(bench, "HotStamp:").is_some(), "of the document");
        file
    }

    /// the Printing Methods tab as it is read, and with an extension that
    /// opens the library, where the line of the user's own, the longest, ends within the body at the
    /// window's least width in both languages.
    #[test]
    fn the_methods_tab_pictured() {
        // The feet of two lines of one height, the room over the name in its box.
        let level = |bench: &Bench| {
            let own = label_box(bench, "Stamp:").expect("the user's own");
            let remove = label_box(bench, "Remove").expect("its button");
            let off = own.y1 - remove.y1;
            assert!(off.abs() < 1.0, "the name {off} off its button's");
        };
        let mut read = read_methods_bench();
        let _file = shown_methods(&mut read);
        level(&read);
        assert_render_snapshot!(read.harness, "settings_9_methods");

        let mut open = methods_bench();
        let _file = shown_methods(&mut open);
        level(&open);
        let within = |bench: &Bench| {
            // What its padding leaves of it.
            let body = bench.harness.get_widget(super::BODY);
            let body =
                (body.ctx().window_transform()).transform_rect_bbox(body.ctx().content_box());
            let button = placed(bench, removes(bench));
            assert!(button.x1 <= body.x1, "{button:?} {body:?}");
            assert!(body.x1 <= SIZE.0, "{body:?}");
        };
        within(&open);
        assert_render_snapshot!(open.harness, "settings_10_methods_open");
        let russian = run("app.language", json!({ "language": "ru" }));
        open.shell.run(open.window, russian);
        round(&mut open);
        assert!(label_box(&open, "Remove").is_none(), "in Russian");
        within(&open);
    }

    /// The widgets from `widget` down to the label that says `text`, the label last.
    fn path_to(widget: WidgetRef<'_, dyn Widget>, text: &str) -> Option<Vec<WidgetId>> {
        if widget
            .downcast::<Label>()
            .is_some_and(|label| &**label.text() == text)
        {
            return Some(vec![widget.id()]);
        }
        let mut path = (widget.children().into_iter()).find_map(|child| path_to(child, text))?;
        path.insert(0, widget.id());
        Some(path)
    }

    /// in Russian, at the window's 720, the two names of electrophotography wrap in their
    /// column, read only and with the choices: no name's box crosses the column's right edge, and
    /// the row is as high as its name. Catches a name on one line under its value.
    #[test]
    fn a_long_name_of_a_setting_wraps_in_its_column() {
        for (open, mut bench) in [(false, read_methods_bench()), (true, methods_bench())] {
            let russian = run("app.language", json!({ "language": "ru" }));
            bench.shell.run(bench.window, russian);
            round(&mut bench);
            let widget = tab(&bench, SettingsTab::Methods);
            click(&mut bench, widget);
            let names =
                ["сухой", "жидкий"].map(|kind| format!("Электрофотографическая, {kind} тонер:"));
            // The label, the column, the row.
            let rows = names.map(|name| {
                let root = bench.harness.root_widget();
                let path = path_to(root.as_dyn(), &name).unwrap_or_else(|| panic!("{name}"));
                let at = path.len() - 1;
                [path[at], path[at - 1], path[at - 2]]
            });
            bench.state.focused = Some(rows[1][2]);
            into_view(bench.harness.render_root(), &mut bench.state);
            for row in rows {
                let [name, column, row] = row.map(|widget| placed(&bench, widget));
                assert!((column.width() - 190.0).abs() < 0.5, "{column:?}");
                assert!(
                    name.x1 <= column.x1 + 0.5 && name.x0 >= column.x0 - 0.5,
                    "open {open}: {name:?} {column:?}"
                );
                assert!(name.y1 <= row.y1 + 0.5, "open {open}: {name:?} {row:?}");
            }
            if !open {
                assert_render_snapshot!(bench.harness, "settings_11_methods_russian");
            }
        }
    }

    /// Semi-opaque of a method and its number, by the keys' road: each step runs from
    /// the value in effect, or from a number typed and not entered, stops at the end of the
    /// range and changes the number in place, the focus in the same field; a number outside runs
    /// nothing; one typed is taken as the window closes.
    #[test]
    fn a_methods_percent_is_stepped() {
        use ifpdf_view_commands::{Key, Mods};

        use crate::testing::acme::primary;
        use crate::testing::{Found, SettingsBench, bench_at};

        const SET: &str = Dye::SET;
        let mut registrar = Registrar::new();
        let view = ViewWithout(&["view.opacity"]);
        registrar.add(&view).expect("View registers");
        (registrar.guest_module(Dye::made().0)).expect("the dye");
        let mut bench = bench_at("View", registrar, Arc::new(Stub), (900, 600), 1.0, None);
        bench.run("app.settings", json!({ "tab": "methods" }));
        bench.ran();
        let brings = |percent: u8| json!({ "method": "flexo", "percent": percent });
        let number = |settings: &SettingsBench<'_>| -> Vec<Found> {
            settings.find(SET, &json!({ "method": "flexo" }))
        };
        // The number in the row and whether its field has the focus.
        fn shows(settings: &mut SettingsBench<'_>, field: Found) -> (String, bool) {
            let (harness, _) = settings.parts();
            let area = harness.get_widget_with_id(field.widget());
            let focused = area.ctx().is_focus_target();
            let area = area.downcast::<crate::widgets::text_edit::TextEdit>();
            let area = area.expect("a text area").inner();
            (area.text(), focused)
        }
        let pick = |settings: &mut SettingsBench<'_>, percent: u8| {
            let list = settings.with_list(SET, &brings(percent))[0];
            settings.open_list(list);
            let row = settings.find(SET, &brings(percent))[0];
            settings.click(row);
        };

        let mut settings = bench.settings().expect("it is open");
        assert!(number(&settings).is_empty(), "no number at Not Set");
        pick(&mut settings, 50);
        let field = number(&settings)[0];
        assert_eq!(shows(&mut settings, field), ("50".to_string(), false));
        settings.click(field);
        settings.key(Key::Up);
        assert_eq!(shows(&mut settings, field), ("51".to_string(), true));
        assert_eq!(bench.ran(), [run(SET, brings(50)), run(SET, brings(51))]);

        let mut settings = bench.settings().expect("it is open");
        pick(&mut settings, 51);
        assert_eq!(number(&settings)[0].widget(), field.widget(), "the same");
        settings.click(field);
        settings.type_text("70");
        assert_eq!(shows(&mut settings, field).0, "70");
        settings.key(Key::Up);
        assert_eq!(shows(&mut settings, field), ("71".to_string(), true));
        assert_eq!(bench.ran(), [run(SET, brings(51)), run(SET, brings(71))]);

        let mut settings = bench.settings().expect("it is open");
        for _ in 0..3 {
            settings.key_by(Key::Up, Mods::SHIFT);
        }
        settings.key(Key::Up);
        assert_eq!(shows(&mut settings, field), ("99".to_string(), true));
        settings.key(Key::Escape);
        let steps = [81, 91, 99].map(|percent| run(SET, brings(percent)));
        assert_eq!(bench.ran(), steps);

        for outside in ["0", "100"] {
            let mut settings = bench.settings().expect("it is open");
            settings.click(field);
            settings.type_text(outside);
            settings.key(Key::Enter);
            let shown = shows(&mut settings, field).0;
            assert_eq!(shown, "99", "{outside}");
            assert_eq!(bench.ran(), [], "{outside}");
        }

        let mut settings = bench.settings().expect("it is open");
        settings.click(field);
        settings.type_text("35");
        settings.key_event(primary(Code::KeyW, "w"));
        assert!(bench.settings().is_none(), "closed");
        assert_eq!(bench.ran(), [run(SET, brings(35))]);
    }

    /// The box of the text field `area` in `widget`, itself or one inside it, in the window.
    fn box_around(widget: WidgetRef<'_, dyn Widget>, area: WidgetId) -> Option<Rect> {
        let children = widget.children();
        if widget.downcast::<TextBox>().is_some() && children.iter().any(|one| one.id() == area) {
            let ctx = widget.ctx();
            return Some((ctx.window_transform()).transform_rect_bbox(ctx.border_box()));
        }
        children.iter().find_map(|child| box_around(*child, area))
    }

    /// The part of the form in view and the box of `widget`: of a text area the field around it.
    fn in_form(settings: &mut SettingsBench<'_>, widget: WidgetId) -> (Rect, Rect) {
        let (harness, _) = settings.parts();
        let view = harness.get_widget(SCROLL).id();
        let view = crate::testing::rect_in(harness, view);
        let field = box_around(harness.root_widget().as_dyn(), widget);
        (
            view,
            field.unwrap_or_else(|| crate::testing::rect_in(harness, widget)),
        )
    }

    /// The window made so low, and the form so scrolled, that the upper edge of the part in view,
    /// or the lower, runs through the middle of the box of `widget`.
    fn cut(settings: &mut SettingsBench<'_>, widget: WidgetId, upper: bool) {
        let high = |settings: &mut SettingsBench<'_>, high: f64| {
            let size = PhysicalSize::new(SIZE.0 as u32, high.round() as u32);
            let (harness, _) = settings.parts();
            (harness.render_root()).handle_window_event(WindowEvent::Resize(size));
            settings.settle_all();
        };
        let turn = |settings: &mut SettingsBench<'_>, by: f64| {
            let (view, _) = in_form(settings, widget);
            let (harness, _) = settings.parts();
            harness.mouse_move(view.center());
            harness.mouse_wheel(Vec2::new(0.0, by));
            settings.settle_all();
        };
        high(settings, SIZE.1);
        turn(settings, 10_000.0);
        let (view, field) = in_form(settings, widget);
        let around = SIZE.1 - view.height();
        if upper {
            high(settings, around + 80.0);
            let (view, field) = in_form(settings, widget);
            turn(settings, view.y0 - field.center().y);
        } else {
            high(settings, around + field.center().y - view.y0);
        }
        let (view, field) = in_form(settings, widget);
        let edge = if upper { view.y0 } else { view.y1 };
        assert!(
            field.y0 + 4.0 < edge && edge < field.y1 - 4.0,
            "cut: {field:?} in {view:?}"
        );
    }

    #[track_caller]
    fn whole(settings: &mut SettingsBench<'_>, widget: WidgetId) {
        let (view, field) = in_form(settings, widget);
        assert!(
            view.y0 <= field.y0 + 0.5 && field.y1 <= view.y1 + 0.5,
            "{field:?} in {view:?}"
        );
    }

    /// the control whose value an arrow changes comes into view though the focus stays on
    /// it: a stepped field cut by the upper edge and by the lower one, at the end of its range too.
    /// A text that has lent its keys to its menu stays where it is, and so does what is under an
    /// open list.
    #[test]
    fn a_stepped_field_cut_by_the_edge_comes_into_view() {
        use ifpdf_view_commands::{Key, Mods};

        use crate::testing::{Found, bench_at};

        const SET: &str = Dye::SET;
        let mut registrar = Registrar::new();
        let view = ViewWithout(&["view.opacity"]);
        registrar.add(&view).expect("View registers");
        (registrar.guest_module(Dye::made().0)).expect("the dye");
        let mut bench = bench_at("View", registrar, Arc::new(Stub), (900, 600), 1.0, None);
        bench.run("app.settings", json!({ "tab": "methods" }));
        bench.ran();
        let brings = |percent: u8| json!({ "method": "flexo", "percent": percent });
        let number = |settings: &SettingsBench<'_>| -> Vec<Found> {
            settings.find(SET, &json!({ "method": "flexo" }))
        };
        let shows = |settings: &mut SettingsBench<'_>, field: Found| -> String {
            let (harness, _) = settings.parts();
            let area = harness.get_widget_with_id(field.widget());
            assert!(area.ctx().is_focus_target(), "the focus stays");
            let area = area.downcast::<crate::widgets::text_edit::TextEdit>();
            area.expect("a text area").inner().text()
        };

        let mut settings = bench.settings().expect("it is open");
        let list = settings.with_list(SET, &brings(50))[0];
        settings.open_list(list);
        let row = settings.find(SET, &brings(50))[0];
        settings.click(row);
        let field = number(&settings)[0];
        settings.click(field);

        for (upper, stepped) in [(true, "49"), (false, "48")] {
            cut(&mut settings, field.widget(), upper);
            settings.key(Key::Down);
            assert_eq!(shows(&mut settings, field), stepped);
            whole(&mut settings, field.widget());
        }

        // The end of the range: the number stays, and the field comes all the same.
        cut(&mut settings, field.widget(), false);
        settings.key_by(Key::Up, Mods::SHIFT);
        for _ in 0..5 {
            settings.key_by(Key::Up, Mods::SHIFT);
        }
        assert_eq!(shows(&mut settings, field), "99");
        cut(&mut settings, field.widget(), true);
        settings.key(Key::Up);
        assert_eq!(shows(&mut settings, field), "99");
        whole(&mut settings, field.widget());

        // The text's menu, opened by a press on what is in view of the field.
        cut(&mut settings, field.widget(), false);
        let (view, was) = in_form(&mut settings, field.widget());
        let (harness, _) = settings.parts();
        harness.mouse_move((was.center().x, (was.y0 + view.y1) / 2.0));
        harness.mouse_button_press(Some(PointerButton::Secondary));
        harness.mouse_button_release(Some(PointerButton::Secondary));
        settings.settle_all();
        let lent = |settings: &mut SettingsBench<'_>| {
            let (harness, _) = settings.parts();
            crate::keys::lent(&*harness)
        };
        assert!(lent(&mut settings).is_some(), "its menu is open");
        settings.key(Key::Down);
        assert_eq!(in_form(&mut settings, field.widget()).1, was, "the menu's");
        settings.key(Key::Escape);
        assert!(lent(&mut settings).is_none(), "closed");

        // The list of the choice beside it, opened by a press on its arrow.
        let list = settings.with_list(SET, &brings(99))[0];
        cut(&mut settings, list.widget(), false);
        let (view, was) = in_form(&mut settings, list.widget());
        let (harness, _) = settings.parts();
        harness.mouse_move((was.x1 - 8.0, (was.y0 + view.y1) / 2.0));
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_button_release(Some(PointerButton::Primary));
        settings.settle_all();
        assert!(
            !settings.find(SET, &brings(50)).is_empty(),
            "the list is open"
        );
        settings.key(Key::Down);
        assert_eq!(in_form(&mut settings, list.widget()).1, was, "the list's");
    }

    /// a choice of segments as well, whose segment an arrow chooses.
    #[test]
    fn a_choice_cut_by_the_edge_comes_into_view() {
        use ifpdf_view_commands::Key;

        use crate::testing::bench_at;
        use crate::widgets::choice::Choice;

        fn choice(widget: WidgetRef<'_, dyn Widget>) -> Option<WidgetId> {
            if widget.downcast::<Choice>().is_some() {
                return Some(widget.id());
            }
            widget.children().into_iter().find_map(choice)
        }

        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View registers");
        registrar
            .guest_module(Arc::new(|| Box::new(Colored(Own("sample", "Sample Dots")))))
            .expect("the module's registers");
        let mut bench = bench_at("View", registrar, Arc::new(Stub), (900, 600), 1.0, None);
        // The form with no row above the choice, on every system.
        bench.shell.session_mut().set_platform(Platform::Linux);
        bench.run("app.settings", json!({ "tab": "color" }));
        bench.ran();
        let mut settings = bench.settings().expect("it is open");
        let (harness, _) = settings.parts();
        let scroll = harness.get_widget(SCROLL);
        let choice = choice(scroll.as_dyn()).expect("the module's choice");
        assert!(crate::frame::Focus::focus(harness, choice), "it takes it");
        // By the upper edge: with no row above it, a part in view that ends in its middle is lower
        // than it is with its ring. The pointer stands on an explanation's icon here, and the note
        // finds no room beside it: it must not take the pointer from the icon.
        cut(&mut settings, choice, true);
        settings.key(Key::Right);
        whole(&mut settings, choice);
    }

    /// The tabs of extensions: two of the tests' own, `first` and `second`, what each keeps
    /// in the test's hand.
    mod offered {
        use std::sync::Mutex;
        use std::sync::mpsc::{Receiver, channel};

        use ifpdf_view_commands::jobs::Job;
        use ifpdf_view_commands::{
            Command, CommandId, Content, Error, Extension, NoOutput, NoSettings, RunContext, Spec,
            Texts,
        };
        use serde_json::Value;

        use super::super::BODY;
        use super::*;
        use crate::view::Tree;
        use crate::widgets::combo_box::ComboBox;
        use crate::widgets::text_edit::TextBox;

        type Kept = Arc<Mutex<Value>>;

        /// Its commands put their settings into what it keeps, and its tab shows that: a field beside
        /// a button, a choice from a list, a toggle; at will a text said, a line, another choice
        /// above them, a text with a stepped number and another field.
        struct Shelf(&'static str, Kept);

        /// The commands of an extension: its field's, its button's, its list's, its toggle's, the
        /// other field's and list's, and one that sets anything, the shell's.
        const COMMANDS: [&str; 6] = ["name", "find", "size", "show", "other", "set"];

        impl Shelf {
            fn content(&self, kept: &Value) -> wire::Content {
                use wire::Content as C;
                let id = self.0;
                let is = |key: &str| kept[key] == true;
                let words = |key: &str| wire::Text::Key(format!("{id}-{key}"));
                let run = |command: &str, settings| wire::Invocation {
                    id: format!("{id}.{command}"),
                    settings,
                };
                let setting = |label: &str, control, note| C::Setting {
                    label: words(label),
                    control: Box::new(control),
                    note,
                };
                let entry = |command: &str, key: &str| C::Entry {
                    label: words("hint"),
                    list: words("hint"),
                    value: wire::Text::Plain(kept[key].as_str().unwrap_or_default().to_string()),
                    takes: wire::Takes::Words,
                    rows: Vec::new(),
                    tabs: None,
                    run: run(command, json!({ "mark": kept["mark"] })),
                    key: key.to_string(),
                    wide: false,
                    entered: is("enters").then(|| "entered".to_string()),
                    focus: command == "other" && is("focus"),
                };
                let choice = |command: &str| C::Choice {
                    label: words("size"),
                    options: (["small", "large"].iter().enumerate())
                        .map(|(at, name)| (words(name), run(command, json!({ "size": at }))))
                        .collect(),
                    chosen: Some(usize::from(kept["size"] == 1)),
                };
                let pick = |command: &str| C::Pick {
                    label: words("size"),
                    options: (["small", "large"].iter().enumerate())
                        .map(|(at, name)| wire::PickOption {
                            name: words(name),
                            note: wire::Text::Plain(String::new()),
                            enabled: true,
                            run: run(command, json!({ "size": at })),
                        })
                        .collect(),
                    chosen: usize::from(kept["size"] == 1),
                };
                // The two lists, or the same as segmented choices.
                let sizes = |command: &str| match is("choices") {
                    true => choice(command),
                    false => pick(command),
                };
                let mut rows = Vec::new();
                if let Some(said) = kept["said"].as_str() {
                    rows.push(C::Note(wire::Text::Plain(said.to_string())));
                }
                if is("above") {
                    rows.push(setting("other", sizes("other"), None));
                }
                if is("line") {
                    rows.push(C::Note(words("line")));
                }
                let find = C::Button {
                    label: words("find"),
                    run: run("find", json!({})),
                    enabled: !is("gray"),
                    tip: is("tip").then(|| words("hint")),
                };
                let line = C::List(vec![entry("name", "text"), find]);
                rows.push(setting("named", line, None));
                if is("stepped") {
                    let led = C::Label(words("size"));
                    let stepped = C::Stepped {
                        amount: Box::new(C::Amount {
                            label: wire::Text::Plain("Angle".to_string()),
                            value: 45.0,
                            decimals: 0,
                            unit: wire::Text::Plain("°".to_string()),
                            tip: None,
                            run: run("other", json!({})),
                            key: "angle".to_string(),
                            enabled: true,
                            length: None,
                            range: None,
                            check: None,
                        }),
                        step: [1.0, 10.0],
                    };
                    rows.push(setting("other", C::List(vec![led, stepped]), None));
                }
                for on in [false, true].into_iter().filter(|_| is("rows")) {
                    rows.push(C::Row {
                        items: vec![C::Label(words(if on { "large" } else { "small" }))],
                        selected: is("on") == on,
                        dimmed: false,
                        tooltip: None,
                        run: Some(run("show", json!({ "on": on }))),
                        context: None,
                        tree: None,
                        hover: None,
                    });
                }
                if is("fields") {
                    rows.push(setting("other", entry("other", "more"), None));
                } else if is("opens") {
                    rows.push(C::Note(words("other")));
                }
                // Two rows, each a button that puts the field in its place, its settings the row's.
                for row in (0..2).filter(|_| kept["row"].is_u64()) {
                    let settings = json!({ "row": row });
                    let mut field = entry("other", "more");
                    if let C::Entry { run, .. } = &mut field {
                        run.settings = settings.clone();
                    }
                    let button = C::Button {
                        label: words("find"),
                        run: run("find", settings),
                        enabled: true,
                        tip: None,
                    };
                    let open = kept["row"] == row;
                    rows.push(setting("other", if open { field } else { button }, None));
                }
                rows.push(setting("size", sizes("size"), None));
                let show = C::Toggle {
                    label: words("show"),
                    on: is("on"),
                    run: run("show", json!({ "on": !is("on") })),
                    enabled: true,
                };
                rows.push(setting("shown", show, Some(words("note"))));
                match is("nested") {
                    true => C::List(vec![C::List(rows)]),
                    false => C::List(rows),
                }
            }
        }

        impl wire::Guest for Shelf {
            fn declare(&self) -> wire::Declaration {
                let id = self.0;
                let [tab, russian] = match id {
                    "first" => ["Names", "Имена"],
                    _ => ["Sizes", "Размеры"],
                };
                let mut declaration = Own(id, tab).declare();
                declaration.tools.clear();
                declaration.texts[0].ftl += &format!(
                    "{id}-tab = {tab}\n{id}-named = Name:\n{id}-hint = Any name\n{id}-find = Look Up\n\
                     {id}-size = Size:\n{id}-small = Small\n{id}-large = Large\n\
                     {id}-shown = Shown:\n{id}-show = Show the name on the shelf\n\
                     {id}-note = The name stands under each size.\n{id}-other = Other:\n\
                     {id}-line = One more line\nerror-{id}-shut = The shelf is shut.\n"
                );
                declaration.texts.push(wire::TextTable {
                    language: "ru".to_string(),
                    ftl: format!("{id}-tab = {russian}\n"),
                });
                let keys = [
                    "text", "more", "mark", "entered", "size", "on", "line", "above", "fields",
                    "row",
                ];
                let any: serde_json::Map<_, _> = keys
                    .map(|key| (key.to_string(), json!({})))
                    .into_iter()
                    .collect();
                declaration.commands = (COMMANDS.iter())
                    .map(|command| wire::CommandDecl {
                        id: format!("{id}.{command}"),
                        settings: json!({ "type": "object", "properties": any }),
                        output: json!({ "type": "object" }),
                        ..Default::default()
                    })
                    .collect();
                // Behind its button in the Extensions tab, else in the row of tabs.
                let is_inside = self.1.lock().unwrap()["inside"] == true;
                declaration.settings_tabs = vec![wire::SettingsTabDecl {
                    id: format!("{id}.settings"),
                    title: format!("{id}-tab"),
                    place: match is_inside {
                        true => wire::SettingsPlace::Page,
                        false => wire::SettingsPlace::Tab,
                    },
                }];
                declaration
            }

            fn handle(
                &mut self,
                _: &mut dyn wire::Reach,
                request: wire::Request,
            ) -> Result<wire::Response, wire::Failure> {
                let mut kept = self.1.lock().unwrap().clone();
                match request {
                    wire::Request::Run {
                        command, settings, ..
                    } => {
                        let given = settings.as_object().cloned().unwrap_or_default();
                        let all = kept.as_object_mut().unwrap();
                        if command.ends_with(".name") && all.get("adds") == Some(&json!(true)) {
                            all.insert("line".to_string(), json!(true));
                        }
                        if command.ends_with(".find") && all.get("opens") == Some(&json!(true)) {
                            all.insert("fields".to_string(), json!(true));
                        }
                        if command.ends_with(".find") && all.get("grays") == Some(&json!(true)) {
                            all.extend(["gray", "line"].map(|key| (key.to_string(), json!(true))));
                        }
                        all.extend(given);
                        *self.1.lock().unwrap() = kept;
                        Ok(wire::Response::Output(json!({})))
                    }
                    wire::Request::SettingsTab { .. } => match kept["answer"].as_str() {
                        Some("panic") => panic!("the shelf\nfell"),
                        Some("fail") => Err(wire::Failure::new(format!("{}.shut", self.0))),
                        Some("none") => Ok(wire::Response::Content(None)),
                        Some(_) => Ok(wire::Response::Done),
                        None => Ok(wire::Response::Content(Some(self.content(&kept)))),
                    },
                    _ => Ok(wire::Response::Done),
                }
            }
        }

        /// View with the two extensions, `first` keeping `kept`, and more by `add`; the window shows
        /// the first's tab, its first repaint done.
        fn shelves_with(
            kept: Value,
            add: impl FnOnce(&mut Registrar, &[Kept; 2]),
        ) -> (Bench, [Kept; 2]) {
            let mut registrar = Registrar::new();
            (registrar.add(&ViewExtension)).expect("View's extension registers");
            let hands = [kept, json!({})].map(|kept| Arc::new(Mutex::new(kept)));
            for (id, kept) in ["first", "second"].into_iter().zip(&hands) {
                let kept = Arc::clone(kept);
                let make: GuestMaker = Arc::new(move || Box::new(Shelf(id, Arc::clone(&kept))));
                registrar.guest_module(make).expect("the module registers");
            }
            add(&mut registrar, &hands);
            let mut bench = bench_of(registrar, None);
            let due = bench.made + EVERY;
            repaint(&mut bench.harness, &mut bench.state, due);
            at_tab(&mut bench, "first.settings");
            (bench, hands)
        }

        fn shelves(kept: Value) -> Bench {
            shelves_with(kept, |_, _| ()).0
        }

        /// The window asked for at a tab.
        fn at_tab(bench: &mut Bench, id: &str) {
            command(bench, "app.settings", json!({ "tab": id }));
        }

        /// A command the shell runs, as another window's or a job's end would, then a round.
        fn command(bench: &mut Bench, id: &str, settings: Value) {
            (bench.shell.try_run(bench.window, run(id, settings))).expect("the command runs");
            assert_eq!(round(bench), [], "{id}: nothing of the window's own");
        }

        /// The button, toggle or field that runs `command`.
        fn control(bench: &Bench, command: &str) -> WidgetId {
            let mut bound = bench.state.bound.iter();
            let found = bound.find(|(_, bound)| match bound {
                Bound::Run(run) | Bound::Entry { run, .. } => run.id == command,
                _ => false,
            });
            found.expect("the control").0
        }

        /// The choice from a list at the place `at` among the tab's, from the top.
        fn list(bench: &Bench, at: usize) -> WidgetId {
            let mut lists = (bench.state.bound.iter()).filter(|(_, bound)| *bound == Bound::Pick);
            lists.nth(at).expect("the list").0
        }

        /// The text area of the field that runs `command`.
        fn area(bench: &Bench, command: &str) -> WidgetId {
            let field = bench.harness.get_widget_with_id(control(bench, command));
            let field = field.downcast::<ComboBox>().expect("a field");
            field.inner().text_area().expect("its text area")
        }

        /// What the field that runs `command` shows.
        fn text_of(bench: &Bench, command: &str) -> String {
            let area = bench.harness.get_widget_with_id(area(bench, command));
            let area = area.downcast::<crate::widgets::text_edit::TextEdit>();
            let area = area.expect("a text area");
            area.inner().text()
        }

        /// `text` typed in the field of `command`, the edit left open, then a round.
        fn half_typed(bench: &mut Bench, command: &str, text: &str) {
            let area = area(bench, command);
            assert!(bench.harness.render_root().focus_text(area));
            bench.harness.keyboard_type_chars(text);
            assert_eq!(round(bench), [], "nothing runs while it is typed");
        }

        /// The pointer brought to `at` and pressed, then a round.
        fn pressed(bench: &mut Bench, at: masonry::kurbo::Point) -> Vec<Invocation> {
            bench.harness.mouse_move(at);
            (bench.harness).mouse_button_press(Some(PointerButton::Primary));
            round(bench)
        }

        /// The pointer let go where it is, then a round.
        fn let_go(bench: &mut Bench) -> Vec<Invocation> {
            (bench.harness).mouse_button_release(Some(PointerButton::Primary));
            round(bench)
        }

        /// The texts of every row of the body.
        fn texts(bench: &Bench) -> Vec<String> {
            fn labels(widget: WidgetRef<'_, dyn Widget>, out: &mut Vec<String>) {
                if let Some(label) = widget.downcast::<Label>() {
                    out.push(label.text().to_string());
                }
                for child in widget.children() {
                    labels(child, out);
                }
            }
            let mut out = Vec::new();
            for row in bench.harness.get_widget(BODY).children() {
                labels(row, &mut out);
            }
            out
        }

        fn lined(bench: &Bench) -> bool {
            texts(bench).iter().any(|text| text == "One more line")
        }

        /// When the window wakes with nothing of its own, from now.
        fn wakes(bench: &Bench) -> Option<Duration> {
            let now = bench.made + Duration::from_secs(60);
            wake(&bench.state, bench.shell.session(), now).map(|at| at - now)
        }

        /// The tabs' titles as the row shows them, and each one's box.
        fn tab_row(bench: &Bench) -> (Vec<String>, Vec<masonry::kurbo::Rect>) {
            let row = bench.harness.get_widget(TABS);
            let tabs = row.children();
            let title = |tab: &WidgetRef<'_, dyn Widget>| {
                let label = tab.children().into_iter().next().expect("a label");
                label
                    .downcast::<Label>()
                    .expect("a label")
                    .text()
                    .to_string()
            };
            let boxes = tabs.iter().map(|tab| placed(bench, tab.id()));
            (tabs.iter().map(title).collect(), boxes.collect())
        }

        fn name(mark: Value, text: &str) -> Invocation {
            run("first.name", json!({ "mark": mark, "text": text }))
        }

        /// the extensions' tabs stand behind View's in the order they registered, in
        /// both languages; a tab's rows look as View's own, and a row of its list runs the guest's
        /// command. An extension off takes its tab with it, the window then at View.
        #[test]
        fn a_tab_stands_behind_views_and_goes_with_its_extension() {
            let mut bench = shelves(json!({ "size": 1 }));
            let own = |titles: Vec<String>| {
                let own = titles.into_iter().skip(SettingsTab::ALL.len());
                own.collect::<Vec<_>>()
            };
            for (language, titles) in [("ru", ["Имена", "Размеры"]), ("en", ["Names", "Sizes"])]
            {
                command(&mut bench, "app.language", json!({ "language": language }));
                let (shown, boxes) = tab_row(&bench);
                assert_eq!(own(shown), titles);
                let row = bench.harness.get_widget(TABS).id();
                let row = placed(&bench, row);
                for tab in boxes {
                    let wide = size(bench.shell.session()).0;
                    let inside = tab.x0 >= 0.0 && tab.x1 <= wide && tab.y1 <= row.y1;
                    assert!(inside, "{language}: {tab:?} in {row:?}");
                }
            }
            assert_render_snapshot!(bench.harness, "settings_6_module");

            let pick = list(&bench, 0);
            assert_eq!(says(&mut bench, pick), ("Large".to_string(), false));
            click(&mut bench, pick);
            let field = placed(&bench, pick);
            pressed(&mut bench, (field.x0 + 40.0, field.y1 + 16.0).into());
            assert_eq!(
                let_go(&mut bench),
                [run("first.size", json!({ "size": 0 }))]
            );
            assert_eq!(says(&mut bench, pick), ("Small".to_string(), false));

            let last = bench
                .harness
                .get_widget(TABS)
                .children()
                .last()
                .map(|t| t.id());
            click(&mut bench, last.expect("a tab"));
            assert_eq!(bench.state.tab, SettingsTab::Module("second.settings"));
            let off = json!({ "id": "second", "on": false });
            command(&mut bench, "app.extension", off);
            assert_eq!(own(tab_row(&bench).0), ["Names"]);
            assert_eq!(bench.state.tab, SettingsTab::View);
            assert!(
                texts(&bench).iter().any(|text| text == "Units:"),
                "View's rows"
            );
        }

        /// a note of a guest's setting is under an icon as View's own.
        #[test]
        fn a_note_of_an_extensions_tab_is_reached_by_tab() {
            let mut bench = shelves(json!({}));
            let icons = super::explained::walk(&mut bench, "About this setting");
            assert_eq!(icons, 1);
        }

        /// rows in a list of their own stand as far apart as those of the tab.
        #[test]
        fn nested_rows_stand_as_the_tabs_own() {
            let [flat, nested] = [false, true].map(|nested| {
                let bench = shelves(json!({ "nested": nested }));
                ["Name:", "Size:", "Shown:"].map(|text| placed(&bench, labeled(&bench, text)))
            });
            assert_eq!(flat, nested);
        }

        /// The scroll place of what stands under the tabs.
        fn place(bench: &Bench) -> f64 {
            bench.harness.get_widget(SCROLL).inner().offset()
        }

        /// The tab the row shows as the current one.
        fn current(bench: &Bench) -> SettingsTab {
            let row = bench.harness.get_widget(TABS).inner();
            let mut tabs = row.offered.iter().zip(&row.tabs);
            let shown = tabs.find(|(_, tab)| {
                let tab = bench.harness.get_widget_with_id(tab.id());
                (tab.downcast::<super::super::Tab>()).is_some_and(|tab| tab.inner().current)
            });
            *shown.expect("a current tab").0
        }

        /// What of the window the focus is on.
        fn focus_on(bench: &Bench) -> Option<Bound> {
            let focused = bench.harness.focused_widget_id()?;
            let mut bound = bench.state.bound();
            bound.find_map(|(widget, bound)| (widget == focused).then(|| bound.clone()))
        }

        /// the page of an extension's settings stands in place of the Extensions tab's list,
        /// opened by the button of its row, which Tab reaches behind the switch; the button back and
        /// a click on Extensions show the list where it was. The focus goes to the button back, then
        /// to the page's own. The extension switched off meanwhile leads to the list as well.
        #[test]
        fn a_page_stands_in_place_of_the_list() {
            let mut bench = shelves(json!({ "inside": true }));
            assert_eq!(
                (bench.state.tab, current(&bench)),
                (
                    SettingsTab::Module("first.settings"),
                    SettingsTab::Extensions
                ),
                "`app.settings` leads straight to the page"
            );
            assert!(!tab_row(&bench).0.contains(&"Names".to_string()));

            command(&mut bench, "app.extensions", json!({}));
            bench.harness.mouse_move((360.0, 300.0));
            bench.harness.mouse_wheel(Vec2::new(0.0, -10_000.0));
            let end = place(&bench);
            bench.harness.mouse_wheel(Vec2::new(0.0, 60.0));
            let list = place(&bench);
            assert!(0.0 < list && list < end, "the list is scrolled: {list}");
            let opens = Bound::Run(run("app.settings", json!({ "tab": "first.settings" })));
            let back = Bound::Run(run("app.extensions", json!({})));

            // By the keys: the switch, then the button.
            let widget = switch(&bench, "Names");
            assert!(bench.harness.render_root().focus_on(Some(widget)));
            tab_key(&mut bench);
            round(&mut bench);
            assert_eq!(focus_on(&bench), Some(opens.clone()));
            assert_eq!(place(&bench), list, "it is in view");

            for by_tab in [false, true] {
                let button = page_button(&bench, "first.settings").expect("its button");
                click(&mut bench, button);
                assert_eq!(bench.state.tab, SettingsTab::Module("first.settings"));
                assert_eq!(current(&bench), SettingsTab::Extensions);
                assert_eq!(place(&bench), 0.0, "a page opens at its top");
                assert!(texts(&bench).contains(&"Name:".to_string()));
                assert_eq!(focus_on(&bench), Some(back.clone()));

                let widget = match by_tab {
                    true => tab(&bench, SettingsTab::Extensions),
                    false => bench.state.head.as_ref().expect("the head").back.0,
                };
                click(&mut bench, widget);
                assert_eq!(bench.state.tab, SettingsTab::Extensions);
                assert_eq!(place(&bench), list, "where it was, by the tab: {by_tab}");
                assert!(bench.state.head.is_none());
                assert_eq!(focus_on(&bench).is_some(), !by_tab);
                let focused = bench.harness.focused_widget_id();
                let kept = match by_tab {
                    true => Some(widget),
                    false => page_button(&bench, "first.settings"),
                };
                assert_eq!(focused, kept, "by the tab: {by_tab}");
            }

            // The button back is the first of the page.
            at_tab(&mut bench, "first.settings");
            let widget = tab(&bench, SettingsTab::Extensions);
            assert!(bench.harness.render_root().focus_on(Some(widget)));
            tab_key(&mut bench);
            // The other extension's tab stands behind Extensions.
            tab_key(&mut bench);
            assert_eq!(focus_on(&bench), Some(back.clone()));

            let off = json!({ "id": "first", "on": false });
            command(&mut bench, "app.extension", off);
            assert_eq!(
                bench.state.tab,
                SettingsTab::Extensions,
                "its list, not View"
            );
            let widget = switch(&bench, "Names");
            assert_eq!(bench.harness.focused_widget_id(), Some(widget));
        }

        /// a tab that goes with the focus in it hands the focus to the button of the tab that
        /// comes, from an extension's tab and from the keys' own page alike. Defect: the focus is on
        /// nothing, and the next key goes nowhere.
        #[test]
        fn a_tab_gone_gives_the_focus_to_the_next_ones_button() {
            let mut bench = shelves(json!({}));
            let of_tab = control(&bench, "first.find");
            assert!(bench.harness.render_root().focus_on(Some(of_tab)));
            let off = json!({ "id": "first", "on": false });
            command(&mut bench, "app.extension", off);
            assert_eq!(bench.state.tab, SettingsTab::View);
            let of_view = tab(&bench, SettingsTab::View);
            let from_a_tab = bench.harness.focused_widget_id();

            at_tab(&mut bench, "controls");
            let find = bench.state.page.as_ref().expect("the keys' page").find();
            let find = bench.harness.edit_widget_with_id(find, |mut field| {
                let mut field = field.downcast::<TextBox>();
                TextBox::text_mut(&mut field).ctx.widget_id()
            });
            assert!(bench.harness.render_root().focus_text(find));
            command(&mut bench, "app.extensions", json!({}));
            let of_extensions = tab(&bench, SettingsTab::Extensions);
            assert_eq!(
                [from_a_tab, bench.harness.focused_widget_id()],
                [Some(of_view), Some(of_extensions)]
            );
        }

        /// with the longest name of an extension in Russian, its author and the button: the
        /// switch's text ends before the button and the button within the window; a screen reader
        /// hears whose settings the button opens.
        #[test]
        fn the_longest_name_leaves_the_button_its_room() {
            fn names(content: &Content, texts: &Texts, out: &mut Vec<String>) {
                match content {
                    Content::List(rows) => rows.iter().for_each(|row| names(row, texts, out)),
                    Content::Row { items, .. } => {
                        if let [Content::Mark { label, .. }, Content::Toggle { .. }, ..] =
                            &items[..]
                        {
                            out.push(crate::content::text(texts, label));
                        }
                    }
                    _ => {}
                }
            }
            let russian = run("app.language", json!({ "language": "ru" }));
            let mut plain = bench();
            plain.shell.run(plain.window, russian.clone());
            round(&mut plain);
            let content = (plain.shell.session()).settings_content(SettingsTab::Extensions, None);
            let mut every = Vec::new();
            names(&content, plain.shell.texts(), &mut every);
            let longest = every.into_iter().max_by_key(|name| name.chars().count());
            let longest: &'static str = longest.expect("a name").leak();

            let mut registrar = Registrar::new();
            (registrar.add(&ViewExtension)).expect("View's extension registers");
            let make: GuestMaker = Arc::new(move || {
                Box::new(Paged(
                    Own("sample", longest),
                    "Точки",
                    wire::SettingsPlace::Page,
                ))
            });
            registrar.guest_module(make).expect("the module registers");
            let mut bench = bench_of(registrar, None);
            bench.shell.run(bench.window, russian);
            command(&mut bench, "app.extensions", json!({}));

            let button = page_button(&bench, "sample.settings").expect("its button");
            let root = bench.harness.root_widget();
            let whole = format!("{longest}  ·  Example Author");
            let path = path_to(root.as_dyn(), &whole);
            let label = *path.unwrap_or_else(|| panic!("{whole}")).last().unwrap();
            let [label, room] = [label, button].map(|widget| placed(&bench, widget));
            assert!(label.x1 <= room.x0, "{label:?} {room:?}");
            assert!(room.x1 <= SIZE.0 - super::super::BODY_PAD_X, "{room:?}");

            bench.harness.redraw();
            let tree = bench.harness.access_tree();
            let node = masonry::accesskit::NodeId::from(button);
            let node = (tree.state()).node_by_tree_local_id(node, masonry::accesskit::TreeId::ROOT);
            let named = node.expect("an accessibility node").label();
            assert_eq!(named, Some(format!("Настройки…, {longest}")));
        }

        /// A source of updates that is never asked.
        struct Silent;

        impl ifpdf_view_updates::Source for Silent {
            fn newest(
                &self,
                _: &ifpdf_view_updates::Asked<'_>,
                _: &ifpdf_view_updates::Stop,
            ) -> Result<Option<ifpdf_view_updates::Newest>, ifpdf_view_updates::SourceError>
            {
                Ok(None)
            }

            fn file(
                &self,
                _: &ifpdf_view_updates::Asked<'_>,
                _: &ifpdf_view_updates::Description,
                _: u64,
                _: &ifpdf_view_updates::Stop,
                _: &mut ifpdf_view_updates::Take<'_>,
            ) -> Result<(), ifpdf_view_updates::SourceError> {
                Err(ifpdf_view_updates::SourceError::Stopped)
            }

            fn sends(&self, _: &ifpdf_view_updates::Asked<'_>) -> String {
                String::new()
            }
        }

        /// A copy with a source of updates that is never asked, installed by the system through
        /// `portal`, else by itself.
        pub(super) fn updates(
            portal: Option<ifpdf_view_commands::updates::Desktop>,
        ) -> ifpdf_view_commands::updates::Setup {
            ifpdf_view_commands::updates::Setup {
                source: Arc::new(Silent),
                channel: "testers",
                keys: &[[9; 32]],
                name: "Test View".to_string(),
                product: "test-view".to_string(),
                version: "0.1.0".to_string(),
                number: 100,
                system: None,
                system_version: None,
                clock: |_| None,
                state: None,
                cache: None,
                opener: Arc::new(|_, _| ifpdf_view_commands::updates::Handed::Canceled),
                file: None,
                replaces: Arc::new(ifpdf_view_commands::updates::Itself(Arc::new(
                    crate::platform::replace::Here,
                ))),
                portal,
            }
        }



        #[test]
        fn the_tabs_stand_in_one_line() {
            let modules = [("en", Some("Account")), ("ru", Some("Учётная запись"))];
            for (language, title) in modules.into_iter().chain([("en", None), ("ru", None)]) {
                let mut registrar = Registrar::new();
                (registrar.add(&ViewExtension)).expect("View's extension registers");
                if let Some(title) = title {
                    let make: GuestMaker = Arc::new(move || {
                        Box::new(Paged(
                            Own("sample", "Sample"),
                            title,
                            wire::SettingsPlace::Tab,
                        ))
                    });
                    registrar.guest_module(make).expect("the module registers");
                }
                let mut bench = bench_of(registrar, None);
                let wide = size(bench.shell.session()).0;
                assert_eq!(wide, if title.is_some() { 1186.0 } else { 1056.0 });
                bench.shell.set_updates(updates(None));
                command(&mut bench, "app.language", json!({ "language": language }));
                let (titles, boxes) = tab_row(&bench);
                let more = 1 + usize::from(title.is_some());
                assert_eq!(titles.len(), SettingsTab::ALL.len() + more, "{titles:?}");
                assert!(title.is_none_or(|title| titles.last().is_some_and(|last| last == title)));
                for tab in &boxes {
                    let is_in_line = tab.y0 == boxes[0].y0 && tab.x1 <= wide;
                    assert!(is_in_line, "{language}: {titles:?} {boxes:?}");
                }
            }
        }

        /// a stepped number in a setting's line that a text leads shows its name.
        #[test]
        fn a_stepped_number_after_a_text_is_named() {
            let bench = shelves(json!({ "stepped": true }));
            let [led, name] = ["Size:", "Angle"].map(|text| placed(&bench, labeled(&bench, text)));
            assert!(name.width() > 20.0 && name.x0 >= led.x1, "{led:?} {name:?}");
        }

        /// A native command that starts a job, which waits at a gate and then says "done".
        struct Works(Kept, Mutex<Option<Receiver<()>>>);

        impl Command for Works {
            type Settings = NoSettings;
            type Output = NoOutput;

            fn spec(&self) -> Spec {
                Spec::new(CommandId::new("works.start"))
            }

            fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
                let kept = Arc::clone(&self.0);
                let gate = self.1.lock().unwrap().take().expect("one job");
                cx.spawn(Job::new(move |_| {
                    let _ = gate.recv();
                    kept.lock().unwrap()["said"] = json!("done");
                    Ok(Box::new(()))
                }));
                Ok(NoOutput {})
            }
        }

        struct Registers(Mutex<Option<Works>>);

        impl Extension for Registers {
            fn name(&self) -> &'static str {
                "works"
            }

            fn register(&self, r: &mut Registrar) -> Result<(), Error> {
                r.command(self.0.lock().unwrap().take().expect("once"))
            }
        }

        /// the end of a job a command started counts as a change at the shell's poll,
        /// so the tab asked again says what the job left.
        #[test]
        fn the_end_of_a_job_reaches_the_tab() {
            let (open, gate) = channel();
            let (mut bench, _) = shelves_with(json!({ "said": "at work" }), |r, [kept, _]| {
                let works = Works(Arc::clone(kept), Mutex::new(Some(gate)));
                (r.add(&Registers(Mutex::new(Some(works))))).expect("the command registers");
            });
            command(&mut bench, "works.start", json!({}));
            assert_eq!(texts(&bench).first().map(String::as_str), Some("at work"));
            assert!(!bench.shell.poll(), "nothing changed yet");
            open.send(()).expect("the job waits");
            let started = Instant::now();
            while !bench.shell.poll() {
                assert!(started.elapsed() < Duration::from_secs(10), "no end seen");
                std::thread::sleep(Duration::from_millis(1));
            }
            let (session, words) = (bench.shell.session(), bench.shell.texts());
            refresh(&mut bench.harness, &mut bench.state, session, words);
            assert_eq!(texts(&bench).first().map(String::as_str), Some("done"));
        }

        /// Says that "third" cannot be used, its button leading to the tab of "second".
        /// The rows of "third": its button leads to the tab of "second", the one beside it to the tab
        /// given.
        struct Leads(&'static str);

        impl Availability for Leads {
            fn unavailable(&self, id: &str) -> Option<Unavailable> {
                let there = |tab: &str| run("app.settings", json!({ "tab": tab }));
                (id == "third").then(|| Unavailable {
                    reason: Text::Plain("Not ready yet.".to_string()),
                    more: Some(Action {
                        label: Text::Plain("See the Shelf".to_string()),
                        run: there(self.0),
                    }),
                    action: Some(Action {
                        label: Text::Plain("Open Settings".to_string()),
                        run: there("second.settings"),
                    }),
                })
            }

            fn absent(&self) -> Vec<AbsentRow> {
                Vec::new()
            }

            fn revision(&self) -> u64 {
                0
            }
        }

        /// the button of an extension that cannot be used opens the tab of another. A
        /// failure of that one's own shows its words, and its content comes back; a panic and an
        /// answer out of place stop it, its tab says so at once, and every other tab answers. A line
        /// break in the panic's words is a space there.
        #[test]
        fn a_tab_that_fails_says_so_alone() {
            for (answer, why) in [
                ("panic", "the shelf fell"),
                ("done", "an answer out of place to `settings_tab`"),
            ] {
                let why = format!(
                    "Stopped for this session. What was not saved in this extension may be lost. \
                     Reason: {why}"
                );
                let (mut bench, [_, second]) = shelves_with(json!({}), |r, _| {
                    (r.guest_module(Arc::new(|| Box::new(Own("third", "Third Dots")))))
                        .expect("the third registers");
                    (r.availability(Arc::new(Leads("second.settings")))).expect("one a program");
                });
                command(&mut bench, "app.extensions", json!({}));
                bench.harness.mouse_move((360.0, 300.0));
                bench.harness.mouse_wheel(Vec2::new(0.0, -10_000.0));
                let button = page_button(&bench, "second.settings").expect("its button");
                let ran = click(&mut bench, button);
                assert_eq!(ran.first().map(|run| run.id.as_str()), Some("app.settings"));
                assert_eq!(bench.state.tab, SettingsTab::Module("second.settings"));
                let whole = texts(&bench);
                assert!(whole.contains(&"Name:".to_string()), "{whole:?}");

                let say = |bench: &mut Bench, answer: Value| {
                    second.lock().unwrap()["answer"] = answer;
                    assert_eq!(round(bench), []);
                    texts(bench)
                };
                assert_eq!(say(&mut bench, json!("fail")), ["The shelf is shut."]);
                assert_eq!(say(&mut bench, Value::Null), whole, "it answers again");
                assert_eq!(say(&mut bench, json!("none")), [""; 0], "nothing to show");
                assert_eq!(say(&mut bench, json!(answer)), [why.as_str()]);
                assert_eq!(say(&mut bench, Value::Null), [why], "for the session");

                at_tab(&mut bench, "memory");
                assert!(texts(&bench).contains(&"Memory Cache:".to_string()));
                at_tab(&mut bench, "first.settings");
                assert_eq!(texts(&bench), whole, "the other extension's");
            }
        }

        /// The buttons of an extension that cannot be used, each leading to the tab of another one:
        /// while that one is off its button is dimmed, over the words `app.settings` refuses by, and
        /// a press runs nothing; on, it opens the tab.
        #[test]
        fn a_button_to_the_tab_of_an_extension_that_is_off() {
            let leading = |more: &'static str| {
                let (mut bench, _) = shelves_with(json!({}), |r, _| {
                    (r.guest_module(Arc::new(|| Box::new(Own("third", "Third Dots")))))
                        .expect("the third registers");
                    (r.availability(Arc::new(Leads(more)))).expect("one a program");
                });
                command(&mut bench, "app.extensions", json!({}));
                bench
            };
            let turn = |bench: &mut Bench, id: &str, on: bool| {
                command(bench, "app.extension", json!({ "id": id, "on": on }));
                // Its tab comes or goes, and with it a line of the tabs over the rows: to their end.
                bench.harness.mouse_move((360.0, 300.0));
                bench.harness.mouse_wheel(Vec2::new(0.0, -10_000.0));
                let button = page_button(bench, "second.settings").expect("its button");
                let button = bench.harness.get_widget_with_id(button);
                (button.id(), button.ctx().is_disabled())
            };
            let words = |bench: &mut Bench, tab: &str| {
                let there = run("app.settings", json!({ "tab": tab }));
                let refused = (bench.shell.try_run(bench.window, there)).expect_err("off");
                let language = bench.shell.session().language();
                bench.shell.texts().error(&language, &refused)
            };
            let beside_dimmed = |bench: &Bench| {
                let beside = button_of(bench, "See the Shelf");
                bench.harness.get_widget_with_id(beside).ctx().is_disabled()
            };
            let said = |bench: &Bench, words: &str| {
                texts(bench).iter().filter(|text| *text == words).count()
            };

            // Each button by its own command; the reasons in the buttons' order.
            let mut bench = leading("first.settings");
            let (button, dimmed) = turn(&mut bench, "second", false);
            assert!(dimmed, "the tab it opens is of an extension that is off");
            assert!(!beside_dimmed(&bench), "its own tab is of one that is on");
            let second = words(&mut bench, "second.settings");
            assert_eq!(said(&bench, &second), 1, "{second}");
            assert_eq!(click(&mut bench, button), []);
            assert_eq!(bench.state.tab, SettingsTab::Extensions);

            turn(&mut bench, "first", false);
            assert!(beside_dimmed(&bench));
            let first = words(&mut bench, "first.settings");
            let reasons: Vec<String> = (texts(&bench).into_iter())
                .filter(|text| *text == second || *text == first)
                .collect();
            assert_eq!(reasons, [second.clone(), first]);

            let (button, dimmed) = turn(&mut bench, "second", true);
            assert!(!dimmed, "on");
            assert!(!texts(&bench).contains(&second), "{second}");
            let there = run("app.settings", json!({ "tab": "second.settings" }));
            assert_eq!(click(&mut bench, button), [there]);
            assert_eq!(bench.state.tab, SettingsTab::Module("second.settings"));

            // Both refused by the same: said once.
            let mut bench = leading("second.settings");
            turn(&mut bench, "second", false);
            assert!(beside_dimmed(&bench));
            let second = words(&mut bench, "second.settings");
            assert_eq!(said(&bench, &second), 1, "{second}");
        }

        /// a button with a tooltip, which is two widgets, keeps its tab in place: another
        /// control's value changes it alone.
        #[test]
        fn a_button_with_a_tip_keeps_its_tab() {
            let mut bench = shelves(json!({ "tip": true }));
            let button = control(&bench, "first.find");
            let on = |bench: &Bench| {
                let off = run("first.show", json!({ "on": false }));
                let mut bound = bench.state.bound.iter();
                bound.any(|(_, bound)| matches!(bound, Bound::Run(run) if *run == off))
            };
            assert!(!on(&bench));
            command(&mut bench, "first.set", json!({ "on": true }));
            assert!(on(&bench), "the change shows");
            assert_eq!(control(&bench, "first.find"), button);
        }



        #[test]
        fn a_press_outlives_a_change_of_the_tab() {
            let mut bench = shelves(json!({ "adds": true }));
            half_typed(&mut bench, "first.name", "one");
            let find = placed(&bench, control(&bench, "first.find")).center();
            assert_eq!(pressed(&mut bench, find), [name(Value::Null, "one")]);
            assert_eq!((lined(&bench), wakes(&bench)), (false, Some(EVERY)));
            assert_eq!(let_go(&mut bench), [run("first.find", json!({}))]);
            assert_eq!((lined(&bench), wakes(&bench)), (true, None));

            // Let go beside the button: nothing runs, and no event but the wake brings the round.
            command(&mut bench, "first.set", json!({ "line": false }));
            half_typed(&mut bench, "first.name", "two");
            assert_eq!(pressed(&mut bench, find), [name(Value::Null, "two")]);
            bench.harness.mouse_move((600.0, 600.0));
            assert_eq!((lined(&bench), wakes(&bench)), (false, Some(EVERY)));
            assert_eq!(let_go(&mut bench), []);
            assert_eq!((lined(&bench), wakes(&bench)), (true, None));
        }


        #[test]
        fn a_text_is_taken_as_the_window_closes() {
            let mut bench = shelves(json!({ "text": "old" }));
            half_typed(&mut bench, "first.name", "new");
            let run = closing(&mut bench.harness, &bench.state);
            assert_eq!(run, Ok(Some(name(Value::Null, "new").into())));
            assert_eq!(text_of(&bench, "first.name"), "old");
        }

        /// the rows of an extension's tab are one stop of Tab, the selected one; Up and Down go
        /// over them; Enter, which leaves the focus there, and a click run the row.
        #[test]
        fn the_rows_of_a_tab_are_one_stop() {
            let mut bench = shelves(json!({ "rows": true }));
            let rows = |bench: &Bench| -> Vec<WidgetId> {
                let bound = bench.state.bound.iter();
                let rows = bound.filter(|(_, bound)| matches!(bound, Bound::Row { .. }));
                rows.map(|(id, _)| *id).collect()
            };
            let at = |bench: &Bench| {
                let focused = bench.harness.focused_widget_id();
                rows(bench).iter().position(|id| Some(*id) == focused)
            };
            let key = |bench: &mut Bench, key: NamedKey, code: Code| {
                let ran = press(bench, Key::Named(key), code);
                (at(bench), ran)
            };
            let mut stops = Vec::new();
            for _ in 0..40 {
                stops.extend(key(&mut bench, NamedKey::Tab, Code::Tab).0);
            }
            stops.dedup();
            assert_eq!(stops, [0], "one stop");
            while at(&bench).is_none() {
                key(&mut bench, NamedKey::Tab, Code::Tab);
            }
            let down = key(&mut bench, NamedKey::ArrowDown, Code::ArrowDown);
            assert_eq!(down, (Some(1), vec![]));
            let show = |on: bool| run("first.show", json!({ "on": on }));
            let enter = key(&mut bench, NamedKey::Enter, Code::Enter);
            assert_eq!(enter, (Some(1), vec![show(true)]));
            let up = key(&mut bench, NamedKey::ArrowUp, Code::ArrowUp);
            assert_eq!(up, (Some(0), vec![]));
            let first = rows(&bench).first().copied().expect("a row");
            assert_eq!(click(&mut bench, first), [show(false)]);
        }

        /// a text half typed outlives another value and other settings of its field,
        /// which show when the edit ends, and holds a change of the tab's shape, for which nothing
        /// wakes the program: each end of an edit is a round.
        #[test]
        fn a_half_typed_text_outlives_a_change_of_the_tab() {
            let mut bench = shelves(json!({ "text": "old" }));
            half_typed(&mut bench, "first.name", "half");
            let field = area(&bench, "first.name");
            let changed = json!({ "text": "given", "mark": 1 });
            command(&mut bench, "first.set", changed);
            assert_eq!(text_of(&bench, "first.name"), "half");
            assert_eq!(bench.harness.focused_widget_id(), Some(field));
            press(&mut bench, Key::Named(NamedKey::Escape), Code::Escape);
            assert_eq!(text_of(&bench, "first.name"), "given");

            half_typed(&mut bench, "first.name", "again");
            command(&mut bench, "first.set", json!({ "line": true }));
            assert_eq!(text_of(&bench, "first.name"), "again");
            assert_eq!((lined(&bench), wakes(&bench)), (false, None));
            let ran = press(&mut bench, Key::Named(NamedKey::Tab), Code::Tab);
            assert_eq!(ran, [name(json!(1), "again")]);
            assert!(lined(&bench), "the line comes");
        }

        /// after Enter in a field, whose command builds the tab anew, Tab goes on from it.
        #[test]
        fn tab_goes_on_from_a_field_enter_left_in_the_settings() {
            let mut bench = shelves(json!({ "adds": true }));
            half_typed(&mut bench, "first.name", "one");
            let old = area(&bench, "first.name");
            let ran = press(&mut bench, Key::Named(NamedKey::Enter), Code::Enter);
            assert_eq!(ran, [name(Value::Null, "one")]);
            assert_ne!(area(&bench, "first.name"), old, "built anew");
            assert_eq!(bench.harness.focused_widget_id(), None);
            // Scrolled away from it, the tab built anew again stays where it is.
            lower(&mut bench, 130.0);
            bench.harness.mouse_move((360.0, 100.0));
            bench.harness.mouse_wheel(Vec2::new(0.0, -10_000.0));
            let (old, end) = (area(&bench, "first.name"), place(&bench));
            command(&mut bench, "first.set", json!({ "line": false }));
            assert_ne!(area(&bench, "first.name"), old, "built anew");
            round(&mut bench);
            assert!(end > 0.0);
            assert_eq!(place(&bench), end, "the scroll stays");
            press(&mut bench, Key::Named(NamedKey::Tab), Code::Tab);
            let find = control(&bench, "first.find");
            assert_eq!(bench.harness.focused_widget_id(), Some(find));
        }

        /// an open list outlives a change of what is chosen and of the tab's shape, and
        /// a row pressed and let go in two rounds runs its command.
        #[test]
        fn an_open_list_outlives_a_change_of_the_tab() {
            let mut bench = shelves(json!({ "size": 0 }));
            let pick = list(&bench, 0);
            assert_eq!(click(&mut bench, pick), []);
            for change in [json!({ "size": 1 }), json!({ "line": true })] {
                command(&mut bench, "first.set", change);
                assert!(says(&mut bench, pick).1, "the list stays");
                assert_eq!((lined(&bench), wakes(&bench)), (false, Some(EVERY)));
            }
            let field = placed(&bench, pick);
            let row = (field.x0 + 40.0, field.y1 + 16.0).into();
            let mut ran = pressed(&mut bench, row);
            ran.extend(let_go(&mut bench));
            assert_eq!(ran, [run("first.size", json!({ "size": 0 }))]);
            assert_eq!((lined(&bench), wakes(&bench)), (true, None));
        }

        /// after the body is built anew the focus is on the control it was on: the
        /// button Tab came to, the field a click came to, the list of the same command.
        #[test]
        fn the_focus_outlives_a_tab_built_anew() {
            let mut bench = shelves(json!({ "adds": true }));
            half_typed(&mut bench, "first.name", "one");
            let old = control(&bench, "first.find");
            let ran = press(&mut bench, Key::Named(NamedKey::Tab), Code::Tab);
            assert_eq!(ran, [name(Value::Null, "one")]);
            let find = control(&bench, "first.find");
            assert!(lined(&bench) && find != old, "built anew");
            assert_eq!(bench.harness.focused_widget_id(), Some(find));
            let ran = press(&mut bench, Key::Character(" ".into()), Code::Space);
            assert_eq!(ran, [run("first.find", json!({}))]);

            let mut bench = shelves(json!({ "adds": true, "fields": true, "more": "old" }));
            half_typed(&mut bench, "first.name", "one");
            let other = placed(&bench, control(&bench, "first.other")).center();
            assert_eq!(pressed(&mut bench, other), [name(Value::Null, "one")]);
            assert_eq!(let_go(&mut bench), []);
            assert!(lined(&bench), "the line comes after the release");
            let other = area(&bench, "first.other");
            assert_eq!(bench.harness.focused_widget_id(), Some(other));
            bench.harness.keyboard_type_chars("x");
            assert_eq!(text_of(&bench, "first.other"), "x");

            // A choice among segments as a list.
            for (choices, kind) in [(false, Bound::Pick), (true, Bound::Choice)] {
                let mut bench = shelves(json!({ "choices": choices }));
                let at = |bench: &Bench, at: usize| {
                    let mut all = (bench.state.bound.iter()).filter(|(_, bound)| *bound == kind);
                    all.nth(at).expect("it is there").0
                };
                let one = at(&bench, 0);
                assert!(bench.harness.render_root().focus_on(Some(one)));
                command(&mut bench, "first.set", json!({ "above": true }));
                let again = at(&bench, 1);
                assert_ne!(again, one, "built anew");
                assert_eq!(bench.harness.focused_widget_id(), Some(again), "{kind:?}");
            }
        }

        /// Tab goes on from a button that its own command turned gray, the tab built anew.
        #[test]
        fn a_gray_button_keeps_its_place() {
            let mut bench = shelves(json!({ "grays": true }));
            let old = control(&bench, "first.find");
            assert!(crate::frame::Focus::focus(&mut bench.harness, old));
            let ran = press(&mut bench, Key::Character(" ".into()), Code::Space);
            assert_eq!(ran, [run("first.find", json!({}))]);
            let find = control(&bench, "first.find");
            assert!(lined(&bench) && find != old, "built anew");
            assert_eq!(bench.harness.focused_widget_id(), None);
            press(&mut bench, Key::Named(NamedKey::Tab), Code::Tab);
            assert_eq!(bench.harness.focused_widget_id(), Some(list(&bench, 0)));
        }

        /// The first's tab with the other field, which asks for the focus, put in the place of a line
        /// by a press on the button; it has the focus and its text "old" selected.
        fn opened() -> Bench {
            let mut bench = shelves(json!({ "opens": true, "focus": true, "more": "old" }));
            let find = control(&bench, "first.find");
            assert_eq!(click(&mut bench, find), [run("first.find", json!({}))]);
            assert_eq!(round(&mut bench), []);
            let other = area(&bench, "first.other");
            assert_eq!(bench.harness.focused_widget_id(), Some(other));
            bench
        }

        /// a field put in the place of a line by a press takes the focus with its text
        /// selected, so what is typed at once and Enter run its command with the new text alone.
        #[test]
        fn a_field_that_appears_takes_the_focus() {
            let mut bench = opened();
            bench.harness.keyboard_type_chars("new");
            assert_eq!(text_of(&bench, "first.other"), "new");
            let ran = press(&mut bench, Key::Named(NamedKey::Enter), Code::Enter);
            let settings = json!({ "mark": Value::Null, "more": "new" });
            assert_eq!(ran, [run("first.other", settings)]);
        }

        /// such a field takes the focus once: with the tab built anew around it the
        /// focus stays on the control Tab came to.
        #[test]
        fn a_field_that_stays_takes_no_focus() {
            let mut bench = opened();
            press(&mut bench, Key::Named(NamedKey::Tab), Code::Tab);
            let (old, field) = (list(&bench, 0), control(&bench, "first.other"));
            assert_eq!(bench.harness.focused_widget_id(), Some(old));
            command(&mut bench, "first.set", json!({ "line": true }));
            assert_ne!(control(&bench, "first.other"), field, "built anew");
            let again = list(&bench, 0);
            assert_eq!(bench.harness.focused_widget_id(), Some(again));
        }

        /// A field that moves to another row, the settings of its command alone telling the rows
        /// apart, takes the focus there too.
        #[test]
        fn a_field_that_moves_to_another_row_takes_the_focus() {
            let mut bench = shelves(json!({ "row": 2, "focus": true, "more": "old" }));
            for row in 0..2 {
                let open = run("first.find", json!({ "row": row }));
                let mut bound = bench.state.bound.iter();
                let button = bound.find(|(_, bound)| *bound == Bound::Run(open.clone()));
                let button = button.expect("the row's button").0;
                assert_eq!(click(&mut bench, button), [open]);
                let other = area(&bench, "first.other");
                assert_eq!(bench.harness.focused_widget_id(), Some(other), "row {row}");
            }
            bench.harness.keyboard_type_chars("new");
            let ran = press(&mut bench, Key::Named(NamedKey::Enter), Code::Enter);
            let settings = json!({ "row": 1, "more": "new" });
            assert_eq!(ran, [run("first.other", settings)]);
        }

        /// a text half typed in another field keeps the focus and itself.
        #[test]
        fn a_field_that_appears_leaves_a_half_typed_text() {
            let mut bench = shelves(json!({ "opens": true, "focus": true }));
            half_typed(&mut bench, "first.name", "half");
            let name = area(&bench, "first.name");
            command(&mut bench, "first.set", json!({ "fields": true }));
            assert_eq!(bench.harness.focused_widget_id(), Some(name));
            assert_eq!(text_of(&bench, "first.name"), "half");
        }

        /// a field that asks to be told of Enter is run by it with a new text and with
        /// the one shown, `true` at its key; the focus leaving it says nothing. One that does not
        /// ask runs nothing at Enter with the text shown.
        #[test]
        fn a_field_is_told_that_enter_ended_it() {
            let enters = |enters: bool, steps: &[(&str, NamedKey, Option<Invocation>)]| {
                let mut bench = shelves(json!({ "enters": enters }));
                for (text, key, ran) in steps {
                    let area = area(&bench, "first.name");
                    typed_in(&mut bench, area, text, *key, Modifiers::empty());
                    let wanted: Vec<_> = ran.iter().cloned().collect();
                    assert_eq!(round(&mut bench), wanted, "{text} {key:?} {enters}");
                }
            };
            let told = |text: &str| {
                let settings = json!({ "mark": Value::Null, "text": text, "entered": true });
                Some(run("first.name", settings))
            };
            let (enter, tab) = (NamedKey::Enter, NamedKey::Tab);
            let left = |text: &str| Some(name(Value::Null, text));
            enters(
                true,
                &[
                    ("one", enter, told("one")),
                    ("one", enter, told("one")),
                    ("two", tab, left("two")),
                ],
            );
            enters(false, &[("one", enter, left("one")), ("one", enter, None)]);
        }
    }




    #[test]
    fn a_list_opens_by_its_key_and_by_a_screen_reader() {
        use ifpdf_view_commands::{Chord, Key, Mods};
        use masonry::accesskit::Action;

        use super::takes_key;
        use crate::frame::Focus as _;
        use crate::testing::acme::{self, alt_down, ask, listed, state, told};
        use crate::testing::bench_at;

        let (registrar, _) = acme::registrar();
        let mut bench = bench_at("Acme", registrar, Arc::new(Stub), (900, 600), 1.0, None);
        bench.run("app.settings", json!({ "tab": acme::ID }));
        bench.ran();
        let row = listed(false);
        let mut settings = bench.settings().expect("it is open");
        let [typed, choice] = settings.with_list(&row.id, &row.settings)[..] else {
            panic!("a field and a choice");
        };
        settings.click(typed);
        settings.type_text("5");
        let (harness, shown) = settings.parts();
        let field = takes_key(shown, alt_down()).expect("the field in use");
        assert_eq!(takes_key(shown, Chord::new(Mods::NONE, Key::Down)), None);
        assert_eq!(state(harness, field), (false, true));
        harness.open_list(field);
        settings.settle_all();
        let (harness, shown) = settings.parts();
        assert_eq!(state(harness, field), (true, false), "the text is dropped");
        assert_eq!(takes_key(shown, alt_down()), None, "the list has the keys");
        settings.key(Key::Down);
        settings.key(Key::Enter);
        let (harness, shown) = settings.parts();
        assert_eq!(state(harness, field), (false, false));
        assert_eq!(takes_key(shown, alt_down()), None, "it is left");
        assert_eq!(bench.ran(), [row]);

        // The choice, its own key: Alt+Down opens, Escape closes, the focus stays.
        let choice = choice.widget();
        let mut settings = bench.settings().expect("it is open");
        let (harness, _) = settings.parts();
        assert!(harness.focus(choice));
        let alt = KeyboardEvent {
            code: Code::ArrowDown,
            key: masonry::core::keyboard::Key::Named(NamedKey::ArrowDown),
            modifiers: Modifiers::ALT,
            ..KeyboardEvent::default()
        };
        harness.process_text_event(TextEvent::Keyboard(alt));
        assert!(state(harness, choice).0);
        settings.key(Key::Escape);
        let (harness, _) = settings.parts();
        assert!(!state(harness, choice).0);
        assert_eq!(harness.focused_widget_id(), Some(choice));

        for field in [field, choice] {
            let (harness, _) = settings.parts();
            let steps = [
                (Action::Expand, true),
                (Action::Expand, true),
                (Action::Collapse, false),
                (Action::Click, true),
                (Action::Click, false),
            ];
            for (action, open) in steps {
                ask(harness, field, action);
                let takes = [!open, open, true];
                assert_eq!(told(harness, field), (Some(open), takes), "{action:?}");
            }
            settings.settle_all();
        }
        assert_eq!(bench.ran(), []);

        // The open list has every key but Quit's.
        let mut settings = bench.settings().expect("it is open");
        let (harness, _) = settings.parts();
        ask(harness, choice, Action::Expand);
        assert!(state(harness, choice).0);
        settings.key_event(acme::primary(Code::KeyQ, "q"));
        assert_eq!(bench.ran(), [Invocation::bare("app.quit")]);
    }
    /// The two parts of the tab Controls, Keyboard and Mouse, and the switch over them.
    mod parts {
        use masonry::accesskit::{NodeId, Role, Toggled, TreeId};

        use super::*;

        /// The switch's segments, Keyboard's first.
        fn halves(bench: &Bench) -> [WidgetId; 2] {
            let switch = bench
                .harness
                .get_widget_with_id(bench.state.switch().expect("shown"));
            let ids: Vec<_> = switch.children().iter().map(|half| half.id()).collect();
            ids.try_into().expect("two halves")
        }

        /// The tab Controls opened by `app.settings`, as a command asks for it.
        fn open(bench: &mut Bench, settings: serde_json::Value) {
            let asks = run("app.settings", settings);
            bench.shell.run(bench.window, asks);
            round(bench);
        }

        fn shows_mouse(bench: &Bench) -> bool {
            let rows = (bench.state.bound.iter()).any(|(_, bound)| *bound == Bound::Choice);
            assert_eq!(rows, bench.state.page.is_none(), "one part at a time");
            rows
        }

        fn heard(bench: &mut Bench, widget: WidgetId) -> (Role, String, Option<Toggled>) {
            bench.harness.redraw();
            let tree = bench.harness.access_tree();
            let node = (tree.state()).node_by_tree_local_id(NodeId::from(widget), TreeId::ROOT);
            let node = node.expect("an accessibility node");
            let label = node.data().label().unwrap_or_default().to_string();
            (node.data().role(), label, node.data().toggled())
        }

        /// the two rows of where files go, as the window shows them and a screen reader hears
        /// them: the words of the second follow the first at once, its chosen place does not change.
        #[test]
        fn the_words_of_the_second_row_of_files_follow_the_first() {
            /// The options of the two rows, and what each says: its words, whether it is chosen.
            type Rows = Vec<(Vec<WidgetId>, Vec<(String, bool)>)>;
            fn rows(bench: &mut Bench) -> Rows {
                let bound = bench.state.bound.iter();
                let choices = bound.filter(|(_, bound)| *bound == Bound::Choice);
                let choices: Vec<WidgetId> = choices.map(|(widget, _)| *widget).collect();
                let mut rows = Vec::new();
                for row in choices {
                    let label = heard(bench, row).1;
                    if !NAMES.iter().any(|name| label.starts_with(name)) {
                        continue;
                    }
                    let widget = bench.harness.get_widget_with_id(row);
                    let options: Vec<_> = widget.children().iter().map(|one| one.id()).collect();
                    let told = options.iter().map(|one| {
                        let (_, label, toggled) = heard(bench, *one);
                        (label, toggled == Some(Toggled::True))
                    });
                    let told = told.collect();
                    rows.push((options, told));
                }
                rows
            }
            const NAMES: [&str; 4] = [
                "Open Files",
                "Open Files from Other Programs",
                "Открывать файлы",
                "Открывать файлы из других программ",
            ];
            let mut bench = bench();
            open(&mut bench, json!({ "tab": "view" }));
            for (language, first, [same_tab, same_window]) in [
                (
                    "en",
                    ["In a New Tab", "In a New Window"],
                    ["In the Same Tab", "In the Same Window"],
                ),
                (
                    "ru",
                    ["В новой вкладке", "В новом окне"],
                    ["В той же вкладке", "В том же окне"],
                ),
            ] {
                let speaks = run("app.language", json!({ "language": language }));
                bench.shell.run(bench.window, speaks);
                for (outside, is_same) in [("new", false), ("same", true)] {
                    let goes = run("app.files.outside", json!({ "in": outside }));
                    bench.shell.run(bench.window, goes);
                    round(&mut bench);
                    for (at, same) in [(1, same_window), (0, same_tab)] {
                        let option = rows(&mut bench)[0].0[at];
                        click(&mut bench, option);
                        round(&mut bench);
                        let told: Vec<_> = rows(&mut bench).into_iter().map(|row| row.1).collect();
                        let named = |name: &str, on| (name.to_string(), on);
                        let meant = [
                            vec![named(first[0], at == 0), named(first[1], at == 1)],
                            vec![named(same, is_same), named(first[at], !is_same)],
                        ];
                        assert_eq!(told, meant, "{language}, {outside}, {at}");
                        let stored = bench.shell.session().files_outside().name();
                        assert_eq!(stored, outside);
                    }
                }
            }
        }

        /// The tab opens with Keyboard; each half takes the pointer, an arrow goes to the other, the
        /// switch keeps the focus as the part changes, and a screen reader hears the switch's name, both
        /// halves and the chosen one, in either language.
        #[test]
        fn the_switch_works_by_the_pointer_and_the_keys() {
            let mut bench = bench();
            open(&mut bench, json!({ "tab": "controls" }));
            assert!(!shows_mouse(&bench));
            let [keyboard, mouse] = halves(&bench);
            for (language, names) in [
                ("en", ["Controls", "Keyboard", "Mouse"]),
                ("ru", ["Управление", "Клавиатура", "Мышь"]),
            ] {
                let speaks = run("app.language", json!({ "language": language }));
                bench.shell.run(bench.window, speaks);
                round(&mut bench);
                let switch = bench.state.switch().expect("shown");
                let (role, name, _) = heard(&mut bench, switch);
                assert_eq!((role, name.as_str()), (Role::RadioGroup, names[0]));
                for (half, at) in [(keyboard, 1), (mouse, 2)] {
                    let chosen = if at == 1 {
                        Toggled::True
                    } else {
                        Toggled::False
                    };
                    let want = (Role::RadioButton, names[at].to_string(), Some(chosen));
                    assert_eq!(heard(&mut bench, half), want);
                }
            }
            assert_eq!(click(&mut bench, mouse), [], "no command runs");
            assert!(shows_mouse(&bench));
            assert_eq!(halves(&bench), [keyboard, mouse], "the switch stays");
            assert_eq!(heard(&mut bench, mouse).2, Some(Toggled::True));
            let switch = bench.state.switch();
            assert_eq!(bench.harness.focused_widget_id(), switch);
            for (key, code, shown) in [
                (NamedKey::ArrowLeft, Code::ArrowLeft, false),
                (NamedKey::ArrowRight, Code::ArrowRight, true),
            ] {
                press(&mut bench, Key::Named(key), code);
                assert_eq!(shows_mouse(&bench), shown, "{key:?}");
                assert_eq!(bench.harness.focused_widget_id(), switch);
            }
        }

        /// The part chosen stays over another tab and another language; `app.settings` by the
        /// list of the shortcuts, its old tab's id, brings Keyboard, by the tab's none.
        #[test]
        fn the_part_is_kept() {
            let mut bench = bench();
            open(&mut bench, json!({ "tab": "controls" }));
            let [_, mouse] = halves(&bench);
            click(&mut bench, mouse);
            for tab in ["view", "controls"] {
                open(&mut bench, json!({ "tab": tab }));
            }
            assert!(shows_mouse(&bench), "over a tab");
            open(&mut bench, json!({ "tab": "controls" }));
            assert!(shows_mouse(&bench), "asked for the tab");
            let speaks = run("app.language", json!({ "language": "ru" }));
            bench.shell.run(bench.window, speaks);
            round(&mut bench);
            assert!(shows_mouse(&bench), "another language");
            open(&mut bench, json!({ "tab": "shortcuts" }));
            assert!(!shows_mouse(&bench), "asked for the shortcuts");
            open(&mut bench, json!({ "tab": "view" }));
            open(&mut bench, json!({ "tab": "controls" }));
            assert!(!shows_mouse(&bench));
        }

        /// The switch ends an open box, though the change comes from elsewhere with the focus
        /// left where it was.
        #[test]
        fn a_part_shuts_the_box() {
            let mut bench = bench();
            open(&mut bench, json!({ "tab": "controls" }));
            let [_, mouse] = halves(&bench);
            click(&mut bench, mouse);
            let (icon, _) = (bench.state.bound.iter())
                .find(|(_, bound)| *bound == Bound::Explain)
                .cloned()
                .expect("the note's icon");
            click(&mut bench, icon);
            assert_eq!(bench.state.open, Some(icon));
            // The box, as the screen reader's tree has it.
            fn boxed(bench: &mut Bench) -> bool {
                bench.harness.redraw();
                let mut nodes = vec![bench.harness.access_tree().state().root()];
                while let Some(node) = nodes.pop() {
                    if node.data().role() == Role::Tooltip {
                        return true;
                    }
                    nodes.extend(node.children());
                }
                false
            }
            assert!(boxed(&mut bench));
            open(&mut bench, json!({ "tab": "shortcuts" }));
            assert!(!shows_mouse(&bench));
            assert_eq!(bench.state.open, None);
            assert!(!boxed(&mut bench));
        }
    }

    /// What a setting does, under its icon.
    mod explained {
        use ifpdf_view_commands::updates::{Commits, Desktop, Portal, Refusal};
        use ifpdf_view_commands::{Content, SettingNote, Text};
        use ifpdf_view_updates::Stop;
        use masonry::accesskit::{NodeId, TreeId};
        use masonry::kurbo::Rect;

        use super::*;
        use crate::widgets::explain::{Explain, NoteBox};

        /// The notes of a tab: what is under an icon, those of a whole list among them, and what
        /// stays in sight.
        #[derive(Default)]
        struct Notes {
            under: Vec<String>,
            of_list: Vec<String>,
            sight: Vec<String>,
        }

        fn collect(content: &Content, say: &dyn Fn(&Text) -> String, out: &mut Notes) {
            match content {
                Content::List(items) => items.iter().for_each(|item| collect(item, say, out)),
                Content::Setting { note, .. } => match note {
                    Some(SettingNote::InSight(note)) => out.sight.push(say(note)),
                    Some(SettingNote::About(note) | SettingNote::Shared(note)) => {
                        out.under.push(say(note));
                    }
                    None => {}
                },
                Content::Explained { text, about } => {
                    out.sight.push(say(text));
                    out.under.push(say(about));
                    out.of_list.push(say(about));
                }
                _ => {}
            }
        }

        /// The notes of the tab shown, each text once, no empty one.
        fn notes(bench: &Bench) -> Notes {
            let mut out = Notes::default();
            let (.., content) = bench.state.shown.as_ref().expect("a tab");
            let say = |text: &Text| content::text(bench.shell.texts(), text);
            collect(content, &say, &mut out);
            out.under.sort();
            out.under.dedup();
            out.sight.retain(|text| !text.is_empty());
            out
        }

        fn labels(widget: WidgetRef<'_, dyn Widget>, out: &mut Vec<String>) {
            if let Some(label) = widget.downcast::<Label>() {
                out.push(label.text().to_string());
            }
            for child in widget.children() {
                labels(child, out);
            }
        }

        /// The text and the place of the open box.
        fn shown(bench: &mut Bench) -> Option<(String, Rect)> {
            let icon = bench.state.open?;
            let open = |widget: WidgetMut<'_, dyn Widget>| {
                widget.ctx.get_attached_subwindow::<NoteBox>().is_some()
            };
            assert!(bench.harness.edit_widget_with_id(icon, open), "a box");
            let root = bench.harness.render_root().get_subwindow_root(1);
            let place = root.downcast::<NoteBox>().expect("the box").inner().place();
            let mut text = Vec::new();
            labels(root, &mut text);
            Some((text.concat(), place))
        }

        /// How many icons have their box open.
        fn boxes(bench: &mut Bench) -> usize {
            let open = |widget: WidgetMut<'_, dyn Widget>| {
                widget.ctx.get_attached_subwindow::<NoteBox>().is_some()
            };
            let all = icons(bench).into_iter();
            all.filter(|icon| bench.harness.edit_widget_with_id(*icon, open))
                .count()
        }

        /// `tab` shown; Controls on its mouse's part, whose icon is its note's.
        fn at(bench: &mut Bench, tab: SettingsTab) {
            let mouse = tab == SettingsTab::Controls;
            bench.shell.session_mut().set_controls_mouse(mouse);
            let widget = super::tab(bench, tab);
            click(bench, widget);
        }

        /// Every icon of the tab, in its order.
        fn icons(bench: &Bench) -> Vec<WidgetId> {
            fn find(widget: WidgetRef<'_, dyn Widget>, out: &mut Vec<WidgetId>) {
                if widget.downcast::<Explain>().is_some() {
                    out.push(widget.id());
                }
                for child in widget.children() {
                    find(child, out);
                }
            }
            let mut out = Vec::new();
            find(bench.harness.root_widget().as_dyn(), &mut out);
            out
        }

        fn place(bench: &Bench, widget: WidgetId) -> Rect {
            let widget = bench.harness.get_widget_with_id(widget);
            (widget.ctx().window_transform()).transform_rect_bbox(widget.ctx().border_box())
        }

        /// Escape as the application gives it: to the window first. Whether the window took it.
        fn escape(bench: &mut Bench) -> bool {
            let event = KeyboardEvent {
                state: KeyState::Down,
                key: Key::Named(NamedKey::Escape),
                code: Code::Escape,
                ..KeyboardEvent::default()
            };
            let Some(heard) = super::super::hears(&bench.state, &event) else {
                return false;
            };
            let ran = super::super::heard(&mut bench.harness, &mut bench.state, heard);
            assert_eq!(ran, None);
            round(bench);
            true
        }

        /// The pointer opens the box and closes it as it leaves; a click holds it until the next
        /// one; Escape closes it and is not the box's again; the box of another icon closes the one
        /// held, by a click or by the focus, so that Escape leaves none; the focus opens it and
        /// closes it as it leaves; the box is no more as the wheel turns or another tab shows.
        #[test]
        fn a_box_by_the_pointer_the_focus_and_a_click() {
            let mut bench = bench();
            let icon = icons(&bench)[0];
            let over = place(&bench, icon);
            let away = (5.0, over.y1);
            assert_eq!(shown(&mut bench), None);

            bench.harness.mouse_move(over.center());
            round(&mut bench);
            let (text, note) = shown(&mut bench).expect("over the icon");
            assert!(notes(&bench).under.contains(&text), "{text}");
            assert!(note.y0 >= over.y1, "{note:?} under {over:?}");
            assert_render_snapshot!(bench.harness, "settings_20_note");
            bench.harness.mouse_move(away);
            round(&mut bench);
            assert_eq!(shown(&mut bench), None, "the pointer left");

            assert_eq!(click(&mut bench, icon), []);
            bench.harness.mouse_move(away);
            round(&mut bench);
            assert_eq!(shown(&mut bench), Some((text.clone(), note)), "held");
            click(&mut bench, icon);
            assert_eq!(shown(&mut bench), None, "the next click");

            click(&mut bench, icon);
            assert!(shown(&mut bench).is_some());
            assert!(escape(&mut bench));
            assert_eq!(shown(&mut bench), None, "Escape");
            assert!(!escape(&mut bench), "with no box it is not the window's");

            // The box of the second icon stands under it and leaves the first free.
            let held = icons(&bench)[1];
            for by_click in [true, false] {
                if by_click {
                    click(&mut bench, held);
                } else {
                    for focus in [None, Some(held)] {
                        bench.harness.render_root().focus_on(focus);
                        bench.harness.mouse_move(away);
                        round(&mut bench);
                    }
                }
                assert_eq!((bench.state.open, boxes(&mut bench)), (Some(held), 1));
                bench.harness.mouse_move(over.center());
                round(&mut bench);
                assert_eq!((bench.state.open, boxes(&mut bench)), (Some(icon), 1));
                assert!(escape(&mut bench));
                assert_eq!((bench.state.open, boxes(&mut bench)), (None, 0));
            }
            bench.harness.mouse_move(away);
            round(&mut bench);

            for focus in [None, Some(icon)] {
                bench.harness.render_root().focus_on(focus);
                // What the harness has to do waits for an event.
                bench.harness.mouse_move(away);
                round(&mut bench);
            }
            assert_eq!(shown(&mut bench), Some((text, note)), "the focus");
            tab_key(&mut bench);
            round(&mut bench);
            assert_eq!(shown(&mut bench), None, "the focus left");

            click(&mut bench, icon);
            bench.harness.mouse_wheel(Vec2::new(0.0, -1.0));
            round(&mut bench);
            assert_eq!(shown(&mut bench), None, "the wheel");

            click(&mut bench, icon);
            let asks = run("app.settings", json!({ "tab": "memory" }));
            bench.shell.run(bench.window, asks);
            round(&mut bench);
            assert_eq!(bench.state.open, None, "another tab");
            assert!(!escape(&mut bench));
        }

        /// By Tab alone every note of the tab shown opens, whole in the window at its least size and
        /// off its icon; a screen reader hears it at the icon, by the icon's name, and at the
        /// control; with no box open what stays in sight is there and the notes are not. How many
        /// icons it has.
        pub(super) fn walk(bench: &mut Bench, name: &str) -> usize {
            let mut said = Vec::new();
            labels(bench.harness.root_widget().as_dyn(), &mut said);
            let Notes {
                mut under,
                of_list,
                sight,
            } = notes(bench);
            for text in &sight {
                assert!(said.contains(text), "not in sight: {text}");
            }
            for text in &under {
                assert!(!said.contains(text), "in sight: {text}");
            }
            let all = icons(bench);
            let window = Rect::from_origin_size((0.0, 0.0), size(bench.shell.session()));
            let mut met = Vec::new();
            for _ in 0..200 {
                if met.len() == all.len() {
                    break;
                }
                tab_key(bench);
                round(bench);
                let focused = bench.harness.focused_widget_id();
                let Some(icon) = focused.filter(|id| all.contains(id)) else {
                    assert_eq!(shown(bench), None);
                    continue;
                };
                let (text, note) = shown(bench).expect("the box of the focus");
                let over = place(bench, icon);
                assert!(window.contains_rect(over), "{over:?}: {text}");
                assert!(window.contains_rect(note), "{note:?}: {text}");
                assert!(
                    note.y0 >= over.y1 || note.y1 <= over.y0,
                    "{note:?} {over:?}"
                );
                let (own, others) = described(bench, &text, icon);
                assert_eq!(own.as_deref(), Some(name));
                assert_eq!(others.is_empty(), of_list.contains(&text), "{text}");
                assert!(others.iter().all(|name| !name.is_empty()), "{text}");
                under.retain(|note| *note != text);
                met.push(icon);
            }
            assert_eq!(met, all, "in the tab's order");
            assert_eq!(under, [""; 0], "not reached");
            met.len()
        }

        /// The name of `icon` for a screen reader, whose description is `text`, and the names of the
        /// others so described.
        fn described(
            bench: &mut Bench,
            text: &str,
            icon: WidgetId,
        ) -> (Option<String>, Vec<String>) {
            fn all(widget: WidgetRef<'_, dyn Widget>, out: &mut Vec<WidgetId>) {
                out.push(widget.id());
                for child in widget.children() {
                    all(child, out);
                }
            }
            let mut ids = Vec::new();
            all(bench.harness.root_widget().as_dyn(), &mut ids);
            bench.harness.redraw();
            let tree = bench.harness.access_tree();
            let (mut own, mut others) = (None, Vec::new());
            for id in ids {
                let node = (tree.state()).node_by_tree_local_id(NodeId::from(id), TreeId::ROOT);
                let Some(node) = node.filter(|node| node.description().as_deref() == Some(text))
                else {
                    continue;
                };
                match id == icon {
                    true => own = node.label(),
                    false => others.push(node.label().unwrap_or_default()),
                }
            }
            (own, others)
        }

        /// A system that installs the updates and is never asked to.
        struct System;

        impl Portal for System {
            fn installed(&self) -> Result<Commits, Refusal> {
                Err(Refusal::Absent)
            }

            fn update(&self, _: &Stop, _: &mut dyn FnMut(f64)) -> Result<(), Refusal> {
                Err(Refusal::Absent)
            }

            fn start(&self) -> Result<(), Refusal> {
                Err(Refusal::Absent)
            }
        }

        /// Every tab of View in both languages, Memory with no limit and Display Size by the ruler,
        /// Updates of a copy that installs by itself and of one the system installs.
        #[test]
        fn every_note_is_reached_by_tab() {
            for (language, name) in [
                ("en", "About this setting"),
                ("ru", "Пояснение к настройке"),
            ] {
                for tab in SettingsTab::ALL {
                    let mut bench = match tab {
                        SettingsTab::Methods => methods_bench(),
                        _ => bench_on(Some(test_display(96.0))),
                    };
                    let speaks = run("app.language", json!({ "language": language }));
                    bench.shell.run(bench.window, speaks);
                    round(&mut bench);
                    if tab == SettingsTab::View && language == "en" {
                        measure(&mut bench);
                    }
                    at(&mut bench, tab);
                    let icons = walk(&mut bench, name);
                    let bare = [SettingsTab::Extensions, SettingsTab::Toolbar].contains(&tab);
                    assert_eq!(icons == 0, bare, "{tab:?}");
                }
                let system = Desktop {
                    portal: Arc::new(System),
                    id: "test.view".to_string(),
                };
                for portal in [None, Some(system)] {
                    let mut bench = bench();
                    bench.shell.set_updates(super::offered::updates(portal));
                    let speaks = run("app.language", json!({ "language": language }));
                    bench.shell.run(bench.window, speaks);
                    round(&mut bench);
                    at(&mut bench, SettingsTab::Updates);
                    assert_eq!(bench.state.tab, SettingsTab::Updates);
                    assert_eq!(walk(&mut bench, name), 1);
                }
            }
        }
    }
}
