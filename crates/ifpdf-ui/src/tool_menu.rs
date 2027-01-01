//! A tool's menu: a subwindow attached to
//! the frame's root, its root spanning the window, transparent outside the menu's columns, so
//! every pointer event outside them lands on it and goes no further, as the color picker's:
//! a press there closes the menu and does nothing else, a
//! scroll does nothing. Its columns are the bar's dropdown's ([`Column`]): the menu, and its open
//! submenu beside the submenu's row; [`place`] puts them in the window. A row is marked on hover
//! and a submenu's row opens it; a click on a row runs it. Up and Down move the mark, Right and
//! Left go into and out of the submenu, Enter runs, Escape closes (the submenu first); other
//! keys do nothing. It takes the focus once its subwindow is in (the frame's `menu_focus`) and closes when
//! the window loses it. Its action is [`Closed`], once.
//!
//! The menu of a text field is one too, attached to the text: it takes no focus and sets the
//! text's back at a press, gets its keys from the text ([`ToolMenu::lent_key`]) and tells it how it
//! closed. That of the help page is attached to the page, which has no keys to lend: it takes
//! the focus by [`Shown`] and gives it back to who had it. That of a row in a window that keeps the
//! menu itself takes it so too, and says [`Closed`] as a tool's.

use crate::given::Given;
use crate::look::size::GAP_SMALL;
use masonry::accesskit::{Action, Node, Role};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, KeyboardEvent, LayoutCtx, MeasureCtx, NewWidget,
    PaintCtx, PointerButton, PointerButtonEvent, PointerEvent, PropertiesMut, PropertiesRef,
    RegisterCtx, Subwindow, TextEvent, Update, UpdateCtx, Widget, WidgetId, WidgetMut,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size};
use masonry::layout::{LenReq, Length};
use tracing::{Span, trace_span};

use super::menu_bar::{self, BarMenu, Column, Nav, NavKey, Row, Step};
use super::text_edit::TextEdit;

/// How far the columns stay inside the window's edges.
const MARGIN: f64 = GAP_SMALL;
/// How far a submenu's column stands over its menu's, and above its row's top, as the bar's.
const OVERLAP: f64 = GAP_SMALL;

/// The menu closed: with the run of the row picked, none at Escape, at a press outside it or
/// when the window lost the focus.
#[derive(Clone, Debug, PartialEq)]
pub struct Closed(pub Option<Given>);

/// The menu of the help page, or of a row, is in the window: it is to have the focus now, which no widget can take
/// for itself while it is added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown;

/// What tells a page that its menu is over, with what the row picked gives back or none: the page is
/// of the program above, which alone knows it.
pub(crate) type Over = fn(WidgetMut<'_, dyn Widget>, Option<Given>);

/// What a menu is of, where it is no tool's.
#[derive(Clone, Copy, Debug)]
enum Of {
    /// A field, which keeps the focus.
    Field(WidgetId),
    /// The help page, the widget with the focus before, and how the page is told.
    Page(WidgetId, Option<WidgetId>, Over),
    /// A row of a window that keeps the menu itself.
    Row,
}

/// Where the menu's column and its submenu's stand in a window of `window`'s size:
/// under the box `of`, its left edge at the box's; where it has no room below, above the box; moved to
/// end [`MARGIN`] inside the window. A click's box has no size. `sub`: the submenu's size and its row's top in the menu; it
/// stands right of the menu, [`OVERLAP`] over it, its top [`OVERLAP`] above the row's; where it
/// has no room there, left of the menu; moved up to end [`MARGIN`] inside the window.
pub(crate) fn place(
    menu: Size,
    sub: Option<(Size, f64)>,
    of: Rect,
    window: Size,
) -> (Point, Option<Point>) {
    let inside = |from: f64, length: f64, room: f64| from.min(room - MARGIN - length).max(MARGIN);
    let y = if of.y1 + menu.height > window.height - MARGIN {
        of.y0 - menu.height
    } else {
        of.y1
    };
    let menu_at = Point::new(
        inside(of.x0, menu.width, window.width),
        inside(y, menu.height, window.height),
    );
    let sub_at = sub.map(|(size, row)| {
        let right = menu_at.x + menu.width - OVERLAP;
        let x = if right + size.width > window.width - MARGIN {
            menu_at.x - size.width + OVERLAP
        } else {
            right
        };
        let y = menu_at.y + row - OVERLAP;
        Point::new(x.max(MARGIN), inside(y, size.height, window.height))
    });
    (menu_at, sub_at)
}

/// The open menu: its rows as one bar's menu, the mark, its columns.
pub struct ToolMenu {
    menus: Vec<BarMenu>,
    nav: Nav,
    /// The box it opened at, in the window.
    at: Rect,
    columns: Vec<Column>,
    /// The row of the menu whose submenu the second column shows.
    sub_of: Option<usize>,
    /// [`Closed`] given: nothing more.
    done: bool,
    /// A primary press began in a column: its release picks.
    pressed: bool,
    /// None: a tool's.
    of: Option<Of>,
}

impl ToolMenu {
    pub(crate) fn new(rows: Vec<Row>, at: Rect) -> ToolMenu {
        let mut menu = ToolMenu {
            menus: vec![BarMenu {
                title: String::new(),
                letter: None,
                rows,
            }],
            nav: Nav {
                open: Some(0),
                hot: Vec::new(),
            },
            at,
            columns: Vec::new(),
            sub_of: None,
            done: false,
            pressed: false,
            of: None,
        };
        menu.columns = menu.made();
        menu
    }

    /// What it is of, for a screen reader.
    pub fn named(mut self, name: String) -> ToolMenu {
        if let Some(menu) = self.menus.first_mut() {
            menu.title = name;
        }
        self
    }

    /// The menu of the text field `text`.
    pub(crate) fn of_text(rows: Vec<Row>, at: Point, text: WidgetId) -> ToolMenu {
        ToolMenu {
            of: Some(Of::Field(text)),
            ..ToolMenu::new(rows, Rect::from_origin_size(at, Size::ZERO))
        }
    }

    /// The menu of a row with the box `at`, in a window that keeps the menu itself.
    pub fn of_row(rows: Vec<Row>, at: Rect) -> ToolMenu {
        ToolMenu {
            of: Some(Of::Row),
            ..ToolMenu::new(rows, at)
        }
    }

    /// The menu of the help page `page`, told by `over` once it closes; `back` had the focus.
    pub fn of_page(
        rows: Vec<Row>,
        at: Point,
        page: WidgetId,
        back: Option<WidgetId>,
        over: Over,
    ) -> ToolMenu {
        ToolMenu {
            of: Some(Of::Page(page, back, over)),
            ..ToolMenu::new(rows, Rect::from_origin_size(at, Size::ZERO))
        }
    }

    /// The help page it is the menu of.
    pub fn page(&self) -> Option<WidgetId> {
        match self.of {
            Some(Of::Page(page, ..)) => Some(page),
            _ => None,
        }
    }

    /// A key of the text that has lent this menu its keys.
    pub(crate) fn lent_key(this: &mut WidgetMut<'_, Self>, key: &KeyboardEvent) {
        let run = match NavKey::of(key).and_then(|nav| this.widget.key(nav)) {
            Some(Step::Run(run)) => Some(run),
            Some(Step::Close) => None,
            Some(Step::Stay) => return Self::sync(this),
            None => return,
        };
        if let Some(Of::Field(text)) = this.widget.of.filter(|_| !this.widget.done) {
            this.widget.done = true;
            (this.ctx).mutate_later(text, |mut text| {
                TextEdit::menu_over(&mut text.downcast(), run);
            });
        }
    }

    fn rows(&self) -> &[Row] {
        self.menus.first().map_or(&[], |menu| &menu.rows)
    }

    /// The columns the mark asks for: the menu's, and its open submenu's.
    fn made(&mut self) -> Vec<Column> {
        let rows = self.menus.first().map_or(&[][..], |menu| &menu.rows[..]);
        let hot = self.nav.hot.first().copied();
        let sub = hot.and_then(|row| match rows.get(row) {
            Some(Row::Submenu { rows, .. }) => {
                let column = Column::menu(rows, self.nav.hot.get(1).copied(), None);
                Some((row, column))
            }
            _ => None,
        });
        self.sub_of = sub.as_ref().map(|(row, _)| *row);
        let told = sub.as_ref().map(|(row, sub)| (*row, sub.told().0));
        let menu = Column::menu(rows, hot, told);
        [menu].into_iter().chain(sub.map(|(_, sub)| sub)).collect()
    }

    /// Brings the columns to the mark: made again where the open submenu changes, else marked.
    fn sync(this: &mut WidgetMut<'_, Self>) {
        let menu = &mut *this.widget;
        let sub = match menu.nav.hot.first().and_then(|row| menu.rows().get(*row)) {
            Some(Row::Submenu { .. }) => menu.nav.hot.first().copied(),
            _ => None,
        };
        if sub == menu.sub_of && menu.columns.len() == 1 + usize::from(sub.is_some()) {
            for (index, column) in menu.columns.iter_mut().enumerate() {
                column.hot = menu.nav.hot.get(index).copied();
            }
            this.ctx.request_paint_only();
            this.ctx.request_accessibility_update();
            return;
        }
        let columns = menu.made();
        for column in std::mem::replace(&mut this.widget.columns, columns) {
            column.remove(&mut this.ctx);
        }
        this.ctx.children_changed();
        this.ctx.request_layout();
    }

    /// The path of the selectable row under a point of the window.
    fn path_at(&self, point: Point) -> Option<Vec<usize>> {
        if let (Some(sub), Some(of)) = (self.columns.get(1), self.sub_of)
            && let Some(row) = sub.row_at(point)
        {
            return Some(vec![of, row]);
        }
        let row = self.columns.first()?.row_at(point)?;
        Some(vec![row])
    }

    /// The columns' boxes in the window and the title of each one's marked row.
    #[cfg(any(test, feature = "testing"))]
    pub fn seen(&self) -> Vec<(masonry::kurbo::Rect, Option<String>)> {
        let title = |column: &Column| match column.hot.and_then(|row| column.rows.get(row)) {
            Some(Row::Run { title, .. } | Row::Submenu { title, .. }) => Some(title.clone()),
            _ => None,
        };
        let seen = |column: &Column| (column.rect(), title(column));
        self.columns.iter().map(seen).collect()
    }

    /// The lines of the first column, each lit or dimmed.
    #[cfg(any(test, feature = "testing"))]
    pub fn lines(&self) -> Vec<(&str, bool)> {
        let rows = self.columns.first().map(|column| &column.rows[..]);
        menu_bar::lit(rows.unwrap_or_default())
    }

    /// The middle of the row titled `title` in the window, in any column.
    #[cfg(any(test, feature = "testing"))]
    pub fn row_middle(&self, title: &str) -> Option<Point> {
        self.columns.iter().find_map(|column| {
            let row = column.rows.iter().position(|row| match row {
                Row::Run { title: t, .. } | Row::Submenu { title: t, .. } => t == title,
                _ => false,
            })?;
            let rect = column.rect();
            Some(Point::new(
                rect.center().x,
                rect.y0 + column.top(row)? + 12.0,
            ))
        })
    }

    fn inside(&self, point: Point) -> bool {
        self.columns
            .iter()
            .any(|column| column.rect().contains(point))
    }

    fn close(&mut self, ctx: &mut EventCtx<'_>, run: Option<Given>) {
        if !self.done {
            self.done = true;
            match self.of {
                Some(Of::Field(text)) => ctx.mutate_later(text, |mut text| {
                    TextEdit::menu_over(&mut text.downcast(), run);
                }),
                Some(Of::Page(page, back, over)) => {
                    if let Some(back) = back {
                        ctx.set_focus(back);
                    }
                    ctx.mutate_later(page, move |page| over(page, run));
                }
                Some(Of::Row) | None => ctx.submit_action::<Closed>(Closed(run)),
            }
        }
    }

    /// What a step of the mark asks: a run closes the menu, a change of the mark syncs it.
    fn step(&mut self, ctx: &mut EventCtx<'_>, step: Step) {
        match step {
            Step::Run(run) => self.close(ctx, Some(run)),
            Step::Close => self.close(ctx, None),
            Step::Stay => {
                let id = ctx.widget_id();
                ctx.mutate_later(id, |mut menu| Self::sync(&mut menu.downcast::<Self>()));
            }
        }
    }

    /// A key the menu takes; `None` for one it leaves.
    fn key(&mut self, key: NavKey) -> Option<Step> {
        let sub = self
            .nav
            .hot
            .first()
            .and_then(|row| match self.rows().get(*row) {
                Some(Row::Submenu { rows, .. }) => Some(rows),
                _ => None,
            });
        let into = sub.is_some_and(|rows| menu_bar::next(rows, None, 1).is_some());
        // One menu, no bar: Left and Right go nowhere but into and out of a submenu.
        let nowhere = match key {
            NavKey::Left => self.nav.hot.len() < 2,
            NavKey::Right => self.nav.hot.len() != 1 || !into,
            _ => false,
        };
        if nowhere {
            return Some(Step::Stay);
        }
        Some(self.nav.key(&self.menus, key))
    }
}

impl Widget for ToolMenu {
    type Action = Closed;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(PointerButtonEvent { button, state, .. }) => {
                let point = ctx.local_position(state.position);
                self.pressed = false;
                // A press elsewhere than on the focused widget takes the focus from it.
                if let Some(Of::Field(text)) = self.of {
                    ctx.set_focus(text);
                }
                if !self.inside(point) {
                    self.close(ctx, None);
                } else if *button == Some(PointerButton::Primary) {
                    self.pressed = true;
                }
            }
            PointerEvent::Move(update) => {
                let point = ctx.local_position(update.current.position);
                if let Some(path) = self.path_at(point)
                    && path != self.nav.hot
                {
                    // A submenu's row opens it, none of its rows marked.
                    self.nav.hot = path;
                    self.step(ctx, Step::Stay);
                }
            }
            PointerEvent::Up(PointerButtonEvent {
                button: None | Some(PointerButton::Primary),
                state,
                ..
            }) if std::mem::take(&mut self.pressed) => {
                if let Some(path) = self.path_at(ctx.local_position(state.position)) {
                    let step = self.nav.pick(&self.menus, &path);
                    self.step(ctx, step);
                }
            }
            PointerEvent::Cancel(..) => self.close(ctx, None),
            _ => {}
        }
        ctx.set_handled();
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        match event {
            TextEvent::Keyboard(key) if key.state.is_down() => {
                // As the bar's menus: what an open one does not use does nothing.
                ctx.set_handled();
                if let Some(step) = NavKey::of(key).and_then(|nav| self.key(nav)) {
                    self.step(ctx, step);
                }
            }
            TextEvent::WindowFocusChange(false) => self.close(ctx, None),
            _ => {}
        }
    }

    /// A screen reader's press of a row picks it, as the pointer's does.
    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        let row = |column: usize| self.columns.get(column)?.row_of(ctx.target());
        let path = match (row(0), row(1), self.sub_of) {
            (Some(row), ..) => Some(vec![row]),
            (None, Some(row), Some(of)) => Some(vec![of, row]),
            _ => None,
        };
        if event.action == Action::Click
            && let Some(path) = path
        {
            let step = self.nav.pick(&self.menus, &path);
            self.step(ctx, step);
            ctx.set_handled();
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, event: &Update) {
        if matches!(event, Update::WidgetAdded) && matches!(self.of, Some(Of::Page(..) | Of::Row)) {
            ctx.submit_untyped_action(Box::new(Shown));
        }
    }

    fn accepts_focus(&self) -> bool {
        !matches!(self.of, Some(Of::Field(_)))
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for column in &mut self.columns {
            column.register(ctx);
        }
    }

    /// The window's size: the root spans the window, as the picker's.
    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match len_req {
            LenReq::FitContent(space) => space,
            _ => ctx.context_size().length(axis).unwrap_or(Length::ZERO),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        for column in &mut self.columns {
            column.size(ctx);
        }
        let menu = self
            .columns
            .first()
            .map(|c| c.rect().size())
            .unwrap_or_default();
        let sub = match (self.columns.get(1), self.sub_of) {
            (Some(sub), Some(of)) => {
                let top = (self.columns.first()).and_then(|c| c.top(of));
                let top = top.unwrap_or_default();
                Some((sub.rect().size(), top))
            }
            _ => None,
        };
        let (menu_at, sub_at) = place(menu, sub, self.at, size);
        if let Some(first) = self.columns.first_mut() {
            first.origin = menu_at;
        }
        if let (Some(second), Some(at)) = (self.columns.get_mut(1), sub_at) {
            second.origin = at;
        }
        for column in &mut self.columns {
            column.place(ctx);
        }
    }

    fn paint(&mut self, _ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        for column in &self.columns {
            column.paint(painter);
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Menu
    }

    /// Its rows, those of an open submenu under the row that opens it, and the marked one. Its box is
    /// the menu's: the widget spans the window, and the toolkit gave the node that box before this.
    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        if let Some(menu) = self.menus.first() {
            node.set_label(menu.title.clone());
        }
        if let Some(column) = self.columns.first() {
            let own = column.rect();
            node.set_bounds(masonry::accesskit::Rect::new(
                own.x0, own.y0, own.x1, own.y1,
            ));
            let (ids, rows) = column.told();
            node.set_size_of_set(rows);
            node.set_children(ids);
        }
        let last = self.nav.hot.len().checked_sub(1);
        let hot = last.and_then(|at| self.columns.get(at)?.option(*self.nav.hot.get(at)?));
        if let Some(hot) = hot {
            node.set_active_descendant(hot.into());
        }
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
        trace_span!("ToolMenu", id = id.trace())
    }
}

/// The root spans the window: every event lands on it, nothing to capture.
impl Subwindow for ToolMenu {
    fn capture_pointer_event(
        &mut self,
        _ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        _event: &PointerEvent,
    ) {
    }
}

/// A new menu's widget.
pub fn new(rows: Vec<Row>, at: Rect, name: String) -> NewWidget<ToolMenu> {
    NewWidget::new(ToolMenu::new(rows, at).named(name))
}

#[cfg(test)]
mod tests {
    use masonry_testing::{TestHarness, TestHarnessParams};

    use crate::testing::properties;

    use super::*;

    /// the menu and its submenu placed in a window of 1200 × 750, a
    /// 200 × 172 menu whose fourth row (the edge and three rows of 24) opens a 120 × 200 submenu.
    #[test]
    fn the_menus_place() {
        let window = Size::new(1200.0, 750.0);
        let (menu, sub) = (Size::new(200.0, 172.0), Size::new(120.0, 200.0));
        let row = 4.0 + 3.0 * 24.0;
        let at = |x: f64, y: f64| place(menu, Some((sub, row)), Rect::new(x, y, x, y), window);
        // Room everywhere: the menu at the point, the submenu right of it, 72 below its top.
        let (m, s) = at(100.0, 100.0);
        let s = s.expect("a submenu");
        assert_eq!(m, Point::new(100.0, 100.0));
        assert!(s.x >= m.x + menu.width - OVERLAP, "{s:?}");
        assert_eq!(s.y, m.y + 72.0);
        // At the right edge: the menu moved to end at 1196, the submenu left of it.
        let (m, s) = at(1150.0, 100.0);
        let s = s.expect("a submenu");
        assert_eq!(m.x + menu.width, 1196.0);
        assert!(s.x < m.x, "{s:?} {m:?}");
        // At the bottom: the menu above the point, the submenu moved up to end at 746.
        let (m, s) = at(100.0, 700.0);
        let s = s.expect("a submenu");
        assert_eq!(m.y, 528.0);
        assert_eq!(s.y + sub.height, 746.0);
        // A thing with a height, 24: the menu under it, over it at the bottom, and by the top
        // under it again; its submenu goes with it.
        let of = |y: f64| {
            place(
                menu,
                Some((sub, row)),
                Rect::new(100.0, y, 300.0, y + 24.0),
                window,
            )
        };
        for (y, top) in [(100.0, 124.0), (700.0, 528.0), (0.0, 24.0), (550.0, 574.0)] {
            let (m, s) = of(y);
            assert_eq!(m, Point::new(100.0, top), "a thing at {y}");
            assert_eq!(s.expect("a submenu").x, 300.0 - OVERLAP);
        }
        assert_eq!(of(551.0).0.y, 551.0 - menu.height, "no room under it");
    }

    /// a screen reader's box of the menu is the menu's own, not the window's, over which the
    /// widget lies to take every press; its rows lie inside.
    #[test]
    fn the_box_of_the_menu_is_its_own() {
        let row = |title: &str| Row::Gray {
            title: title.to_string(),
            note: String::new(),
        };
        let at = Rect::new(400.0, 300.0, 500.0, 324.0);
        let menu = new(vec![row("One"), row("Two")], at, "Ink".to_string());
        let mut params = TestHarnessParams::default();
        params.window_size = (1200, 750).into();
        let mut harness = TestHarness::create_with(properties(), menu, params);
        harness.redraw();
        let own = harness.root_widget().inner().columns[0].rect();
        let mut nodes = vec![harness.access_tree().state().root()];
        let menu = loop {
            let node = nodes.pop().expect("the menu's node");
            if node.role() == Role::Menu {
                break node;
            }
            nodes.extend(node.children());
        };
        let boxed = |at: Option<masonry::accesskit::Rect>| {
            let at = at.expect("a box");
            Rect::new(at.x0, at.y0, at.x1, at.y1)
        };
        assert_eq!(boxed(menu.bounding_box()), own);
        assert_eq!(
            own.origin(),
            Point::new(400.0, 324.0),
            "under what it is of"
        );
        let rows: Vec<_> = (menu.children())
            .map(|row| boxed(row.bounding_box()))
            .collect();
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter().all(|row| own.contains_rect(*row)),
            "{rows:?} in {own:?}"
        );
    }
}
