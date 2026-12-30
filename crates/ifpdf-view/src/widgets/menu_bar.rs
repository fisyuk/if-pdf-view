//! The in-window menu bar, mounted on Linux: the menus'
//! titles in a row 28 high; the open menu drops down in a subwindow under its title, an open
//! submenu beside its item. F10 opens the first menu; Left and Right move along the bar or into
//! and out of a submenu, Up and Down along a menu, Enter runs or opens the item, Escape closes;
//! a click on a title opens or closes its menu, one outside the bar and the dropdown closes it.
//! While a menu is open the bar takes every key, so none reaches the registry. Where a text field of the
//! window has the focus ([`MenuBar::set_text`]) the bar leaves it there and borrows the text's keys, and
//! a press in the bar or its dropdown sets the focus back.
//! A picked item is the bar's action, [`Picked`].

use ifpdf_view_commands::{Chord, Icon, Invocation, Key, Mods, Shortcuts};
use masonry::accesskit::{Action, HasPopup, Node, NodeId, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, EventCtx, KeyboardEvent, LayoutCtx, MeasureCtx, MutateCtx, NewWidget,
    PaintCtx, PointerButton, PointerButtonEvent, PointerEvent, PropertiesMut, PropertiesRef,
    RegisterCtx, Subwindow, SubwindowId, SubwindowType, TextEvent, Widget, WidgetId, WidgetMut,
    WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Line, Point, Rect, RoundedRect, Size, Stroke, Vec2};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::peniko::Color;
use masonry::properties::ContentColor;
use masonry::widgets::Label;
use tracing::{Span, trace_span};

use crate::content::SECONDARY;
use crate::frame::{HAIRLINE, MENU_BAR};
use crate::menu::{Item, Menu, Platform, plain_title};
use crate::widgets::choice;
use crate::widgets::elided::Elided;
use crate::widgets::icon::{CURRENT, INK, path_of};
use crate::widgets::text_edit::TextEdit;

/// A title's room on each side, and the bar's left margin.
const TITLE_PAD: f64 = 10.0;
const BAR_LEFT: f64 = 4.0;
/// A dropdown's rows: an item's height, a separator's, the margin above and below the rows.
const ROW: f64 = 24.0;
const SEPARATOR: f64 = 9.0;
const EDGE: f64 = 4.0;
/// A dropdown row's room for the check mark at the left, the gap before the chord, the room
/// for the submenu's arrow at the right; a dropdown's least width.
const CHECK: f64 = 28.0;
const GAP: f64 = 32.0;
const ARROW: f64 = 24.0;
const MIN_WIDTH: f64 = 180.0;
/// A label's room past its text's width: it clips at its box, and a last letter may stand out.
const OVERHANG: f64 = 1.0;
/// A row's color square: its side, and the room it takes before the
/// title.
const SWATCH: f64 = 12.0;
const SWATCH_ROOM: f64 = SWATCH + 6.0;
/// A place's height, as a switch's segment; the room of the thumb of a list that scrolls, its
/// width at rest and its least length, as the drawers' (`widgets/scroll.rs`).
const PLACE: f64 = choice::HEIGHT;
const THUMB: f64 = 6.0;
const THUMB_INSET: f64 = 2.0;
const THUMB_LEAST: f64 = 24.0;
const BACK: Color = Color::from_rgb8(0x30, 0x30, 0x30);
const CHECK_MARK: Icon = Icon("M5 12L10 17L19 7");
const SUBMENU: Icon = Icon("M10 7L15 12L10 17");

/// A row of a menu as the bar draws it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Row {
    Run {
        title: String,
        /// The chord's text, empty if none.
        chord: String,
        checked: Option<bool>,
        run: Invocation,
        /// A square of this color before the title; none elsewhere.
        swatch: Option<Color>,
    },
    Submenu {
        title: String,
        rows: Vec<Row>,
    },
    /// A line that cannot be picked, gray, with why at its right.
    Gray {
        title: String,
        note: String,
    },
    Separator,
    /// The places of a tool's list: a row of them as a
    /// switch's, the `chosen` one marked; the field runs a click on one.
    Places {
        names: Vec<String>,
        chosen: usize,
    },
}

/// The titles of the lines of a menu that run something, and whether each is lit.
#[cfg(test)]
pub(crate) fn lit(rows: &[Row]) -> Vec<(&str, bool)> {
    let mut lines = Vec::new();
    for row in rows {
        match row {
            Row::Run { title, .. } => lines.push((title.as_str(), true)),
            Row::Gray { title, .. } => lines.push((title.as_str(), false)),
            _ => {}
        }
    }
    lines
}

/// A menu as the bar draws it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BarMenu {
    pub title: String,
    /// The letter that opens it with Alt, in lower case: the one its title marks.
    pub letter: Option<char>,
    pub rows: Vec<Row>,
}

/// The menu of `letters` that Alt and a key open: by the character `typed`;
/// only where that is outside ASCII and no menu has it, by the Latin letter at the key's `place`,
/// as [`crate::keys::letter`] tells one. A Latin letter counts as itself wherever its key is.
pub(crate) fn menu_of(letters: &[Option<char>], typed: &str, place: Key) -> Option<usize> {
    let of = |letter: &str| {
        let letter = letter.to_lowercase();
        let is = |own: &Option<char>| own.is_some_and(|own| own.to_string() == letter);
        letters.iter().position(is)
    };
    of(typed).or_else(|| (!typed.is_ascii()).then(|| of(&format!("{place:?}")))?)
}

/// The model's menus as the bar draws them: the menus' titles without the access key's mark,
/// the items' as they are, chords as `platform` writes them by the map `keys`; the system's items
/// are not the bar's.
pub(crate) fn bar_menus(menus: &[Menu], keys: &Shortcuts, platform: Platform) -> Vec<BarMenu> {
    menus
        .iter()
        .map(|menu| BarMenu {
            title: plain_title(&menu.title),
            letter: (menu.title.split_once('&'))
                .and_then(|(_, after)| after.chars().flat_map(char::to_lowercase).next()),
            rows: bar_rows(&menu.items, keys, platform),
        })
        .collect()
}

/// The model's items as a dropdown draws them (the bar's menus and the zoom field's list).
pub(crate) fn bar_rows(items: &[Item], keys: &Shortcuts, platform: Platform) -> Vec<Row> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Run {
                title,
                chord,
                enabled: false,
                ..
            } => Some(Row::Gray {
                title: title.clone(),
                note: chord
                    .map(|c| keys.chord_text(c, platform))
                    .unwrap_or_default(),
            }),
            Item::Run {
                title,
                run,
                chord,
                checked,
                ..
            } => Some(Row::Run {
                // As it is: no item title of the tables holds "&", and a file's may.
                title: title.clone(),
                chord: chord
                    .map(|c| keys.chord_text(c, platform))
                    .unwrap_or_default(),
                checked: *checked,
                run: run.clone(),
                swatch: None,
            }),
            Item::Submenu { title, items } => Some(Row::Submenu {
                title: title.clone(),
                rows: bar_rows(items, keys, platform),
            }),
            Item::Separator => Some(Row::Separator),
            Item::System(_) => None,
        })
        .collect()
}

/// Where the bar stands: the open menu and the hot row of it, then of its open submenu.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Nav {
    pub open: Option<usize>,
    pub hot: Vec<usize>,
}

/// What a key or a pick asks of the bar.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
    Stay,
    Close,
    Run(Invocation),
}

/// A key the bar takes while a menu is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NavKey {
    Left,
    Right,
    Up,
    Down,
    Enter,
    Escape,
}

impl NavKey {
    /// The one a chord is to an open menu.
    pub(crate) fn of(chord: Chord) -> Option<NavKey> {
        Some(match chord.key {
            _ if chord.mods != Mods::NONE => return None,
            Key::Left => NavKey::Left,
            Key::Right => NavKey::Right,
            Key::Up => NavKey::Up,
            Key::Down => NavKey::Down,
            Key::Enter => NavKey::Enter,
            Key::Escape => NavKey::Escape,
            _ => return None,
        })
    }
}

fn selectable(row: &Row) -> bool {
    !matches!(row, Row::Separator | Row::Gray { .. } | Row::Places { .. })
}

fn row_height(row: &Row) -> f64 {
    match row {
        Row::Separator => SEPARATOR,
        Row::Places { .. } => PLACE + 2.0 * EDGE,
        _ => ROW,
    }
}

/// The next selectable row from `from` by `by` (1 or −1), round the end; from none, the first
/// or the last.
pub(crate) fn next(rows: &[Row], from: Option<usize>, by: isize) -> Option<usize> {
    let n = rows.len() as isize;
    let mut at = match from {
        Some(index) => index as isize,
        None if by > 0 => -1,
        None => n,
    };
    for _ in 0..n {
        at = (at + by).rem_euclid(n);
        if rows.get(at as usize).is_some_and(selectable) {
            return Some(at as usize);
        }
    }
    None
}

impl Nav {
    fn open(&mut self, menu: usize) {
        self.open = Some(menu);
        self.hot.clear();
    }

    fn close(&mut self) {
        *self = Nav::default();
    }

    /// A key while a menu is open.
    pub(crate) fn key(&mut self, menus: &[BarMenu], key: NavKey) -> Step {
        let Some(open) = self.open else {
            return Step::Stay;
        };
        let Some(menu) = menus.get(open) else {
            return Step::Close;
        };
        let rows = &menu.rows;
        let sub = match self.hot.first().and_then(|hot| rows.get(*hot)) {
            Some(Row::Submenu { rows, .. }) => Some(rows),
            _ => None,
        };
        match key {
            NavKey::Escape if self.hot.len() == 2 => {
                self.hot.pop();
            }
            NavKey::Escape => return Step::Close,
            NavKey::Up | NavKey::Down => {
                let by = if key == NavKey::Down { 1 } else { -1 };
                match (self.hot.as_mut_slice(), sub) {
                    ([_, sub_hot], Some(sub)) => {
                        if let Some(row) = next(sub, Some(*sub_hot), by) {
                            *sub_hot = row;
                        }
                    }
                    _ => {
                        if let Some(row) = next(rows, self.hot.first().copied(), by) {
                            self.hot = vec![row];
                        }
                    }
                }
            }
            NavKey::Right => match (self.hot.len(), sub.and_then(|sub| next(sub, None, 1))) {
                (1, Some(row)) => self.hot.push(row),
                _ => self.open((open + 1) % menus.len()),
            },
            NavKey::Left if self.hot.len() == 2 => {
                self.hot.pop();
            }
            NavKey::Left => self.open((open + menus.len() - 1) % menus.len()),
            NavKey::Enter => {
                let path = self.hot.clone();
                return self.pick(menus, &path);
            }
        }
        Step::Stay
    }

    /// A row picked by its path in the open menu: an item runs and the bar closes; a submenu
    /// opens with its first row hot.
    pub(crate) fn pick(&mut self, menus: &[BarMenu], path: &[usize]) -> Step {
        let Some(rows) = self.open.and_then(|open| menus.get(open)).map(|m| &m.rows) else {
            return Step::Close;
        };
        let row = match path {
            [i] => rows.get(*i),
            [i, j] => match rows.get(*i) {
                Some(Row::Submenu { rows, .. }) => rows.get(*j),
                _ => None,
            },
            _ => None,
        };
        match row {
            Some(Row::Run { run, .. }) => {
                let run = run.clone();
                self.close();
                Step::Run(run)
            }
            Some(Row::Submenu { rows, .. }) if path.len() == 1 => {
                self.hot = path.to_vec();
                self.hot.extend(next(rows, None, 1));
                Step::Stay
            }
            _ => Step::Stay,
        }
    }
}

/// An item picked from the bar.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picked(pub Invocation);

/// The bar: the titles of the menus, the state of the open one.
pub(crate) struct MenuBar {
    menus: Vec<BarMenu>,
    nav: Nav,
    titles: Vec<WidgetPod<Label>>,
    /// Each title's cell: its left edge and its width.
    cells: Vec<(f64, f64)>,
    /// The text field of the window with the focus, as last told, and the one whose keys the open menu
    /// has.
    text: Option<WidgetId>,
    borrowed: Option<WidgetId>,
}

impl MenuBar {
    /// Whether the keys of a text field serve an open menu, so that the bar is not to take the focus.
    pub(crate) fn borrows(&self) -> bool {
        self.text.is_some()
    }

    /// Whether a menu of it is open.
    pub(crate) fn is_open(&self) -> bool {
        self.nav.open.is_some()
    }
}

/// What the bar needs of the context it opens its dropdown from: an event's or a mutation's.
trait Popup {
    fn dropdown(&self) -> Option<SubwindowId>;
    fn remove_dropdown(&mut self, id: SubwindowId);
    fn create_dropdown(&mut self, dropdown: NewWidget<Dropdown>, at: Point);
    fn in_window(&self, point: Point) -> Point;
    fn own(&self) -> (WidgetId, Size);
    fn repaint(&mut self);
    /// Lends the bar the keys of the text field `text`, or gives them back.
    fn borrow(&mut self, text: WidgetId, on: bool);
    fn run(&mut self, picked: Picked);
}

macro_rules! popup {
    ($ctx:ty) => {
        impl Popup for $ctx {
            fn dropdown(&self) -> Option<SubwindowId> {
                self.get_attached_subwindow::<Dropdown>()
            }

            fn remove_dropdown(&mut self, id: SubwindowId) {
                self.remove_subwindow(id);
            }

            fn create_dropdown(&mut self, dropdown: NewWidget<Dropdown>, at: Point) {
                self.create_attached_subwindow(SubwindowType::Other, dropdown, at);
            }

            fn in_window(&self, point: Point) -> Point {
                self.to_window(point)
            }

            fn own(&self) -> (WidgetId, Size) {
                (self.widget_id(), self.border_box().size())
            }

            fn repaint(&mut self) {
                self.request_paint_only();
            }

            fn borrow(&mut self, text: WidgetId, on: bool) {
                let bar = self.widget_id();
                self.mutate_later(text, move |mut text| {
                    let mut text = text.downcast::<TextEdit>();
                    match on {
                        true => TextEdit::lend(&mut text, bar),
                        false => TextEdit::given_back(&mut text, bar),
                    }
                });
            }

            fn run(&mut self, picked: Picked) {
                self.submit_action::<Picked>(picked);
            }
        }
    };
}

popup!(EventCtx<'_>);
popup!(MutateCtx<'_>);

impl MenuBar {
    pub(crate) fn new() -> Self {
        MenuBar {
            menus: Vec::new(),
            nav: Nav::default(),
            titles: Vec::new(),
            cells: Vec::new(),
            text: None,
            borrowed: None,
        }
    }

    /// The menu titled `title`, open or not.
    #[cfg(test)]
    pub(crate) fn menu(&self, title: &str) -> Option<&BarMenu> {
        self.menus.iter().find(|menu| menu.title == title)
    }

    /// The text field of the window that has the focus now. A menu that has the keys of another closes.
    pub(crate) fn set_text(this: &mut WidgetMut<'_, Self>, text: Option<WidgetId>) {
        this.widget.text = text;
        if this.widget.borrowed.is_some_and(|own| Some(own) != text) {
            Self::close(this);
        }
    }

    /// The title of the open menu.
    #[cfg(test)]
    pub(crate) fn open_menu(&self) -> Option<&str> {
        let menu = self.nav.open.and_then(|open| self.menus.get(open))?;
        Some(&menu.title)
    }

    /// Brings the bar to the menus; an open dropdown follows them.
    pub(crate) fn set_menus(this: &mut WidgetMut<'_, Self>, menus: Vec<BarMenu>) {
        if this.widget.menus == menus {
            return;
        }
        let titles = |menus: &[BarMenu]| menus.iter().map(|m| m.title.clone()).collect::<Vec<_>>();
        if titles(&this.widget.menus) != titles(&menus) {
            for title in std::mem::take(&mut this.widget.titles) {
                this.ctx.remove_child(title);
            }
            this.widget.titles = menus
                .iter()
                .map(|menu| NewWidget::new(Label::new(menu.title.clone())).to_pod())
                .collect();
            this.ctx.children_changed();
            this.widget.nav.close();
        }
        this.widget.menus = menus;
        Self::sync(this.widget, &mut this.ctx);
    }

    /// Opens the menu number `menu`: the first by F10 that a focused widget passed on to the frame,
    /// any by Alt and its letter.
    pub(crate) fn open(this: &mut WidgetMut<'_, Self>, menu: usize) {
        if menu < this.widget.menus.len() {
            this.widget.nav.open(menu);
        }
        Self::sync(this.widget, &mut this.ctx);
    }

    fn pick(this: &mut WidgetMut<'_, Self>, path: &[usize]) {
        let bar = &mut *this.widget;
        let step = bar.nav.pick(&bar.menus, path);
        if let Step::Run(run) = step {
            this.ctx.submit_action::<Picked>(Picked(run));
        }
        Self::sync(this.widget, &mut this.ctx);
    }

    pub(crate) fn close(this: &mut WidgetMut<'_, Self>) {
        this.widget.nav.close();
        Self::sync(this.widget, &mut this.ctx);
    }

    /// A key of the text field whose keys the open menu has.
    pub(crate) fn lent_key(this: &mut WidgetMut<'_, Self>, key: &KeyboardEvent) {
        if let Some((chord, _)) = crate::keys::of(key)
            && this.widget.nav.open.is_some()
        {
            this.widget.key(&mut this.ctx, chord);
        }
    }

    /// A key while a menu is open: F10 closes it.
    fn key(&mut self, ctx: &mut impl Popup, chord: Chord) {
        let step = match NavKey::of(chord) {
            Some(key) => self.nav.key(&self.menus, key),
            None if chord == Chord::new(Mods::NONE, Key::F10) => Step::Close,
            None => return,
        };
        match step {
            Step::Stay => {}
            Step::Close => self.nav.close(),
            Step::Run(run) => ctx.run(Picked(run)),
        }
        self.sync(ctx);
    }

    /// Brings the dropdown to the state: none while closed, else the open menu's; and the keys of the
    /// text field in use with it.
    fn sync(&mut self, ctx: &mut impl Popup) {
        let wanted = self.text.filter(|_| self.nav.open.is_some());
        if self.borrowed != wanted {
            if let Some(text) = self.borrowed {
                ctx.borrow(text, false);
            }
            if let Some(text) = wanted {
                ctx.borrow(text, true);
            }
            self.borrowed = wanted;
        }
        if let Some(id) = ctx.dropdown() {
            ctx.remove_dropdown(id);
        }
        if let Some(open) = self.nav.open
            && let Some(menu) = self.menus.get(open)
        {
            let (x, _) = self.cells.get(open).copied().unwrap_or((BAR_LEFT, 0.0));
            let (id, size) = ctx.own();
            let bar = Rect::from_origin_size(ctx.in_window(Point::ZERO), size);
            let mut dropdown = Dropdown::new(id, &menu.rows, &self.nav.hot, bar);
            dropdown.text = self.borrowed;
            let at = ctx.in_window(Point::new(x, MENU_BAR));
            ctx.create_dropdown(NewWidget::new(dropdown), at);
        }
        ctx.repaint();
    }

    fn cell_at(&self, x: f64) -> Option<usize> {
        self.cells
            .iter()
            .position(|(left, width)| x >= *left && x < left + width)
    }
}

/// A child's natural size: its width as wide as its content, its height for that width.
macro_rules! natural {
    ($ctx:expr, $pod:expr) => {{
        let width = $ctx
            .compute_length(
                $pod,
                LenDef::MaxContent,
                LayoutSize::NONE,
                Axis::Horizontal,
                None,
            )
            .get();
        let height = $ctx
            .compute_length(
                $pod,
                LenDef::MaxContent,
                LayoutSize::NONE,
                Axis::Vertical,
                Some(width.px()),
            )
            .get();
        Size::new(width, height)
    }};
}

/// A context that measures a label at its natural size: a measure's or a layout's.
pub(crate) trait Natural {
    fn natural(&mut self, pod: &mut WidgetPod<impl Widget>) -> Size;
}

impl Natural for MeasureCtx<'_> {
    fn natural(&mut self, pod: &mut WidgetPod<impl Widget>) -> Size {
        natural!(self, pod)
    }
}

impl Natural for LayoutCtx<'_> {
    fn natural(&mut self, pod: &mut WidgetPod<impl Widget>) -> Size {
        natural!(self, pod)
    }
}

impl Widget for MenuBar {
    type Action = Picked;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(PointerButtonEvent {
                button: Some(PointerButton::Primary),
                state,
                ..
            }) => {
                if let Some(cell) = self.cell_at(ctx.local_position(state.position).x) {
                    if self.nav.open == Some(cell) {
                        self.nav.close();
                    } else {
                        self.nav.open(cell);
                        if self.text.is_none() {
                            ctx.request_focus();
                        }
                    }
                    // A press elsewhere than on the focused widget takes the focus from it.
                    if let Some(text) = self.text {
                        ctx.set_focus(text);
                    }
                    self.sync(ctx);
                    ctx.set_handled();
                }
            }
            PointerEvent::Move(update) if self.nav.open.is_some() => {
                let x = ctx.local_position(update.current.position).x;
                if let Some(cell) = self.cell_at(x)
                    && self.nav.open != Some(cell)
                {
                    self.nav.open(cell);
                    self.sync(ctx);
                }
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
        match event {
            TextEvent::Keyboard(key) => {
                let Some((chord, _)) = crate::keys::of(key) else {
                    return;
                };
                // An open menu has all keys: what it does not use does nothing.
                if self.nav.open.is_some() {
                    ctx.set_handled();
                    self.key(ctx, chord);
                } else if chord == Chord::new(Mods::NONE, Key::F10) {
                    if !self.menus.is_empty() {
                        self.nav.open(0);
                        ctx.request_focus();
                    }
                    self.sync(ctx);
                    ctx.set_handled();
                }
            }
            TextEvent::WindowFocusChange(false) if self.nav.open.is_some() => {
                self.nav.close();
                self.sync(ctx);
            }
            _ => {}
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for title in &mut self.titles {
            ctx.register_child(title);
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
        match (axis, len_req) {
            (_, LenReq::FitContent(space)) => space,
            (Axis::Vertical, _) => MENU_BAR.px(),
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        self.cells.clear();
        let mut x = BAR_LEFT;
        for title in &mut self.titles {
            let natural = natural!(ctx, title);
            ctx.run_layout(title, natural);
            let y = ((size.height - natural.height) / 2.0).round();
            ctx.place_child(title, Point::new(x + TITLE_PAD, y));
            let width = natural.width + 2.0 * TITLE_PAD;
            self.cells.push((x, width));
            x += width;
        }
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let height = ctx.content_box().height();
        if let Some((x, width)) = self.nav.open.and_then(|open| self.cells.get(open)) {
            let cell = RoundedRect::new(*x, 3.0, x + width, height - 3.0, 4.0);
            painter.fill(cell, CURRENT).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::MenuBar
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        _node: &mut Node,
    ) {
    }

    fn children_ids(&self) -> ChildrenIds {
        self.titles.iter().map(|title| title.id()).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("MenuBar", id = id.trace())
    }
}

/// A row's title and chord in a dropdown.
type Labels = (Option<WidgetPod<Elided>>, Option<WidgetPod<Elided>>);

/// The widths of a row's title and note in `room`: their own where both fit; else the longer is
/// cut, and of two long ones each has half.
fn shared(room: f64, title: f64, note: f64) -> (f64, f64) {
    let gap = if note > 0.0 { GAP } else { 0.0 };
    let room = (room - gap).max(0.0);
    let half = room / 2.0;
    if title + note <= room {
        (title, note)
    } else if note <= half {
        (room - note, note)
    } else if title <= half {
        (title, room - title)
    } else {
        (half, half)
    }
}

/// A column of a dropdown: the open menu's rows, or its open submenu's; the zoom field's list.
pub(crate) struct Column {
    pub(crate) rows: Vec<Row>,
    pub(crate) hot: Option<usize>,
    /// Each row's title and chord; none for a separator.
    labels: Vec<Labels>,
    /// Each row's top in the column.
    tops: Vec<f64>,
    height: f64,
    pub(crate) origin: Point,
    width: f64,
    /// The names of a `Row::Places`, each place's box in the column once laid out, the one under
    /// the pointer.
    places: Vec<WidgetPod<Label>>,
    boxes: Vec<Rect>,
    pub(crate) place_hot: Option<usize>,
    /// The nodes of a field's list or of a menu for a screen reader ([`Choosable`]), each with its row;
    /// none of the bar's.
    options: Vec<(usize, WidgetPod<Choosable>)>,
    /// The least widths of the titles and of the notes: those of rows not shown.
    pub(crate) least: [f64; 2],
    /// How far the rows are scrolled up, and the most height shown; with none, all of it.
    offset: f64,
    pub(crate) view: Option<f64>,
    /// The most width: a text past it ends in "…"; with none, as wide as its widest row.
    pub(crate) most: Option<f64>,
}

impl Column {
    pub(crate) fn new(rows: &[Row], hot: Option<usize>) -> Column {
        Column::made(rows, hot, Elided::new)
    }

    /// A field's list, [`Column::most`] wide at most: a text it cuts shows itself whole under a
    /// resting pointer.
    pub(crate) fn list(rows: &[Row], hot: Option<usize>) -> Column {
        let mut column = Column::made(rows, hot, Elided::told);
        let mut place = 0;
        for (at, (row, (title, note))) in rows.iter().zip(&column.labels).enumerate() {
            let (name, checked, gray) = match row {
                Row::Run { title, checked, .. } => (title, *checked, false),
                Row::Gray { title, .. } => (title, None, true),
                _ => continue,
            };
            let option = Choosable {
                name: name.clone(),
                kind: Kind::Option(checked),
                gray,
                place,
                words: (title.iter().chain(note))
                    .map(|word| word.id().into())
                    .collect(),
            };
            column.options.push((at, NewWidget::new(option).to_pod()));
            place += 1;
        }
        column
    }

    /// A column of a menu that stands alone, its rows told to a screen reader. `sub`: the row
    /// whose submenu is open, and the nodes of that submenu's rows, told as this row's own.
    pub(crate) fn menu(
        rows: &[Row],
        hot: Option<usize>,
        sub: Option<(usize, Vec<NodeId>)>,
    ) -> Column {
        let mut column = Column::new(rows, hot);
        let mut place = 0;
        for (at, (row, (title, note))) in rows.iter().zip(&column.labels).enumerate() {
            let own = sub.as_ref().filter(|(of, _)| *of == at);
            let (name, kind) = match row {
                Row::Run { title, checked, .. } => (title.as_str(), Kind::Item(*checked)),
                Row::Gray { title, .. } => (title.as_str(), Kind::Item(None)),
                Row::Submenu { title, .. } => (title.as_str(), Kind::Submenu(own.is_some())),
                Row::Separator => ("", Kind::Line),
                Row::Places { .. } => continue,
            };
            let words = title.iter().chain(note).map(|word| word.id().into());
            let option = Choosable {
                name: name.to_string(),
                kind,
                gray: matches!(row, Row::Gray { .. }),
                place,
                words: words
                    .chain(own.iter().flat_map(|(_, sub)| sub.clone()))
                    .collect(),
            };
            column.options.push((at, NewWidget::new(option).to_pod()));
            place += usize::from(kind != Kind::Line);
        }
        column
    }

    /// The node of a row of a field's list.
    pub(crate) fn option(&self, row: usize) -> Option<WidgetId> {
        let option = self.options.iter().find(|(at, _)| *at == row);
        option.map(|(_, option)| option.id())
    }

    /// The row the node of this widget tells.
    pub(crate) fn row_of(&self, option: WidgetId) -> Option<usize> {
        let of = |(row, pod): &(usize, WidgetPod<Choosable>)| (pod.id() == option).then_some(*row);
        self.options.iter().find_map(of)
    }

    /// The nodes that stand right under a field's list, and how many of them are its rows: the words
    /// of a row are under its own.
    pub(crate) fn told(&self) -> (Vec<NodeId>, usize) {
        let options = self.options.iter().map(|(_, option)| option.id());
        let places = self.places.iter().map(WidgetPod::id);
        let ids = options.chain(places).map(NodeId::from).collect();
        (ids, self.options.len())
    }

    fn made(rows: &[Row], hot: Option<usize>, text: fn(String) -> Elided) -> Column {
        let label = |title: &str| Some(NewWidget::new(text(title.to_string())).to_pod());
        let labels = rows
            .iter()
            .map(|row| match row {
                Row::Run { title, chord, .. } => {
                    (label(title), label(chord).filter(|_| !chord.is_empty()))
                }
                Row::Submenu { title, .. } => (label(title), None),
                Row::Gray { title, note } => {
                    let gray = |words: &str| {
                        let label = text(words.to_string()).color(SECONDARY.with_alpha(0.6));
                        Some(NewWidget::new(label).to_pod())
                    };
                    (gray(title), gray(note))
                }
                Row::Separator | Row::Places { .. } => (None, None),
            })
            .collect();
        let places = rows.iter().find_map(|row| match row {
            Row::Places { names, chosen } => Some((names, *chosen)),
            _ => None,
        });
        let places = places.map_or_else(Vec::new, |(names, chosen)| {
            let place = |(index, name): (usize, &String)| {
                let color = if index == chosen {
                    choice::CHOSEN_TEXT
                } else {
                    choice::TEXT
                };
                let label = NewWidget::new(Label::new(name.clone()));
                label.with_props(ContentColor::new(color)).to_pod()
            };
            names.iter().enumerate().map(place).collect()
        });
        let mut tops = Vec::with_capacity(rows.len());
        let mut y = EDGE;
        for row in rows {
            tops.push(y);
            y += row_height(row);
        }
        Column {
            rows: rows.to_vec(),
            hot,
            labels,
            tops,
            height: y + EDGE,
            origin: Point::ZERO,
            width: MIN_WIDTH,
            places,
            boxes: Vec::new(),
            place_hot: None,
            options: Vec::new(),
            least: [0.0; 2],
            offset: 0.0,
            view: None,
            most: None,
        }
    }

    /// A row's top in the column; `None` past its rows.
    pub(crate) fn top(&self, row: usize) -> Option<f64> {
        self.tops.get(row).copied()
    }

    /// The room a row's title stands after: the check's, and a square's where the row has one.
    fn title_x(row: &Row) -> f64 {
        match row {
            Row::Run {
                swatch: Some(_), ..
            } => CHECK + SWATCH_ROOM,
            _ => CHECK,
        }
    }

    /// The height of all the rows, shown or not.
    pub(crate) fn tall(&self) -> f64 {
        self.height
    }

    /// The box as shown: no higher than `view`.
    pub(crate) fn rect(&self) -> Rect {
        let height = self.view.map_or(self.height, |view| view.min(self.height));
        Rect::from_origin_size(self.origin, Size::new(self.width, height))
    }

    /// A point of the box in the column's own coordinates, its rows scrolled.
    fn local(&self, point: Point) -> Option<Point> {
        let inside = self.rect().contains(point);
        inside.then(|| {
            Point::new(
                point.x - self.origin.x,
                point.y - self.origin.y + self.offset,
            )
        })
    }

    /// The selectable row under a point of the dropdown.
    pub(crate) fn row_at(&self, point: Point) -> Option<usize> {
        let y = self.local(point)?.y;
        self.rows
            .iter()
            .zip(&self.tops)
            .position(|(row, top)| selectable(row) && y >= *top && y < top + row_height(row))
    }

    /// A row's box, its rows scrolled.
    pub(crate) fn row_rect(&self, row: usize) -> Option<Rect> {
        let (top, kind) = (self.top(row)?, self.rows.get(row)?);
        let at = Point::new(self.origin.x, self.origin.y + top - self.offset);
        Some(Rect::from_origin_size(
            at,
            Size::new(self.width, row_height(kind)),
        ))
    }

    /// A place's box, as [`Column::row_rect`].
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn place_rect(&self, place: usize) -> Option<Rect> {
        let place = self.boxes.get(place)?;
        let at = Point::new(self.origin.x, self.origin.y - self.offset);
        Some(*place + at.to_vec2())
    }

    /// The place under a point of the list.
    pub(crate) fn place_at(&self, point: Point) -> Option<usize> {
        let point = self.local(point)?;
        self.boxes.iter().position(|place| place.contains(point))
    }

    /// How far the rows are scrolled up.
    pub(crate) fn offset(&self) -> f64 {
        self.offset
    }

    /// Scrolls the rows up by `offset`, as far as they go once laid out.
    pub(crate) fn set_offset(&mut self, offset: f64) {
        self.offset = offset;
    }

    /// How far the rows may be scrolled.
    fn range(&self) -> f64 {
        self.view.map_or(0.0, |view| (self.height - view).max(0.0))
    }

    /// Scrolls the rows up by `by`; whether they moved.
    pub(crate) fn scroll_by(&mut self, by: f64) -> bool {
        let offset = (self.offset + by).clamp(0.0, self.range());
        let moved = (offset - self.offset).abs() > 1e-9;
        self.offset = offset;
        moved
    }

    /// Scrolls the least that brings `row` whole into sight, the margin with it.
    pub(crate) fn reveal(&mut self, row: Option<usize>) {
        let (Some(view), Some(row)) = (self.view, row) else {
            return;
        };
        let (Some(top), Some(kind)) = (self.tops.get(row), self.rows.get(row)) else {
            return;
        };
        let (low, high) = (top - EDGE, top + row_height(kind) + EDGE);
        let offset = if low < self.offset {
            low
        } else if high > self.offset + view {
            high - view
        } else {
            self.offset
        };
        self.offset = offset.clamp(0.0, self.range());
    }

    /// The column's width from its labels, `most` at most.
    pub(crate) fn size(&mut self, ctx: &mut impl Natural) {
        let (mut titles, mut chords) = (0.0_f64, 0.0_f64);
        for ((title, chord), row) in self.labels.iter_mut().zip(&self.rows) {
            if let Some(title) = title {
                let room = Self::title_x(row) - CHECK;
                titles = titles.max(room + ctx.natural(title).width);
            }
            if let Some(chord) = chord {
                chords = chords.max(ctx.natural(chord).width);
            }
        }
        let (titles, chords) = (titles.max(self.least[0]), chords.max(self.least[1]));
        let chords = if chords > 0.0 { GAP + chords } else { 0.0 };
        // The places adjoin, each border over the last one's, 8 in from the box's sides.
        let mut places = 0.0;
        for place in &mut self.places {
            places += ctx.natural(place).width + 2.0 * choice::PAD - 1.0;
        }
        let places = if places > 0.0 {
            places + 1.0 + 16.0
        } else {
            0.0
        };
        self.width = (CHECK + titles + chords + ARROW)
            .max(MIN_WIDTH)
            .max(places)
            .ceil()
            .min(self.most.unwrap_or(f64::INFINITY));
    }

    /// Lays out and places the rows' labels.
    pub(crate) fn place(&mut self, ctx: &mut LayoutCtx<'_>) {
        let at = self
            .rows
            .iter()
            .position(|row| matches!(row, Row::Places { .. }));
        let at = at.and_then(|row| self.tops.get(row)).copied();
        self.boxes.clear();
        let mut x = 8.0;
        for place in &mut self.places {
            let natural = ctx.natural(place);
            ctx.run_layout(place, natural);
            let top = at.unwrap_or_default() + EDGE;
            let width = natural.width + 2.0 * choice::PAD;
            self.boxes.push(Rect::new(x, top, x + width, top + PLACE));
            let y = self.origin.y + top - self.offset + ((PLACE - natural.height) / 2.0).round();
            ctx.place_child(place, Point::new(self.origin.x + x + choice::PAD, y));
            x += width - 1.0;
        }
        let labels = self.labels.iter_mut().zip(&self.tops).zip(&self.rows);
        for (((title, chord), top), row) in labels {
            let top = self.origin.y + top - self.offset;
            let mut natural = |label: &mut Option<WidgetPod<Elided>>| {
                label
                    .as_mut()
                    .map_or(Size::ZERO, |label| ctx.natural(label))
            };
            let (words, note) = (natural(title), natural(chord));
            let room = self.width - Self::title_x(row) - ARROW;
            let (wide, noted) = shared(room, words.width, note.width);
            if let Some(title) = title {
                ctx.run_layout(title, Size::new(wide + OVERHANG, words.height));
                let y = top + ((ROW - words.height) / 2.0).round();
                let x = self.origin.x + Self::title_x(row);
                ctx.place_child(title, Point::new(x, y));
            }
            if let Some(chord) = chord {
                ctx.run_layout(chord, Size::new(noted + OVERHANG, note.height));
                let x = self.origin.x + self.width - ARROW - noted;
                let y = top + ((ROW - note.height) / 2.0).round();
                ctx.place_child(chord, Point::new(x, y));
            }
        }
        for at in 0..self.options.len() {
            let row = self
                .options
                .get(at)
                .and_then(|(row, _)| self.row_rect(*row));
            if let (Some(over), Some((_, option))) = (row, self.options.get_mut(at)) {
                ctx.run_layout(option, over.size());
                ctx.place_child(option, over.origin());
            }
        }
    }

    pub(crate) fn register(&mut self, ctx: &mut RegisterCtx<'_>) {
        for (title, chord) in &mut self.labels {
            if let Some(title) = title {
                ctx.register_child(title);
            }
            if let Some(chord) = chord {
                ctx.register_child(chord);
            }
        }
        for place in &mut self.places {
            ctx.register_child(place);
        }
        for (_, option) in &mut self.options {
            ctx.register_child(option);
        }
    }

    pub(crate) fn ids(&self, ids: &mut ChildrenIds) {
        for (title, chord) in &self.labels {
            ids.extend(title.iter().chain(chord).map(|label| label.id()));
        }
        ids.extend(self.places.iter().map(WidgetPod::id));
        ids.extend(self.options.iter().map(|(_, option)| option.id()));
    }

    /// Gives up every label, so that another column can take this one's place.
    pub(crate) fn remove(self, ctx: &mut MutateCtx<'_>) {
        let labels = self
            .labels
            .into_iter()
            .flat_map(|(title, chord)| title.into_iter().chain(chord));
        for label in labels {
            ctx.remove_child(label);
        }
        for place in self.places {
            ctx.remove_child(place);
        }
        for (_, option) in self.options {
            ctx.remove_child(option);
        }
    }

    /// Paints the column's box, its hot row, separators, check marks and submenus' arrows.
    pub(crate) fn paint(&self, painter: &mut Painter<'_>) {
        let mark = |painter: &mut Painter<'_>, icon: Icon, x: f64, y: f64| {
            if let Some(path) = path_of(icon) {
                let at = Affine::translate((x, y)) * Affine::scale(16.0 / 24.0);
                painter.stroke(at * path, &Stroke::new(1.5), INK).draw();
            }
        };
        let rect = self.rect();
        painter.fill(rect, BACK).draw();
        painter
            .stroke(rect.inflate(-0.5, -0.5), &Stroke::new(1.0), HAIRLINE)
            .draw();
        let (left, right) = (self.origin.x, self.origin.x + self.width);
        for (index, (row, top)) in self.rows.iter().zip(&self.tops).enumerate() {
            let top = self.origin.y + top - self.offset;
            match row {
                Row::Places { chosen, .. } => {
                    for (place, at) in self.boxes.iter().enumerate() {
                        let at = *at + Vec2::new(left, self.origin.y - self.offset);
                        if place == *chosen {
                            painter.fill(at, choice::CHOSEN).draw();
                        } else if self.place_hot == Some(place) {
                            painter.fill(at, choice::HOVER).draw();
                        }
                        let edge = at.inflate(-0.5, -0.5);
                        painter
                            .stroke(edge, &Stroke::new(1.0), choice::BORDER)
                            .draw();
                    }
                }
                Row::Separator => {
                    let y = (top + SEPARATOR / 2.0).floor() + 0.5;
                    let line = Line::new((left + 8.0, y), (right - 8.0, y));
                    painter.stroke(line, &Stroke::new(1.0), HAIRLINE).draw();
                }
                _ => {
                    if self.hot == Some(index) {
                        let back = RoundedRect::new(left + 4.0, top, right - 4.0, top + ROW, 4.0);
                        painter.fill(back, CURRENT).draw();
                    }
                    if let Row::Run {
                        checked: Some(true),
                        ..
                    } = row
                    {
                        mark(painter, CHECK_MARK, left + 8.0, top + 4.0);
                    }
                    if let Row::Submenu { .. } = row {
                        mark(painter, SUBMENU, right - ARROW + 2.0, top + 4.0);
                    }
                    if let Row::Run {
                        swatch: Some(color),
                        ..
                    } = row
                    {
                        let y = top + (ROW - SWATCH) / 2.0;
                        let square = Rect::new(left + CHECK, y, left + CHECK + SWATCH, y + SWATCH);
                        painter.fill(square, *color).draw();
                        let edge = square.inflate(-0.5, -0.5);
                        painter.stroke(edge, &Stroke::new(1.0), HAIRLINE).draw();
                    }
                }
            }
        }
        // A list higher than its box: a thumb at its right, as the drawers have at rest.
        if let Some(view) = self.view.filter(|view| *view < self.height) {
            let track = view - 2.0 * THUMB_INSET;
            let length = (track * view / self.height).max(THUMB_LEAST.min(track));
            let progress = self.offset / self.range();
            let top = self.origin.y + THUMB_INSET + progress * (track - length);
            let thumb = Rect::new(right - 2.0 - THUMB, top, right - 2.0, top + length);
            let thumb = thumb.to_rounded_rect(THUMB / 2.0);
            painter.fill(thumb, HAIRLINE).draw();
        }
    }
}

/// What a row's node is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// An option of a field's list: the one in effect, not the marked one; none where the row says
    /// neither.
    Option(Option<bool>),
    /// A menu's row, checked or not; none where it has no check.
    Item(Option<bool>),
    /// One that opens a submenu, and whether it is open.
    Submenu(bool),
    /// The line between two groups.
    Line,
}

/// The node of a row of a field's open list or of a menu, laid over it: it paints
/// nothing and takes no pointer, and what a screen reader asks of it goes to the list.
struct Choosable {
    name: String,
    kind: Kind,
    gray: bool,
    /// Its place among the options, from 0.
    place: usize,
    words: Vec<NodeId>,
}

impl Widget for Choosable {
    type Action = masonry::core::NoAction;

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn register_children(&mut self, _: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        _: Axis,
        _: LenReq,
        _: Option<Length>,
    ) -> Length {
        Length::ZERO
    }

    fn layout(&mut self, _: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, _: Size) {}

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        match self.kind {
            Kind::Option(_) => Role::ListBoxOption,
            Kind::Item(Some(_)) => Role::MenuItemCheckBox,
            Kind::Item(None) | Kind::Submenu(_) => Role::MenuItem,
            Kind::Line => Role::Splitter,
        }
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        if self.kind == Kind::Line {
            return;
        }
        node.set_label(self.name.clone());
        node.set_position_in_set(self.place);
        match self.gray {
            true => node.set_disabled(),
            false => node.add_action(Action::Click),
        }
        match self.kind {
            Kind::Option(Some(checked)) => node.set_selected(checked),
            Kind::Item(Some(checked)) => node.set_toggled(checked.into()),
            Kind::Submenu(open) => {
                node.set_has_popup(HasPopup::Menu);
                node.set_expanded(open);
            }
            _ => {}
        }
        node.set_children(self.words.clone());
        crate::widgets::listing::over(node);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Choosable", id = id.trace())
    }
}

/// The open menu under its title, and its open submenu beside the submenu's row.
pub(crate) struct Dropdown {
    bar: WidgetId,
    /// The bar's rectangle in the window: a press there is the bar's.
    bar_rect: Rect,
    columns: Vec<Column>,
    /// The row of the first column whose submenu the second shows.
    sub_of: Option<usize>,
    /// The text field whose keys the bar has: a press here leaves it the focus.
    text: Option<WidgetId>,
}

impl Dropdown {
    fn new(bar: WidgetId, rows: &[Row], hot: &[usize], bar_rect: Rect) -> Dropdown {
        let mut columns = vec![Column::new(rows, hot.first().copied())];
        let mut sub_of = None;
        if let [row, sub_hot] = hot
            && let Some(Row::Submenu { rows: sub, .. }) = rows.get(*row)
        {
            columns.push(Column::new(sub, Some(*sub_hot)));
            sub_of = Some(*row);
        }
        Dropdown {
            bar,
            bar_rect,
            columns,
            sub_of,
            text: None,
        }
    }

    /// The path of the selectable row under a point.
    fn path_at(&self, point: Point) -> Option<Vec<usize>> {
        if let (Some(sub), Some(of)) = (self.columns.get(1), self.sub_of)
            && let Some(row) = sub.row_at(point)
        {
            return Some(vec![of, row]);
        }
        let row = self
            .columns
            .first()
            .and_then(|column| column.row_at(point))?;
        Some(vec![row])
    }

    fn extent(&self) -> Rect {
        self.columns
            .iter()
            .fold(Rect::ZERO, |all, column| all.union(column.rect()))
    }
}

/// Sizes the columns from their labels and places the submenu's beside its row.
fn arrange(ctx: &mut impl Natural, dropdown: &mut Dropdown) {
    for column in &mut dropdown.columns {
        column.size(ctx);
    }
    if let (Some(of), [first, second]) = (dropdown.sub_of, dropdown.columns.as_mut_slice()) {
        let top = first.tops.get(of).copied().unwrap_or(EDGE);
        second.origin = Point::new(first.width - EDGE, top - EDGE);
    }
}

impl Widget for Dropdown {
    type Action = masonry::core::NoAction;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(_) => {
                if let Some(text) = self.text {
                    ctx.set_focus(text);
                }
            }
            PointerEvent::Move(update) => {
                let point = ctx.local_position(update.current.position);
                let mut changed = false;
                for column in &mut self.columns {
                    if let Some(row) = column.row_at(point)
                        && column.hot != Some(row)
                    {
                        column.hot = Some(row);
                        changed = true;
                    }
                }
                if changed {
                    ctx.request_paint_only();
                }
            }
            PointerEvent::Up(PointerButtonEvent {
                button: None | Some(PointerButton::Primary),
                state,
                ..
            }) => {
                if let Some(path) = self.path_at(ctx.local_position(state.position)) {
                    ctx.mutate_later(self.bar, move |mut bar| {
                        MenuBar::pick(&mut bar.downcast::<MenuBar>(), &path);
                    });
                    ctx.set_handled();
                }
            }
            _ => {}
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for column in &mut self.columns {
            column.register(ctx);
        }
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        arrange(ctx, self);
        let extent = self.extent();
        match axis {
            Axis::Horizontal => extent.x1.px(),
            Axis::Vertical => extent.y1.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {
        arrange(ctx, self);
        for column in &mut self.columns {
            column.place(ctx);
        }
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        for column in &self.columns {
            column.paint(painter);
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Menu
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        _node: &mut Node,
    ) {
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        for column in &self.columns {
            column.ids(&mut ids);
        }
        ids
    }

    fn as_subwindow(&mut self) -> Option<&mut dyn Subwindow> {
        Some(self)
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Dropdown", id = id.trace())
    }
}

impl Subwindow for Dropdown {
    /// A press outside the dropdown and the bar closes the bar.
    fn capture_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let close = match event {
            PointerEvent::Down(PointerButtonEvent { state, .. }) => {
                let point = ctx.local_position(state.position);
                let inside = self.columns.iter().any(|c| c.rect().contains(point));
                !inside && !self.bar_rect.contains(ctx.to_window(point))
            }
            PointerEvent::Cancel(..) => true,
            _ => false,
        };
        if close {
            ctx.mutate_later(self.bar, |mut bar| {
                MenuBar::close(&mut bar.downcast::<MenuBar>());
            });
        }
    }
}
