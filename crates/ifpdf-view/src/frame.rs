//! The frame of a window: the root widget and its refresh.
//! A column of the menu bar (28, Linux), the toolbar (40, when shown), the body and the status
//! line (24). The body: the drawer strip (40), the open drawer (its drawn width, its right 4
//! pixels the boundary), the center column
//!
//! and the side panel (its drawn width, its left 4 pixels the boundary). Drawn widths yield to
//! the window: the side panel first, down to 200, then the drawer, down to 160; the center
//! keeps 240. Each part is rebuilt only when its data changed; acting widgets are bound by id
//! to what they run. The toolbar is a widget of its own; a rebuild of its buttons leaves
//! the zoom field, its edit and its focus.
//! While the field, or a number field of a tool's settings, has the focus and no picker is
//! open,
//! [`takes_key`] gives the registry the Primary chords the field would type; [`run_taken`] runs the
//! field's typed text first. A field's text is run when its focus leaves as at Enter;
//! where that command makes the next field anew, the focus goes on
//! to the field at its place. While a pointer press holds a control of the drawer, the options bar
//! or the side panel, but one set in place (a graph's mark, the navigator), that part stays as
//! shown, so that the control acts at its release. A row, which acts on the press, runs after the
//! text of the field that press leaves. Where only a tool's lists changed, its fields
//! take them in place (`ZoomField::set_rows`): an open list with places stays open.
//!

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Instant;

use ifpdf_view_commands::log_rows::EVERY;
use ifpdf_view_commands::{
    Chord, Content, DRAWER_WIDTH, Graph, HELP_SHOW, Hands, INK_PICKER, Invocation, Key, KeyEvent,
    MARK_PICKER, Mods, Navigator, NavigatorAct, PAGE_GO, PanelPicture, PanelRows, SECTION_FOLD,
    SECTION_FULL, SIDE_WIDTH, SUBSTRATE_PICKER, SettingNote, Shortcuts, Takes, Texts, Thumbnails,
    ToolbarPlace, WINDOW_SECTION, WINDOW_WIDTH, ZOOM_SET,
};
use masonry::accesskit::{Action, ActionRequest, Node, Role, TreeId};
use masonry::core::keyboard::{Code, Key as Logical, KeyState};
use masonry::core::{
    AccessCtx, ActionCtx, ChildrenIds, CollectionWidget, ErasedAction, EventCtx, KeyboardEvent,
    LayoutCtx, MeasureCtx, NewWidget, PaintCtx, PointerEvent, PropertiesMut, PropertiesRef,
    QueryCtx, RegisterCtx, Subwindow, SubwindowType, TextEvent, Widget, WidgetId, WidgetMut,
    WidgetPod, WidgetRef, WidgetTag, find_widget_under_pointer,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use masonry::properties::types::CrossAxisAlignment;
use masonry::properties::{Gap, LineBreaking, Padding};
use masonry::theme::DEFAULT_GAP;
use masonry::widgets::{ButtonPress, Flex, Label, SizedBox};
use serde_json::json;
use tracing::{Span, trace_span};

use crate::content::{self, Bound};
use crate::menu::Platform;
use crate::open_picker::OpenPicker;
use crate::picker::PickerInput;
use crate::shell::{
    FrameShown, Input, MenuAt, PageShown, PanelShown, Shell, ToolbarEntry, UnitsShown,
};
use crate::view::{self, Tree};
use crate::widgets::amount::{Amount, AmountAct, Typed};
use crate::widgets::elided::Elided;
use crate::widgets::graph::{GraphAct, GraphView};
use crate::widgets::handle::{Dragged, Handle};
use crate::widgets::icon::{IconButton, Pressed};
use crate::widgets::ink_row::{Cells, Meter, PressedAgain, ROW, RowAct, SecondPress, hold_click};
use crate::widgets::menu_bar::{MenuBar, Picked, Row, bar_menus, bar_rows, menu_of};
use crate::widgets::navigator::{NavigatorView, ZoomSlider};
use crate::widgets::notice::{Notice, NoticeShown};
use crate::widgets::options::{Item, Options, Parts};
use crate::widgets::picker::Picker;
use crate::widgets::picture::PictureView;
use crate::widgets::rows::{Made, Rows};
use crate::widgets::scroll::{self, Scroll};
use crate::widgets::section;
use crate::widgets::sortable::{DropArea, Dropped};
use crate::widgets::swatch::{Swatch, SwatchPressed};
use crate::widgets::thumbnails::{Act, Grid};
use crate::widgets::tip::{Side, Tip};
use crate::widgets::tool_menu::{Closed, ToolMenu};
use crate::widgets::toolbar::{self, Toolbar};
use crate::widgets::zoom_field::{ZoomAct, ZoomField, opens_list, parse};

pub(crate) const MENU_BAR: f64 = 28.0;
pub(crate) const TOOLBAR: f64 = 40.0;
pub(crate) const STRIP: f64 = 40.0;
pub(crate) const OPTIONS: f64 = 32.0;
pub(crate) const STATUS: f64 = 24.0;
pub(crate) const BOUNDARY: f64 = 4.0;
/// Between the side panel's sections, and between a section's header and its content.
const SECTIONS: f64 = 4.0;
pub(crate) const CENTER_MIN: f64 = 240.0;
const DRAWER_MIN: f64 = 160.0;
const SIDE_MIN: f64 = 200.0;
/// The bars' background and the hairlines between the parts.
pub(crate) const BAR: Color = Color::from_rgb8(0x33, 0x33, 0x33);
pub(crate) const HAIRLINE: Color = Color::from_rgb8(0x4a, 0x4a, 0x4a);

pub(crate) const ROOT: WidgetTag<FrameRoot> = WidgetTag::named("frame");
pub(crate) const MENUS: WidgetTag<MenuBar> = WidgetTag::named("menu bar");
pub(crate) const TOOLBAR_ROW: WidgetTag<Toolbar> = WidgetTag::named("toolbar");
pub(crate) const ZOOM: WidgetTag<ZoomField> = WidgetTag::named("zoom");
pub(crate) const PAGE: WidgetTag<ZoomField> = WidgetTag::named("page number");
pub(crate) const STRIP_COLUMN: WidgetTag<Flex> = WidgetTag::named("strip");
pub(crate) const DRAWER: WidgetTag<Flex> = WidgetTag::named("drawer");
const DRAWER_SCROLL: WidgetTag<Scroll<Flex>> = WidgetTag::named("drawer scroll");
pub(crate) const OPTIONS_ROW: WidgetTag<Options> = WidgetTag::named("options");
pub(crate) const SIDE: WidgetTag<Flex> = WidgetTag::named("side");
pub(crate) const SIDE_SCROLL: WidgetTag<Scroll<Flex>> = WidgetTag::named("side scroll");
pub(crate) const NOTICE: WidgetTag<Notice> = WidgetTag::named("notice");
pub(crate) const STATUS_LINE: WidgetTag<Elided> = WidgetTag::named("status");
pub(crate) const CENTER: WidgetTag<Flex> = WidgetTag::named("center");

/// The drawn widths of the drawer and the side panel and the center column's width in a window
/// `width` wide: the stored widths, yielding to the window.
pub(crate) fn columns(width: f64, drawer: Option<f64>, side: Option<f64>) -> (f64, f64, f64) {
    let mut d = drawer.unwrap_or(0.0);
    let mut s = side.unwrap_or(0.0);
    let over = |d: f64, s: f64| STRIP + d + s + CENTER_MIN - width;
    if side.is_some() {
        s -= over(d, s).clamp(0.0, (s - SIDE_MIN).max(0.0));
    }
    if drawer.is_some() {
        d -= over(d, s).clamp(0.0, (d - DRAWER_MIN).max(0.0));
    }
    (d, s, (width - STRIP - d - s).max(0.0))
}

/// A panel's boundary while it is dragged. The width it gives is the frame's alone: the arrangement
/// has it at the release.
#[derive(Clone, Copy)]
struct Drag {
    /// The drawer's boundary, else the side panel's.
    drawer: bool,
    /// The drawn width at the press.
    from: f64,
    /// The pointer's x in the window at the press, and now.
    pressed: f64,
    at: f64,
}

impl Drag {
    /// The width at the pointer, held to the panel's bounds; none where the pointer is at the press.
    fn width(self) -> Option<f64> {
        let by = self.at - self.pressed;
        let (by, [_, least, most]) = if self.drawer {
            (by, DRAWER_WIDTH)
        } else {
            (-by, SIDE_WIDTH)
        };
        (by != 0.0).then(|| (self.from + by).clamp(least, most))
    }
}

/// The parts of the frame, each a child of the root.
pub(crate) struct FrameRoot {
    bar: Option<WidgetPod<MenuBar>>,
    toolbar: WidgetPod<Toolbar>,
    strip: WidgetPod<Flex>,
    /// Scrolls when its content outgrows the window, as the side panel.
    drawer: WidgetPod<Scroll<Flex>>,
    drawer_handle: WidgetPod<Handle>,
    /// The tool options bar in rows: as high as the
    /// center column and after it, so that its rows from the second on lie over the document.
    options: WidgetPod<Options>,
    /// The strip that tells of the document's file, over the document right under the last row of the
    /// options bar, whose height that bar tells.
    notice: WidgetPod<Notice>,
    notice_shown: bool,
    options_bottom: Rc<Cell<f64>>,
    center: WidgetPod<Flex>,
    side: WidgetPod<Scroll<Flex>>,
    side_handle: WidgetPod<Handle>,
    status: WidgetPod<Elided>,
    toolbar_shown: bool,
    /// The stored widths of the open drawer and of the side panel with a visible section.
    drawer_width: Option<f64>,
    side_width: Option<f64>,
    /// The boundary being dragged, shared with [`FrameState`]: Escape is the drag's then.
    drag: Rc<Cell<Option<Drag>>>,
    /// The drawn widths of the drawer and the side panel at the last layout, shared with
    /// [`FrameState`]: a boundary's drag starts from them and keeps them.
    drawn: Rc<Cell<(f64, f64)>>,
    /// The side panel in the window at the last layout, its left edge the boundary's: the
    /// color picker's place.
    side_rect: Rc<Cell<Rect>>,
    /// The widget of the drawer or the side panel a pointer was just let go on.
    released: Option<WidgetId>,
    /// The row whose click is held back until the field the press leaves has given its text,
    /// shared with [`FrameState`].
    clicked: Rc<Cell<Option<WidgetId>>>,
    /// Shared with [`FrameState`].
    second: Rc<SecondPress>,
    /// The document surface, and the center's place at the last layout.
    surface: WidgetId,
    center_at: Option<Point>,
    /// Where the surface was last told its free part begins ([`Surface::set_free_top`]).
    center_free: Option<f64>,
}

impl FrameRoot {
    /// Brings the parts' places to the arrangement; the layout stashes the hidden parts. A boundary
    /// being dragged stays at the pointer, unless its panel went away: that ends the drag.
    pub(crate) fn set(
        this: &mut WidgetMut<'_, Self>,
        toolbar: bool,
        drawer: Option<f64>,
        side: Option<f64>,
    ) {
        let w = &mut *this.widget;
        if (w.toolbar_shown, w.drawer_width, w.side_width) == (toolbar, drawer, side) {
            return;
        }
        w.toolbar_shown = toolbar;
        w.drawer_width = drawer;
        w.side_width = side;
        let gone = |drag: Drag| if drag.drawer { drawer } else { side }.is_none();
        if w.drag.get().is_some_and(gone) {
            w.drag.set(None);
        }
        this.ctx.request_layout();
    }

    /// Lays the strip over the document, or takes it away.
    fn set_notice(this: &mut WidgetMut<'_, Self>, shown: Option<&NoticeShown>) {
        this.widget.notice_shown = shown.is_some();
        if let Some(shown) = shown {
            Notice::set(&mut this.ctx.get_mut(&mut this.widget.notice), shown);
        }
        this.ctx.request_layout();
    }

    /// Ends the drag of a boundary, the width as before the press.
    fn stop_drag(this: &mut WidgetMut<'_, Self>) {
        if this.widget.drag.take().is_some() {
            this.ctx.request_layout();
        }
    }

    /// What the pointer does with a boundary, the drawer's or the side panel's; whether the drag
    /// ended with a width to keep. The drag then lasts until the window takes that width
    /// ([`input_of`]), for a refresh may come before.
    fn dragged(&self, ctx: &mut ActionCtx<'_>, drawer: bool, dragged: Dragged) -> bool {
        let drag = match (self.drag.get(), dragged) {
            (_, Dragged::Pressed(at)) => {
                let (d, s) = self.drawn.get();
                let from = if drawer { d } else { s };
                Some(Drag {
                    drawer,
                    from,
                    pressed: at,
                    at,
                })
            }
            (Some(drag), Dragged::Moved(at) | Dragged::Released(at)) => Some(Drag { at, ..drag }),
            _ => None,
        };
        let released = matches!(dragged, Dragged::Released(_));
        let drag = drag.filter(|drag| !released || drag.width().is_some());
        if self.drag.replace(drag).is_some() {
            ctx.request_layout();
        }
        released && drag.is_some()
    }

    /// The top of the body and the drawn widths, for a size: from the stored widths, but for that of
    /// a boundary being dragged.
    fn places(&self, size: Size) -> (f64, (f64, f64, f64)) {
        let mut top = 0.0;
        if self.bar.is_some() {
            top += MENU_BAR;
        }
        if self.toolbar_shown {
            top += TOOLBAR;
        }
        let (mut drawer, mut side) = (self.drawer_width, self.side_width);
        if let Some(drag) = self.drag.get()
            && let Some(width) = drag.width()
        {
            *(if drag.drawer { &mut drawer } else { &mut side }) = Some(width);
        }
        (top, columns(size.width, drawer, side))
    }
}

impl Widget for FrameRoot {
    type Action = PressedAgain;

    /// Keeps the widget of a column a pointer is let go on: its action comes right after.
    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        self.released = match event {
            PointerEvent::Up(up) => {
                let x = ctx.local_position(up.state.position).x;
                let (drawer, side) = self.drawn.get();
                let column = x < STRIP + drawer || x >= ctx.content_box().width() - side;
                let notice = self.notice_shown && self.notice.id() != ctx.target() && {
                    let y = ctx.local_position(up.state.position).y;
                    let top = self.places(ctx.content_box().size()).0 + self.options_bottom.get();
                    (top..top + OPTIONS).contains(&y)
                };
                (column || notice).then(|| ctx.target())
            }
            _ => None,
        };
    }

    /// A button of the drawer or the side panel clicked gives its focus up, so the keys stay
    /// with the document and do not scroll the column. A press by the keyboard or a
    /// screen reader keeps it: Tab into a column leaves the keys there.
    ///
    /// A row's click is held back and said again.
    ///
    /// A boundary's drag stays here until the release that leaves a new width.
    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        source: WidgetId,
    ) {
        if let Some(dragged) = action.downcast_ref::<Dragged>() {
            if !self.dragged(ctx, source == self.drawer_handle.id(), *dragged) {
                ctx.set_handled();
            }
            return;
        }
        let pressed = match action.downcast_ref::<Act>() {
            Some(Act::Go { cell, .. }) => Some(*cell),
            _ => action.is::<ButtonPress>().then_some(source),
        };
        if pressed.is_some() && self.released.take() == pressed && ctx.has_focus_target() {
            ctx.resign_focus();
        }
        hold_click(&self.clicked, ctx, action, source);
    }

    /// F10 that a focused widget of the frame passed on opens the bar and gives it the keys;
    /// with no widget focused the bar has them first (the focus fallback).
    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        if let (Some(bar), TextEvent::Keyboard(key)) = (&self.bar, event)
            && let Some((chord, _)) = crate::keys::of(key)
            && chord.mods == Mods::NONE
            && chord.key == Key::F10
        {
            ctx.set_focus(bar.id());
            ctx.mutate_later(bar.id(), |mut bar| {
                MenuBar::open(&mut bar.downcast::<MenuBar>(), 0);
            });
            ctx.set_handled();
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        if let Some(bar) = &mut self.bar {
            ctx.register_child(bar);
        }
        ctx.register_child(&mut self.toolbar);
        ctx.register_child(&mut self.strip);
        ctx.register_child(&mut self.drawer);
        ctx.register_child(&mut self.drawer_handle);
        ctx.register_child(&mut self.center);
        ctx.register_child(&mut self.options);
        ctx.register_child(&mut self.notice);
        ctx.register_child(&mut self.side);
        ctx.register_child(&mut self.side_handle);
        ctx.register_child(&mut self.status);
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
        let (top, (drawer, side, center)) = self.places(size);
        self.drawn.set((drawer, side));
        let body = (size.height - top - STATUS).max(0.0);
        ctx.set_stashed(&mut self.toolbar, !self.toolbar_shown);
        let no_drawer = self.drawer_width.is_none();
        ctx.set_stashed(&mut self.drawer, no_drawer);
        ctx.set_stashed(&mut self.drawer_handle, no_drawer);
        let no_side = self.side_width.is_none();
        ctx.set_stashed(&mut self.side, no_side);
        ctx.set_stashed(&mut self.side_handle, no_side);
        macro_rules! place {
            ($pod:expr, $rect:expr) => {{
                let rect: Rect = $rect;
                ctx.run_layout(&mut $pod, rect.size());
                ctx.place_child(&mut $pod, rect.origin());
            }};
        }
        if let Some(bar) = &mut self.bar {
            place!(*bar, Rect::new(0.0, 0.0, size.width, MENU_BAR));
        }
        if self.toolbar_shown {
            place!(self.toolbar, Rect::new(0.0, top - TOOLBAR, size.width, top));
        }
        place!(self.strip, Rect::new(0.0, top, STRIP, top + body));
        let mut x = STRIP;
        if self.drawer_width.is_some() {
            place!(
                self.drawer,
                Rect::new(x, top, x + drawer - BOUNDARY, top + body)
            );
            place!(
                self.drawer_handle,
                Rect::new(x + drawer - BOUNDARY, top, x + drawer, top + body)
            );
            x += drawer;
        }
        ctx.set_clip_path(Rect::new(0.0, 0.0, size.width, size.height));
        place!(
            self.center,
            Rect::new(x, top + OPTIONS, x + center, top + body.max(OPTIONS))
        );
        place!(
            self.options,
            Rect::new(x, top, x + center, top + body.max(OPTIONS))
        );
        ctx.set_stashed(&mut self.notice, !self.notice_shown);
        if self.notice_shown {
            let y = top + self.options_bottom.get();
            place!(self.notice, Rect::new(x, y, x + center, y + OPTIONS));
        }
        // The surface snaps the picture to its place in the window, and the toolkit paints no
        // widget that moved and kept its size.
        let at = Point::new(x, top + OPTIONS);
        if self
            .center_at
            .replace(at)
            .is_some_and(|before| before != at)
        {
            ctx.mutate_later(self.surface, |mut surface| surface.ctx.request_render());
        }
        // The surface was laid out before the bar, and places a tool's box under what lies over
        // it: it is told where that ends, and lays itself out anew when it changes.
        let strip = if self.notice_shown { OPTIONS } else { 0.0 };
        let free = (self.options_bottom.get() + strip - OPTIONS).max(0.0);
        if self.center_free.replace(free) != Some(free) {
            ctx.mutate_later(self.surface, move |mut surface| {
                crate::surface::Surface::set_free_top(&mut surface.downcast(), free);
            });
        }
        x += center;
        self.side_rect.set(if self.side_width.is_some() {
            Rect::new(x, top, x + side, top + body)
        } else {
            Rect::ZERO
        });
        if self.side_width.is_some() {
            place!(
                self.side_handle,
                Rect::new(x, top, x + BOUNDARY, top + body)
            );
            place!(
                self.side,
                Rect::new(x + BOUNDARY, top, x + side, top + body)
            );
        }
        place!(
            self.status,
            Rect::new(0.0, size.height - STATUS, size.width, size.height)
        );
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let size = ctx.content_box().size();
        let (top, (drawer, _, center)) = self.places(size);
        let bottom = size.height - STATUS;
        let hairline = |painter: &mut Painter<'_>, a: (f64, f64), b: (f64, f64)| {
            let line = Line::new(Point::new(a.0, a.1), Point::new(b.0, b.1));
            painter.stroke(line, &Stroke::new(1.0), HAIRLINE).draw();
        };
        if top > 0.0 {
            painter
                .fill(Rect::new(0.0, 0.0, size.width, top), BAR)
                .draw();
            hairline(painter, (0.0, top - 0.5), (size.width, top - 0.5));
        }
        painter
            .fill(Rect::new(0.0, bottom, size.width, size.height), BAR)
            .draw();
        hairline(painter, (0.0, bottom + 0.5), (size.width, bottom + 0.5));
        hairline(painter, (STRIP - 0.5, top), (STRIP - 0.5, bottom));
        let left = STRIP + drawer;
        painter
            .fill(Rect::new(left, top, left + center, top + OPTIONS), BAR)
            .draw();
        hairline(
            painter,
            (left, top + OPTIONS - 0.5),
            (left + center, top + OPTIONS - 0.5),
        );
    }

    fn as_subwindow(&mut self) -> Option<&mut dyn Subwindow> {
        Some(self)
    }

    fn find_widget_under_pointer<'c>(
        &'c self,
        ctx: QueryCtx<'c>,
        pos: Point,
    ) -> Option<WidgetRef<'c, dyn Widget>> {
        if self.second.hides() {
            return None;
        }
        find_widget_under_pointer(self, ctx, pos)
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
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
        if let Some(bar) = &self.bar {
            ids.push(bar.id());
        }
        for id in [
            self.toolbar.id(),
            self.strip.id(),
            self.drawer.id(),
            self.drawer_handle.id(),
            self.center.id(),
            // After the center: the toolkit asks its children for the pointer last to first, and
            // paints them first to last.
            self.options.id(),
            self.notice.id(),
            self.side.id(),
            self.side_handle.id(),
            self.status.id(),
        ] {
            ids.push(id);
        }
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("FrameRoot", id = id.trace())
    }
}

/// Sees the second press of a double click on a row before the widget now under the pointer
/// ([`SecondPress`]).
impl Subwindow for FrameRoot {
    fn capture_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if let Some(again) = self.second.capture(event) {
            ctx.submit_action::<PressedAgain>(again);
        }
    }
}

/// Which part a bound widget belongs to, so a rebuild forgets only its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Toolbar,
    Strip,
    Drawer,
    Options,
    Sections,
    Fixed,
    Picker,
    /// A tool's open menu.
    Menu,
}

/// What the Window keeps of a window's frame beside its widgets: the data last applied and the
/// acting widgets' bindings.
pub(crate) struct FrameState {
    last: Option<FrameShown>,
    /// The system the frame is made for; the bar is in the window on Linux.
    platform: Platform,
    pub(crate) bound: Vec<(Part, WidgetId, Bound)>,
    /// The empty view's "Open…" button.
    open: WidgetId,
    /// The drawn widths of the drawer and the side panel, as the root last laid them out.
    drawn: Rc<Cell<(f64, f64)>>,
    /// The boundary being dragged, shared with the root, and whether an Escape ended a drag: its
    /// repeats and its release are taken too.
    drag: Rc<Cell<Option<Drag>>>,
    escaped: Cell<bool>,
    /// The bindings of the open drawer, and of the side panel's sections, in their order.
    drawer: SectionBound,
    sections: Vec<SectionBound>,
    /// The side panel's place, shared with the root.
    side_rect: Rc<Cell<Rect>>,
    /// The color picker, where it is open in this window.
    pub(crate) picker: OpenPicker,
    /// The widget a press on a swatch took the focus from, until the next refresh.
    pressed: Cell<Option<WidgetId>>,
    /// Where the focus was at the last press on a swatch, as found while it was held: another part than
    /// the swatch's may be made anew before the release.
    taken: Option<Before>,
    /// While the color picker is open: where the focus was, which goes back there as it closes.
    before: Option<Before>,
    /// The letters of the bar's menus, in their order ([`bar_menu`]).
    letters: Vec<Option<char>>,
    /// The open tool menu, and whether it is yet to take the focus: as the picker's
    /// field, not in the pass that adds its subwindow.
    menu: Option<WidgetId>,
    menu_focus: bool,
    /// The toolbar's zoom field and its page field.
    zoom: WidgetId,
    page: WidgetId,
    /// The field in use, one of the toolbar's two or an amount's: set by its `Focused`,
    /// cleared by its own `Left`, when the picker opens and, an amount's, when its widget is
    /// made again: a field that is gone never says `Left`.
    field: Cell<Option<WidgetId>>,
    /// A choice from a list that took the focus, to be scrolled into view ([`into_view`]).
    focused: Cell<Option<WidgetId>>,
    /// The choice [`refocus`] gave the focus back to, whose next `Focused` scrolls nothing: the
    /// person may have scrolled away while a job ran.
    given_back: Cell<Option<WidgetId>>,
    /// A field's text left in it, or taken from it with a chord, ran a command:
    /// the next refresh gives the focus to the field at the place of the one it had, where its
    /// part made that one anew.
    typed: Cell<bool>,
    /// The row whose click is yet to come, shared with the root: until it does, a refresh
    /// leaves the row's part as shown.
    clicked: Rc<Cell<Option<WidgetId>>>,
    /// The second press of a double click on a row, shared with the root.
    second: Rc<SecondPress>,
    /// The part a press holds shows less than the shell gave it: a release off
    /// the control runs nothing and asks for no refresh, so [`wake`] asks for one.
    waits: bool,
    /// The language the frame's texts are in.
    language: ifpdf_view_commands::Language,
    /// What the drawer's scroll tells: the grid of the Pages drawer, or the long list of another;
    /// and the document and the page the drawer was brought to last.
    pages: Option<WidgetId>,
    followed: Option<(ifpdf_view_commands::DocumentId, usize)>,
    /// What is kept of the open drawer's long list.
    long: Option<Long>,
    /// The row the pointer came onto last and its `leave`: the toolkit
    /// tells a removed widget nothing, so a refresh that leaves the row out runs the `leave`.
    hovered: RefCell<Option<(WidgetId, Invocation)>>,
}

/// What the frame keeps of a drawer's long list while the drawer is open with it: beside its
/// widget, which may be made again with the drawer.
struct Long {
    panel: String,
    id: String,
    /// The last `request` of its [`ifpdf_view_commands::ShowRow`] obeyed.
    obeyed: Option<u32>,
    /// Whether a row given was a stop of Tab: its late ones are then too.
    stops: bool,
}

impl FrameState {
    /// The focus left `field`: it is no longer the one in use. Another field may already be, for
    /// the two fields' messages come in either order.
    fn left(&self, field: WidgetId) {
        if self.field.get() == Some(field) {
            self.field.set(None);
        }
    }
}

/// The frame of a window: the root and its state, its texts in the interface's language
/// (`content::language`). `platform` decides whether the menu bar is in the window (Linux).
pub(crate) fn frame(texts: &Texts, platform: Platform) -> (NewWidget<FrameRoot>, FrameState) {
    let text = |id: &str| content::text(texts, &ifpdf_view_commands::Text::Key(key(id)));
    let (center, open, surface) = view::center(&text("view-empty"), &text("view-open"));
    let drawn = Rc::new(Cell::new((0.0, 0.0)));
    let drag = Rc::new(Cell::new(None));
    let side_rect = Rc::new(Cell::new(Rect::ZERO));
    let clicked = Rc::new(Cell::new(None));
    let second = Rc::new(SecondPress::default());
    let drawer_handle = NewWidget::new(Handle::new(BOUNDARY - 1.5));
    let side_handle = NewWidget::new(Handle::new(1.5));
    let mut bound = vec![
        (Part::Fixed, drawer_handle.id(), Bound::Width("drawer")),
        (Part::Fixed, side_handle.id(), Bound::Width("side")),
    ];
    let bar = (platform == Platform::Linux).then(|| {
        let bar = NewWidget::new(MenuBar::new()).with_tag(MENUS);
        bound.push((Part::Fixed, bar.id(), Bound::Menu));
        bar.to_pod()
    });
    let top = (TOOLBAR - crate::widgets::zoom_field::HEIGHT) / 2.0;
    let zoom = ZoomField::new(&text("frame-zoom"), &text("frame-zoom-list"), top);
    let zoom = NewWidget::new(zoom).with_tag(ZOOM);
    let page = NewWidget::new(ZoomField::page(&text("frame-page"), top)).with_tag(PAGE);
    let (zoom_id, page_id) = (zoom.id(), page.id());
    let notice = Notice::new();
    let [reload, close] = notice.buttons();
    let run = Invocation::bare(ifpdf_view_commands::RELOAD.as_str());
    bound.push((Part::Fixed, reload, Bound::Run(run)));
    bound.push((Part::Fixed, close, Bound::CloseNotice));
    let options = Options::default();
    let options_bottom = options.bottom();
    let root = FrameRoot {
        bar,
        toolbar: NewWidget::new(Toolbar::new(zoom, page))
            .with_tag(TOOLBAR_ROW)
            .to_pod(),
        strip: NewWidget::new(Flex::column())
            .with_tag(STRIP_COLUMN)
            .with_props(Padding::all(4.0.px()))
            .to_pod(),
        drawer: NewWidget::new(Scroll::new(
            NewWidget::new(Flex::column().cross_axis_alignment(CrossAxisAlignment::Start))
                .with_tag(DRAWER),
        ))
        .with_tag(DRAWER_SCROLL)
        .to_pod(),
        drawer_handle: drawer_handle.to_pod(),
        options: NewWidget::new(options).with_tag(OPTIONS_ROW).to_pod(),
        notice: NewWidget::new(notice).with_tag(NOTICE).to_pod(),
        notice_shown: false,
        options_bottom,
        center: center.with_tag(CENTER).to_pod(),
        side: NewWidget::new(Scroll::new(
            NewWidget::new(Flex::column().cross_axis_alignment(CrossAxisAlignment::Stretch))
                .with_tag(SIDE)
                .with_props(Gap::new(SECTIONS.px())),
        ))
        .with_tag(SIDE_SCROLL)
        .to_pod(),
        side_handle: side_handle.to_pod(),
        status: NewWidget::new(Elided::told(""))
            .with_tag(STATUS_LINE)
            .with_props(Padding::from_vh(4.0.px(), 8.0.px()))
            .to_pod(),
        toolbar_shown: true,
        drawer_width: None,
        side_width: None,
        drag: drag.clone(),
        drawn: drawn.clone(),
        side_rect: side_rect.clone(),
        released: None,
        clicked: clicked.clone(),
        second: second.clone(),
        surface,
        center_at: None,
        center_free: None,
    };
    let state = FrameState {
        last: None,
        platform,
        bound,
        open,
        drawn,
        drag,
        escaped: Cell::new(false),
        drawer: SectionBound::default(),
        sections: Vec::new(),
        side_rect,
        picker: OpenPicker::default(),
        pressed: Cell::new(None),
        taken: None,
        before: None,
        letters: Vec::new(),
        menu: None,
        menu_focus: false,
        zoom: zoom_id,
        page: page_id,
        field: Cell::new(None),
        typed: Cell::new(false),
        clicked,
        second,
        language: content::language(),
        waits: false,
        focused: Cell::new(None),
        given_back: Cell::new(None),
        pages: None,
        followed: None,
        long: None,
        hovered: RefCell::new(None),
    };
    (NewWidget::new(root).with_tag(ROOT), state)
}

fn key(id: &str) -> ifpdf_view_commands::TextKey {
    ifpdf_view_commands::TextKey::message(id)
}

/// What the toolbar is made of.
fn toolbar_items(
    entries: &[(ToolbarPlace, ToolbarEntry)],
    keys: &Shortcuts,
    platform: Platform,
    bound: &mut Vec<(Part, WidgetId, Bound)>,
) -> Vec<toolbar::Item> {
    let mut items = Vec::new();
    for (place, entry) in entries {
        items.push(match entry {
            ToolbarEntry::Name(name) => toolbar::Item::name(*place, name),
            ToolbarEntry::Zoom => toolbar::Item::zoom(*place),
            ToolbarEntry::Page => toolbar::Item::page(*place),
            ToolbarEntry::Count(count) => toolbar::Item::count(*place, count),
            ToolbarEntry::Units(units) => {
                let field = units_field(units, keys, platform);
                bound.push((Part::Toolbar, field.id(), Bound::Split(units.run.clone())));
                toolbar::Item::units(*place, field.erased())
            }
            ToolbarEntry::Button(item) => {
                let button = IconButton::new(item.icon, &item.tooltip, item.current, 32.0, 20.0);
                let button = if item.enabled {
                    button
                } else {
                    button.disabled()
                };
                let button = match item.switch {
                    Some(_) => button.one_of_several(),
                    None => button,
                };
                let button = NewWidget::new(button.tip(Side::Under));
                let button = button.with_props(Padding::top(4.0.px()));
                let run = item.run.clone();
                // The toolkit counts any quick presses at one point: only the chosen tool's button,
                // rebuilt by the first click, takes a second one.
                let runs = match item.twice.clone() {
                    Some(twice) if item.current => Bound::Twice { run, twice },
                    _ => Bound::Run(run),
                };
                bound.push((Part::Toolbar, button.id(), runs));
                toolbar::Item::button(*place, button.erased()).one_of(item.switch.clone())
            }
        });
    }
    items
}

/// The toolbar's units, on the zoom field's line; the tooltip stands where the buttons' do.
fn units_field(units: &UnitsShown, keys: &Shortcuts, platform: Platform) -> NewWidget<ZoomField> {
    use crate::widgets::zoom_field::HEIGHT;
    let top = (TOOLBAR - HEIGHT) / 2.0;
    let buttons = Rect::new(0.0, 4.0 - top, 0.0, TOOLBAR - 4.0 - top);
    let names = [&units.name, &units.list_name, &units.tooltip].map(String::as_str);
    let rows = bar_rows(&units.list, keys, platform);
    let field = ZoomField::split(names, &units.faces, units.shown, rows, buttons);
    NewWidget::new(field).with_props(Padding::top(top.px()))
}

/// `content` with no field's list and no mark of focus, which nothing in the bar shows: what
/// decides whether a tool's bar is made anew.
fn bare(content: &Content) -> Content {
    match content {
        Content::Entry { .. } => {
            let mut content = content.clone();
            if let Content::Entry {
                rows, tabs, focus, ..
            } = &mut content
            {
                rows.clear();
                *tabs = None;
                *focus = false;
            }
            content
        }
        Content::Bar {
            needed,
            last,
            under,
        } => Content::Bar {
            needed: needed.iter().map(bare).collect(),
            last: last.as_deref().map(|last| Box::new(bare(last))),
            under: under.iter().map(bare).collect(),
        },
        Content::Line(first, second) => {
            Content::Line(Box::new(bare(first)), Box::new(bare(second)))
        }
        Content::List(items) => Content::List(items.iter().map(bare).collect()),
        other => other.clone(),
    }
}

/// The fields of `content` in the order the bar makes them.
fn entries(content: &Content) -> Vec<&Content> {
    match content {
        Content::Entry { .. } => vec![content],
        Content::Bar {
            needed,
            last,
            under,
        } => (needed.iter().chain(last.as_deref()).chain(under))
            .flat_map(entries)
            .collect(),
        Content::Line(first, second) => [first, second]
            .into_iter()
            .flat_map(|c| entries(c))
            .collect(),
        Content::List(items) => items.iter().flat_map(entries).collect(),
        _ => Vec::new(),
    }
}

/// A tree that can give the focus to any widget: `Tree` focuses text
/// areas alone.
pub(crate) trait Focus {
    /// Focuses the widget `id`; whether it is in the tree and can take it.
    fn focus(&mut self, id: WidgetId) -> bool;

    /// Opens the list of the field `id` as a screen reader does: a context of an event alone may
    /// move the focus, which the open list needs in the field.
    fn open_list(&mut self, id: WidgetId);

    /// Scrolls the widget `id` into view as a screen reader does: the toolkit moves nothing when Tab
    /// moves the focus.
    fn show_widget(&mut self, id: WidgetId);
}

/// What a screen reader asks to open the list of the field `id`.
pub(crate) fn expand(id: WidgetId) -> ActionRequest {
    asked(Action::Expand, id)
}

/// A screen reader's request of the widget `id` for an action that takes no data.
pub(crate) fn asked(action: Action, id: WidgetId) -> ActionRequest {
    ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: id.to_raw().into(),
        data: None,
    }
}

impl Focus for masonry::app::RenderRoot {
    fn focus(&mut self, id: WidgetId) -> bool {
        self.has_widget(id) && self.focus_on(Some(id))
    }

    fn open_list(&mut self, id: WidgetId) {
        if self.has_widget(id) {
            self.handle_access_event(expand(id));
        }
    }

    fn show_widget(&mut self, id: WidgetId) {
        if self.has_widget(id) {
            self.handle_access_event(asked(Action::ScrollIntoView, id));
        }
    }
}

/// The choice from a list that took the focus by a key or a screen reader scrolled into view:
/// called after every action, as the Settings window does for its fields.
pub(crate) fn into_view(tree: &mut impl Focus, state: &FrameState) {
    if let Some(widget) = state.focused.take() {
        tree.show_widget(widget);
    }
}

/// What the hands do in the window: a button held on any of its widgets, or a
/// list, the picker or a menu open, or a text half typed. The focus alone is not hands: it stays in a
/// field after its value is taken.
pub(crate) fn hands(tree: &impl Tree, state: &FrameState) -> Hands {
    if tree.pressed().is_some() {
        return Hands::Pressing;
    }
    let typing = |id: WidgetId| {
        tree.look(id, |field| {
            if let Some(field) = field.downcast::<ZoomField>() {
                field.inner().typing()
            } else if let Some(field) = field.downcast::<Amount>() {
                field.inner().typing()
            } else if let Some(field) = field.downcast::<Typed>() {
                field.inner().typing()
            } else {
                false
            }
        })
    };
    let busy = state.picker.widget().is_some()
        || lists(tree, state)
        || hands_on(state).any(|id| typing(id) == Some(true));
    if busy { Hands::Busy } else { Hands::Off }
}

/// Whether the bar's menu, a tool's menu or a field's list is open in the window: it has all keys, and
/// what it does not use does nothing.
pub(crate) fn lists(tree: &impl Tree, state: &FrameState) -> bool {
    let bar = |id: WidgetId| {
        tree.look(id, |bar| {
            (bar.downcast::<MenuBar>()).is_some_and(|bar| bar.inner().is_open())
        })
    };
    state.menu.is_some()
        || list_open(tree, state)
        || hands_on(state).any(|id| bar(id) == Some(true))
}

/// Whether the list of a field is open in the window.
fn list_open(tree: &impl Tree, state: &FrameState) -> bool {
    let open = |id: WidgetId| {
        tree.look(id, |field| {
            (field.downcast::<ZoomField>()).is_some_and(|field| field.inner().list().is_some())
        })
    };
    hands_on(state).any(|id| open(id) == Some(true))
}

/// The widgets of the window that are typed into or open a list.
fn hands_on(state: &FrameState) -> impl Iterator<Item = WidgetId> {
    let bound = (state.bound.iter())
        .filter(|(_, _, bound)| {
            matches!(
                bound,
                Bound::Amount { .. }
                    | Bound::Field { .. }
                    | Bound::Entry { .. }
                    | Bound::Pick
                    | Bound::Split(_)
                    | Bound::Menu
            )
        })
        .map(|(_, id, _)| *id);
    [state.zoom, state.page].into_iter().chain(bound)
}

/// When the frame is to be refreshed with no event: [`EVERY`] from `now` while what a press holds
/// waits to be shown, as the Settings window does; at once where the color picker's
/// first field is yet to take the focus, as [`crate::panel_window::wake`].
pub(crate) fn wake(state: &FrameState, now: Instant) -> Option<Instant> {
    let focus = state.picker.waits().then_some(now);
    focus.or_else(|| state.waits.then(|| now + EVERY))
}

/// Scrolls the open drawer so that its heading of the text key `heading` stands at its top, or as
/// near as its end lets: an edit after the drawer's own and
/// the root's, whose passes laid the drawer out.
fn scroll_to_heading(tree: &mut impl Tree, drawer: Option<&PanelShown>, heading: &str) {
    let Some(Content::List(items)) = drawer.map(|drawer| &drawer.content) else {
        return;
    };
    let heading = ifpdf_view_commands::Text::Key(key(heading));
    let at = (items.iter())
        .position(|item| matches!(item, Content::Heading { text, .. } if *text == heading));
    let Some(at) = at else {
        return;
    };
    let y = tree.edit(DRAWER, |mut column| {
        let top = column.ctx.window_transform() * Point::ZERO;
        let mut body = Flex::get_mut(&mut column, 1);
        let mut body = body.downcast::<SizedBox>();
        let mut items = SizedBox::child_mut(&mut body)?;
        let mut items = items.downcast::<Flex>();
        let item = Flex::get_mut(&mut items, at);
        Some((item.ctx.window_transform() * Point::ZERO).y - top.y)
    });
    if let Some(y) = y {
        tree.edit(DRAWER_SCROLL, |mut scroll| Scroll::to(&mut scroll, y));
    }
}

/// Keeps the place in the list of the pages, an edit after the drawer's own and the
/// root's, whose passes laid the grid out: where the grid or the rows above it changed, one page
/// stays where it stood in the view; then the page shown is brought into view where the drawer has
/// just opened with it or it is another than before. The answer is the widget of the drawer's long
/// list, where it has one.
fn keep_pages(tree: &mut impl Tree, state: &mut FrameState) -> Option<WidgetId> {
    let pages: scroll::Told = |mut grid, view, offset| {
        Grid::told(&mut grid.downcast::<Grid>(), view, offset);
    };
    let rows: scroll::Told = |mut rows, view, offset| {
        Rows::told(&mut rows.downcast::<Rows>(), view, offset);
    };
    let mut list = None;
    let mut items = state.drawer.items.iter().flatten();
    let inside = items.find_map(|(id, bound)| match bound {
        Bound::Thumbnails(_) => Some((*id, pages)),
        Bound::Rows => {
            list = Some(*id);
            Some((*id, rows))
        }
        _ => None,
    });
    let now = inside.map(|(id, _)| id);
    if now != state.pages {
        state.pages = now;
        state.followed = None;
        tree.edit(DRAWER_SCROLL, |mut scroll| {
            Scroll::tell(&mut scroll, inside);
        });
    }
    if list.is_some() {
        return list;
    }
    let grid = now?;
    let scroll = |tree: &mut _, by: f64| {
        if by != 0.0 {
            Tree::edit(tree, DRAWER_SCROLL, |mut scroll| {
                Scroll::by(&mut scroll, by)
            });
        }
    };
    let kept = tree.edit_id(grid, |mut grid| grid.downcast::<Grid>().widget.kept());
    if let Some(by) = kept.flatten() {
        scroll(tree, by);
    }
    let shown = tree.edit_id(grid, |mut grid| grid.downcast::<Grid>().widget.shown_page());
    if let Some((shown, by)) = shown.flatten()
        && state.followed != Some(shown)
    {
        state.followed = Some(shown);
        scroll(tree, by);
    }
    None
}

/// The long list a drawer shows: its content or an item of it.
fn long_shown(drawer: Option<&PanelShown>) -> Option<&PanelRows> {
    listed_items(&drawer?.content)
        .iter()
        .find_map(|item| match item {
            Content::Rows(list) => Some(list),
            _ => None,
        })
}

/// Scrolls the drawer to the row its long list asks for, once for each `request`:
/// after [`keep_pages`], by when the drawer is laid out with the list's own height. `widget` is the
/// list's.
fn show_row(
    tree: &mut impl Tree,
    state: &mut FrameState,
    drawer: Option<&PanelShown>,
    widget: Option<WidgetId>,
) {
    let list = long_shown(drawer);
    let same = |long: &Long| match (drawer, list) {
        (None, _) => false,
        (_, Some(list)) => list.list() == (&long.panel, &long.id),
        (Some(drawer), None) => drawer.id == long.panel,
    };
    state.long.take_if(|long| !same(long));
    let Some(list) = list else { return };
    let long = state.long.get_or_insert_with(|| Long {
        panel: list.panel.clone(),
        id: list.id.clone(),
        obeyed: None,
        stops: false,
    });
    long.stops |= (list.rows.iter()).any(|(_, row)| {
        let stop = |row: &Content| matches!(row, Content::Row { run, tree, .. } if run.is_some() && tree.is_none());
        row.as_ref().is_some_and(stop)
    });
    let Some(show) = list.show.filter(|show| long.obeyed != Some(show.request)) else {
        return;
    };
    long.obeyed = Some(show.request);
    let by = widget.and_then(|id| {
        tree.edit_id(id, |mut rows| {
            rows.downcast::<Rows>().widget.brings(show.row)
        })
    });
    if let Some(by) = by.flatten() {
        tree.edit(DRAWER_SCROLL, |mut scroll| Scroll::by(&mut scroll, by));
    }
}

/// Brings the rows of the drawer's long list into its places: each place whose row
/// differs from the one shown, or is not there, has it made anew, and its bindings alone are
/// replaced. Whether places wait for theirs: with `held` none is made.
fn bring_rows(
    tree: &mut impl Tree,
    texts: &Texts,
    state: &mut FrameState,
    (drawer, widget): (Option<&PanelShown>, Option<WidgetId>),
    held: bool,
) -> bool {
    let places = |index: u32| {
        let has = |list: WidgetRef<'_, dyn Widget>| {
            (list.downcast::<Rows>()).is_some_and(|list| list.inner().has(index))
        };
        widget.and_then(|id| tree.look(id, has)) == Some(true)
    };
    // The rows of a list made anew are gone with it, those of a dropped place with that.
    let other = state.drawer.list != widget;
    let gone = |index: &u32| other || !places(*index);
    let gone: Vec<u32> = state.drawer.rows.keys().copied().filter(gone).collect();
    state.drawer.list = widget;
    for index in &gone {
        state.drawer.rows.remove(index);
    }
    let stops = state.long.as_ref().is_some_and(|long| long.stops);
    let shown = long_shown(drawer);
    let lacking: Vec<(u32, Made)> = (widget.zip(shown))
        .and_then(|(id, shown)| {
            tree.look(id, |list| {
                let list = list.downcast::<Rows>()?;
                let lacks = |(index, row): &&(u32, Option<Content>)| {
                    let stop = row.is_none() && stops;
                    list.inner().lacks(*index, (row.as_ref(), stop))
                };
                let made = |(index, row): &(u32, Option<Content>)| {
                    let stop = row.is_none() && stops;
                    let row = row.clone();
                    (*index, Made { row, stop })
                };
                Some(shown.rows.iter().filter(lacks).map(made).collect())
            })?
        })
        .unwrap_or_default();
    let waits = held && !lacking.is_empty();
    if let Some(id) = widget.filter(|_| !held && !lacking.is_empty()) {
        let bound = &mut state.drawer.rows;
        tree.edit_id(id, |mut list| {
            let mut list = list.downcast::<Rows>();
            for (index, made) in lacking {
                let mut own = Vec::new();
                let row = content::long_row(texts, index, &made, &mut own);
                let late = made.row.is_none();
                Rows::fill(&mut list, index, row, made);
                bound.insert(index, RowBound { late, own });
            }
        });
    } else if gone.is_empty() {
        return waits;
    }
    bind_drawer(state);
    let gone = |id: WidgetId| {
        ![state.zoom, state.page].contains(&id) && !state.bound.iter().any(|(_, b, _)| *b == id)
    };
    for kept in [&state.field, &*state.clicked] {
        if kept.get().is_some_and(gone) {
            kept.set(None);
        }
    }
    waits
}

/// The frame's bindings of the drawer brought to its own.
fn bind_drawer(state: &mut FrameState) {
    state.bound.retain(|(part, _, _)| *part != Part::Drawer);
    let all = state.drawer.all().map(|(id, b)| (Part::Drawer, id, b));
    state.bound.extend(all.collect::<Vec<_>>());
}

/// Brings the frame to what the shell shows of its window; the `leave` of the row under the
/// pointer when the refresh took that row away, for the caller to run.
pub(crate) fn refresh(
    tree: &mut (impl Tree + Focus),
    texts: &Texts,
    shown: &FrameShown,
    state: &mut FrameState,
) -> Option<Invocation> {
    content::set_language(shown.language.clone());
    state.second.brought(shown.brought.as_ref());
    let picking = state.picker.widget().is_some();
    if shown.language != state.language {
        // a language change rebuilds every part, as at the first refresh, and the
        // parts `frame` builds once; an open picker is made again.
        state.language = shown.language.clone();
        state.last = None;
        let text = |id: &str| content::text(texts, &ifpdf_view_commands::Text::Key(key(id)));
        view::set_center(tree, &text("view-empty"), &text("view-open"));
        tree.edit(ZOOM, |mut field| {
            ZoomField::set_names(&mut field, &text("frame-zoom"), &text("frame-zoom-list"));
        });
        tree.edit(PAGE, |mut field| {
            ZoomField::set_names(&mut field, &text("frame-page"), "");
        });
        state.picker.close(tree, ROOT);
        state.bound.retain(|(part, _, _)| *part != Part::Picker);
    }
    let last = state.last.take();
    let changed = |part: &dyn Fn(&FrameShown) -> bool| last.as_ref().is_none_or(part);
    // while a pointer press holds a control of the toolbar, the drawer, the options
    // bar or the side panel, its part stays as shown, so that the control acts at its release with
    // what it was made with, but for what a number typed beside it has renamed ([`rebind`]); the
    // next refresh compares with what the screen has. A control set in
    // place (a graph's mark, the navigator) acts while it is dragged and outlives its part's
    // changes: it holds nothing back. A row whose click is yet to come holds its part the same way.
    //
    let held = (tree.pressed().into_iter())
        .chain(state.clicked.get())
        .find_map(|id| state.bound.iter().find(|(_, b, _)| *b == id))
        .filter(|(_, _, bound)| bound.holds())
        .map(|(part, _, _)| *part)
        .filter(|part| {
            matches!(
                part,
                Part::Toolbar | Part::Drawer | Part::Options | Part::Sections
            )
        })
        .filter(|_| last.is_some());
    // where a field's text ran a command, the field the focus is in, before a part is
    // made anew. A part held is made anew by a later refresh, which the mark waits for.
    let place = (last.as_ref())
        .filter(|_| held.is_none() && state.typed.replace(false))
        .and_then(|last| focused_place(tree, state, last, tree.focused()?))
        .or_else(|| focused_choice(tree, state, last.as_ref()?, held, tree.focused()?))
        .or_else(|| focused_row(state, last.as_ref()?, held, tree.focused()?));
    let swatch = (tree.pressed()).filter(|id| {
        let swatch = |(_, of, bound): &(Part, WidgetId, Bound)| {
            of == id && matches!(bound, Bound::Swatch(_))
        };
        state.bound.iter().any(swatch)
    });
    let from =
        |mut swatch: WidgetMut<'_, dyn Widget>| swatch.downcast::<Swatch>().widget.taken_from();
    if let Some(widget) = swatch.and_then(|id| tree.edit_id(id, from)).flatten()
        && let Some(place) = place_before(tree, state, last.as_ref(), widget)
    {
        let place = Some(place);
        state.taken = Some(Before { widget, place });
    }
    if let Some(widget) = state.pressed.take() {
        let taken = state.taken.take().filter(|taken| taken.widget == widget);
        let place = place_before(tree, state, last.as_ref(), widget)
            .or_else(|| taken.and_then(|taken| taken.place));
        state.before = Some(Before { widget, place });
    }
    if held == Some(Part::Sections) && state.typed.get() {
        rebind(texts, last.as_ref(), shown, state);
    }
    // A chord stays the same key under another layout, and its name does not.
    let renamed = changed(&|last| last.keys != shown.keys);
    let keys = &shown.keys.0;
    if state.platform == Platform::Linux && (renamed || changed(&|last| last.menus != shown.menus))
    {
        let menus = bar_menus(&shown.menus, keys, state.platform);
        state.letters = menus.iter().map(|menu| menu.letter).collect();
        tree.edit(MENUS, |mut bar| MenuBar::set_menus(&mut bar, menus));
        if last.is_none() {
            tree.focus_fallback(MENUS);
        }
    }
    if held != Some(Part::Toolbar) && (renamed || changed(&|last| last.toolbar != shown.toolbar)) {
        state.bound.retain(|(part, _, _)| *part != Part::Toolbar);
        let items = toolbar_items(&shown.toolbar, keys, state.platform, &mut state.bound);
        tree.edit(TOOLBAR_ROW, |mut toolbar| Toolbar::set(&mut toolbar, items));
    }
    if renamed || changed(&|last| last.zoom != shown.zoom) {
        let text = last
            .as_ref()
            .is_none_or(|last| last.zoom.text != shown.zoom.text)
            .then(|| shown.zoom.text.clone());
        let rows = bar_rows(&shown.zoom.list, keys, state.platform);
        tree.edit(ZOOM, |mut field| {
            if let Some(text) = text {
                ZoomField::set_text(&mut field, &text);
            }
            ZoomField::set_list(&mut field, rows);
        });
    }
    if changed(&|last| last.page != shown.page) {
        // Another page or another document drops an edit: it is of the page shown before.
        let at = |page: &PageShown| (page.document, page.page);
        let page = shown.page;
        let moved = changed(&|last| at(&last.page) != at(&page));
        tree.edit(PAGE, |mut field| {
            ZoomField::set_digits(&mut field, page.pages);
            if moved {
                ZoomField::set_text(&mut field, &page.page.to_string());
            }
        });
    }
    if changed(&|last| last.strip != shown.strip) {
        state.bound.retain(|(part, _, _)| *part != Part::Strip);
        let mut bound = Vec::new();
        tree.edit(STRIP_COLUMN, |mut column| {
            Flex::clear(&mut column);
            for (index, item) in shown.strip.iter().enumerate() {
                if index > 0 {
                    Flex::add_fixed_spacer(&mut column, 4.0.px());
                }
                let button = IconButton::new(item.icon, &item.title, item.open, 32.0, 20.0);
                let button = NewWidget::new(button.tip(Side::Right));
                bound.push((Part::Strip, button.id(), Bound::Run(item.run.clone())));
                Flex::add_fixed(&mut column, button);
            }
        });
        state.bound.extend(bound);
    }
    if held != Some(Part::Drawer) && changed(&|last| last.drawer != shown.drawer) {
        let old = last.as_ref().and_then(|last| last.drawer.as_ref());
        let id = |drawer: Option<&PanelShown>| drawer.map(|drawer| drawer.id);
        let other = (long_shown(old).zip(long_shown(shown.drawer.as_ref())))
            .is_some_and(|(old, new)| old.list() != new.list());
        if other || id(old) != id(shown.drawer.as_ref()) {
            // Another drawer starts at its top, and so does another long list.
            tree.edit(DRAWER_SCROLL, |mut scroll| {
                Scroll::to_top(&mut scroll);
            });
        }
        // Item by item, as a section; whole where more than its items differ.
        let changes = match (old, &shown.drawer) {
            (Some(old), Some(new)) if old.id == new.id && stand_alike(old, new) => {
                items_changed(old, new).map(|changed| (old, new, changed))
            }
            _ => None,
        };
        let bound = &mut state.drawer;
        tree.edit(DRAWER, |mut column| {
            if let Some((old, new, changed)) = changes {
                // The long list is the whole content: no column of items is around it.
                if let Content::Rows(list) = &new.content {
                    let rows = bound.items.iter().flatten();
                    for (id, _) in rows.filter(|(_, bound)| *bound == Bound::Rows) {
                        let now = Shows::Rows(list.count, list.height);
                        column.ctx.mutate_later(*id, |widget| show(widget, now));
                    }
                    rebind_help(bound, &new.help);
                    return;
                }
                let mut body = Flex::get_mut(&mut column, 1);
                let mut body = body.downcast::<SizedBox>();
                if let Some(mut items) = SizedBox::child_mut(&mut body) {
                    let mut items = items.downcast::<Flex>();
                    update_items(texts, &mut items, old, new, changed, false, bound);
                }
                rebind_help(bound, &new.help);
                return;
            }
            Flex::clear(&mut column);
            *bound = SectionBound::default();
            if let Some(drawer) = &shown.drawer {
                let mode = mode_text(texts, drawer);
                let help = content::text(texts, &ifpdf_view_commands::Text::Key(key("frame-help")));
                let (title, mode, help) = section::title(&drawer.title, mode.as_deref(), &help);
                bound.header.extend(mode.map(|id| (id, mode_run(drawer))));
                bound.header.push((help, help_run(&drawer.help)));
                Flex::add_fixed(&mut column, title);
                let content = match &drawer.content {
                    Content::List(items) => listed(texts, items, false, bound).erased(),
                    other => whole(texts, other, bound),
                };
                Flex::add_fixed(
                    &mut column,
                    NewWidget::new(SizedBox::new(content))
                        .with_props(Padding::horizontal(8.0.px())),
                );
            }
        });
        bind_drawer(state);
    }
    // where only a tool's lists changed, its fields take them in place, so that an open
    // list with places stays open.
    let in_place = last
        .as_ref()
        .filter(|_| held != Some(Part::Options))
        .filter(|last| {
            (&last.tool, &last.mode, &last.deeper) == (&shown.tool, &shown.mode, &shown.deeper)
        })
        .and_then(|last| Some((last.options.as_ref()?, shown.options.as_ref()?)))
        .filter(|(old, new)| old != new && bare(old) == bare(new));
    if let Some((old, new)) = in_place {
        let fields = (state.bound.iter())
            .filter(|(part, _, bound)| {
                *part == Part::Options && matches!(bound, Bound::Entry { .. })
            })
            .map(|(_, id, _)| *id);
        let (olds, news) = (entries(old), entries(new));
        debug_assert_eq!(news.len(), fields.clone().count(), "a field for each entry");
        for ((old, new), id) in olds.into_iter().zip(news).zip(fields) {
            // By the lists alone: a mark of focus that changed would close the open one.
            if let Content::Entry { rows, tabs, .. } = new
                && !matches!(old, Content::Entry { rows: r, tabs: t, .. } if r == rows && t == tabs)
            {
                let (rows, tabs) = content::entry_list(texts, rows, tabs.as_ref());
                tree.edit_id(id, |mut field| {
                    ZoomField::set_rows(&mut field.downcast(), rows, tabs);
                });
            }
        }
    }
    if held != Some(Part::Options)
        && in_place.is_none()
        && changed(&|last| {
            (
                &last.tool,
                &last.options,
                &last.mode,
                &last.deeper,
                &last.help,
            ) != (
                &shown.tool,
                &shown.options,
                &shown.mode,
                &shown.deeper,
                &shown.help,
            )
        })
    {
        state.bound.retain(|(part, _, _)| *part != Part::Options);
        let mut bound = Vec::new();
        tree.edit(OPTIONS_ROW, |mut row| {
            let name = NewWidget::new(Label::new(shown.tool.clone())).erased();
            let item = |gap: f64, whole: NewWidget<dyn Widget>| Item {
                gap,
                whole,
                short: None,
                yields: false,
            };
            let mut items = vec![item(0.0, name)];
            // The switch stands close between the name and the options: no bar has room to spare.
            if let Some(switch) = &shown.deeper {
                let (icon, tip) = (switch.icon, &switch.tooltip);
                let button = IconButton::new(icon, tip, switch.current, 24.0, 20.0);
                let button = NewWidget::new(button.tip(Side::Under));
                bound.push((button.id(), Bound::Run(switch.run.clone())));
                items.push(item(6.0, button.erased()));
            }
            let apart = if shown.deeper.is_some() { 6.0 } else { 32.0 };
            let build = |item: &Content, bound: &mut Vec<_>| content::bar_item(texts, item, bound);
            // A tool's `Bar` in rows, and so are the items of a list, each with its words, as far
            // apart as in a list's row; every other content one item, cut at the
            // edge.
            let is_row = |item: &Content| matches!(item, Content::Row { .. });
            let list = match &shown.options {
                Some(Content::List(items)) if !items.iter().any(is_row) => Some(items.as_slice()),
                _ => None,
            };
            let (needed, last, under) = match &shown.options {
                Some(Content::List(items)) if list.is_some() => (items.as_slice(), None, &[][..]),
                Some(Content::Bar {
                    needed,
                    last,
                    under,
                }) => (needed.as_slice(), last.as_deref(), under.as_slice()),
                Some(other) => (&[][..], Some(other), &[][..]),
                None => (&[][..], None, &[][..]),
            };
            // The plate hangs from the field of a length, not from the field of degrees.
            let mut field = None;
            for (index, item) in needed.iter().enumerate() {
                let length = matches!(
                    item,
                    Content::Entry {
                        takes: Takes::Length { .. },
                        ..
                    }
                );
                if field.is_none() && length {
                    field = Some(items.len());
                }


                let between = if list.is_some() { 32.0 } else { 4.0 };
                items.push(Item {
                    gap: if index == 0 { apart } else { between },
                    whole: build(item, &mut bound),
                    short: match list {
                        Some(_) => None,
                        None => content::short(texts, item, &mut bound),
                    },
                    yields: list.is_none() && matches!(item, Content::Toggle { .. }),
                });
            }
            // 12 after the rest, and its short form.
            let mut last = last.map(|item| Item {
                gap: if needed.is_empty() { apart } else { 12.0 },
                whole: build(item, &mut bound),
                short: content::short(texts, item, &mut bound),
                yields: false,
            });
            // the mode's group after the tool's own options, the tool's last
            // item among the rest then.
            if !shown.mode.is_empty() {
                items.extend(last.take());
                for (index, item) in shown.mode.iter().enumerate() {
                    items.push(Item {
                        gap: if index == 0 { 32.0 } else { 8.0 },
                        whole: build(item, &mut bound),
                        short: content::short(texts, item, &mut bound),
                        yields: matches!(item, Content::Toggle { .. }),
                    });
                }
            }
            let takes = !under.iter().all(|item| matches!(item, Content::Label(_)));
            let plate = under.iter().map(|item| build(item, &mut bound)).collect();
            let tip = content::text(texts, &ifpdf_view_commands::Text::Key(key("frame-help")));
            let help = IconButton::new(section::HELP, &tip, false, 20.0, 14.0).tip(Side::Under);
            let help = NewWidget::new(help);
            bound.push((help.id(), help_run(&shown.help)));
            let parts = Parts {
                items,
                field,
                last,
                plate,
                takes,
                help: Some(help.erased()),
            };
            Options::set(&mut row, parts);
        });
        state
            .bound
            .extend(bound.into_iter().map(|(id, b)| (Part::Options, id, b)));
    }
    if held != Some(Part::Sections) && changed(&|last| last.sections != shown.sections) {
        let olds = last.as_ref().map(|last| last.sections.as_slice());
        let kept = olds.is_some_and(|olds| {
            olds.len() == shown.sections.len()
                && olds.iter().zip(&shown.sections).all(|(a, b)| a.id == b.id)
        }) && state.sections.len() == shown.sections.len();
        let sections = &mut state.sections;
        tree.edit(SIDE, |mut column| {
            if !kept {
                Flex::clear(&mut column);
                sections.clear();
                for panel in &shown.sections {
                    let (widget, bound) = section_widget(texts, panel);
                    Flex::add_fixed(&mut column, widget);
                    sections.push(bound);
                }
                return;
            }
            let olds = olds.unwrap_or_default();
            for (index, (old, new)) in olds.iter().zip(&shown.sections).enumerate() {
                if old == new {
                    continue;
                }
                let Some(bound) = sections.get_mut(index) else {
                    continue;
                };
                match items_changed(old, new) {
                    Some(changed) => {
                        let mut section = Flex::get_mut(&mut column, index);
                        let mut section = section.downcast::<Flex>();
                        let mut body = Flex::get_mut(&mut section, 1);
                        let mut body = body.downcast::<SizedBox>();
                        let Some(mut area) = SizedBox::child_mut(&mut body) else {
                            continue;
                        };
                        let mut area = area.downcast::<DropArea>();
                        let mut items = DropArea::child_mut(&mut area);
                        let mut items = items.downcast::<Flex>();
                        let rows = holds_rows(&new.content);
                        update_items(texts, &mut items, old, new, changed, rows, bound);
                        rebind_help(bound, &new.help);
                    }
                    None => {
                        let (widget, fresh) = section_widget(texts, new);
                        Flex::set_fixed(&mut column, index, widget);
                        *bound = fresh;
                    }
                }
            }
        });
        bind_sections(state);
    }
    // A number's field whose widget was made again is gone: it never says `Left`.
    let fields = [state.zoom, state.page];
    let gone =
        |id: WidgetId| !fields.contains(&id) && !state.bound.iter().any(|(_, b, _)| *b == id);
    if state.field.get().is_some_and(gone) {
        state.field.set(None);
    }
    if state.clicked.get().is_some_and(gone) {
        state.clicked.set(None);
    }
    if changed(&|last| last.status != shown.status) {
        tree.edit(STATUS_LINE, |mut label| {
            Elided::set_text(&mut label, shown.status.clone());
            let part = shown.status_warning.clone();
            Elided::set_part(&mut label, part.map(|part| (part, crate::content::WARNING)));
        });
    }
    if changed(&|last| last.notice != shown.notice) {
        tree.edit(ROOT, |mut root| {
            FrameRoot::set_notice(&mut root, shown.notice.as_ref())
        });
    }
    let a = &shown.arrangement;
    let drawer = shown.drawer.as_ref().map(|_| a.drawer_width);
    let side = (!shown.sections.is_empty()).then_some(a.side_width);
    tree.edit(ROOT, |mut root| {
        FrameRoot::set(&mut root, a.toolbar, drawer, side)
    });
    let list = keep_pages(tree, state);
    if held != Some(Part::Drawer)
        && last
            .as_ref()
            .is_some_and(|last| last.heading != shown.heading)
        && let Some((heading, _)) = shown.heading
    {
        scroll_to_heading(tree, shown.drawer.as_ref(), heading);
    }
    let holds = held == Some(Part::Drawer);
    if !holds {
        show_row(tree, state, shown.drawer.as_ref(), list);
    }
    let late = bring_rows(tree, texts, state, (shown.drawer.as_ref(), list), holds);
    refresh_picker(tree, texts, shown, state);
    // Kept while the picker is open, though a change of the language made it anew.
    if state.picker.widget().is_none()
        && let Some(before) = state.before.take()
        && picking
    {
        give_back(tree, state, shown, before);
    }
    refresh_menu(tree, texts, last.as_ref(), shown, state);
    let mut kept = shown.clone();
    if let Some(last) = &last {
        match held {
            Some(Part::Toolbar) => kept.toolbar.clone_from(&last.toolbar),
            Some(Part::Drawer) => {
                kept.drawer.clone_from(&last.drawer);
                kept.heading = last.heading;
            }
            Some(Part::Options) => {
                kept.tool.clone_from(&last.tool);
                kept.options.clone_from(&last.options);
                kept.deeper.clone_from(&last.deeper);
                kept.mode.clone_from(&last.mode);
                kept.help.clone_from(&last.help);
            }
            Some(Part::Sections) => kept.sections.clone_from(&last.sections),
            _ => {}
        }
    }
    state.waits = late || (held.is_some() && kept != *shown);
    if let Some(place) = place {
        refocus(tree, state, &kept, &place);
    }
    if let Some(list) = list {
        tree.edit_id(list, |mut list| Rows::settled(&mut list.downcast::<Rows>()));
    }
    state.last = Some(kept);
    let hovered = state.hovered.get_mut();
    let gone =
        (hovered.as_ref()).is_some_and(|(row, _)| !state.bound.iter().any(|(_, id, _)| id == row));
    gone.then(|| hovered.take().map(|(_, leave)| leave))
        .flatten()
}

/// The bindings of the side panel's sections brought to `shown`, their widgets as they are, where a
/// text left in a field ran a command while a press holds the panel: the number typed in a
/// row of Highlight Overprints names that row, so its cross, its eye and its square, made with the
/// former one, act by the new. What is pressed keeps what it was made with where the number put
/// other controls in its place: in a section whose lines are more or fewer by now (Width of
/// Simulate Seamless Print takes the plate trim's lines away), in an item whose controls run other
/// commands.
fn rebind(texts: &Texts, last: Option<&FrameShown>, shown: &FrameShown, state: &mut FrameState) {
    let olds = last.map_or(&[][..], |last| &last.sections);
    for ((old, new), section) in (olds.iter().zip(&shown.sections)).zip(&mut state.sections) {
        if old.id != new.id {
            return;
        }
        if items_changed(old, new).is_none() {
            continue;
        }
        let (_, now) = section_widget(texts, new);
        for (item, now) in section.items.iter_mut().zip(now.items) {
            let same = item.len() == now.len()
                && (item.iter().zip(&now)).all(|((_, bound), (_, now))| bound.runs_as(now));
            if !same {
                continue;
            }
            for ((_, bound), (_, now)) in item.iter_mut().zip(now) {
                *bound = now;
            }
        }
    }
    bind_sections(state);
}

/// The frame's bindings of the side panel brought to its sections'.
fn bind_sections(state: &mut FrameState) {
    state.bound.retain(|(part, _, _)| *part != Part::Sections);
    let all = state.sections.iter().flat_map(SectionBound::all);
    let all = all.map(|(id, bound)| (Part::Sections, id, bound));
    state.bound.extend(all);
}

/// Where the focus is among the fields of a panel: the panel's part and id (a section's or the
/// drawer's, the options bar's tool), the widget with the focus, and what is found there again.
struct Place {
    part: Part,
    panel: String,
    widget: WidgetId,
    at: At,
}

/// What of a panel has the focus.
enum At {
    /// A field's text area, by its order among those.
    Area(usize),
    /// A choice from a list, as the Settings window finds one again: by the command
    /// its rows run, and how many alike stand before it, so that the focus never goes to a
    /// neighbor.
    Choice(Option<String>, usize),
    /// A row, by the command it runs, and how many that run the same stand before it.
    Row(Invocation, usize),
    /// A late row of a long list, by its index: the row that comes into its place while the list is as
    /// long.
    Late(LateRow),
}

/// The place of a late row: the list, its number of rows, the index.
#[derive(PartialEq)]
struct LateRow {
    panel: String,
    id: String,
    count: u32,
    index: u32,
}

impl LateRow {
    fn of(list: &PanelRows, index: u32) -> LateRow {
        LateRow {
            panel: list.panel.clone(),
            id: list.id.clone(),
            count: list.count,
            index,
        }
    }
}

/// Where the focus was at the press on a swatch: the widget, and in a panel its place there with the
/// number of the panel's fields, for the panel may be made anew under the color picker.
struct Before {
    widget: WidgetId,
    place: Option<(Place, usize)>,
}

/// A panel: its part, its id, its bindings in order.
type Panel = (Part, String, Vec<(WidgetId, Bound)>);

/// The panels as `shown` has them: the drawer, the options bar and the sections.
fn panels(state: &FrameState, shown: &FrameShown) -> Vec<Panel> {
    let mut panels = Vec::new();
    if let Some(drawer) = &shown.drawer {
        let bound = state.drawer.all().collect();
        panels.push((Part::Drawer, drawer.id.to_string(), bound));
    }
    let options = (state.bound.iter())
        .filter(|(part, _, _)| *part == Part::Options)
        .map(|(_, id, bound)| (*id, bound.clone()));
    panels.push((Part::Options, shown.tool.clone(), options.collect()));
    for (section, bound) in shown.sections.iter().zip(&state.sections) {
        let bound = bound.all().collect();
        panels.push((Part::Sections, section.id.to_string(), bound));
    }
    panels
}

/// The text areas of the fields among `bound`, in its order.
pub(crate) fn areas(tree: &mut impl Tree, bound: &[(WidgetId, Bound)]) -> Vec<WidgetId> {
    let area = |(id, bound): &(WidgetId, Bound)| match bound {
        Bound::Amount { .. } | Bound::Count { .. } => {
            tree.edit_id(*id, |mut field| field.downcast::<Amount>().widget.area())
        }
        Bound::Entry { .. } => (tree.edit_id(*id, |mut field| {
            field.downcast::<ZoomField>().widget.text_area()
        }))
        .flatten(),
        Bound::Field { .. } => {
            tree.edit_id(*id, |mut field| field.downcast::<Typed>().widget.area())
        }
        _ => None,
    };
    bound.iter().filter_map(area).collect()
}

/// The place of the text area `focused`, which has or had the focus, among the panels `last` showed.
fn focused_place(
    tree: &mut impl Tree,
    state: &FrameState,
    last: &FrameShown,
    focused: WidgetId,
) -> Option<Place> {
    panels(state, last)
        .into_iter()
        .find_map(|(part, panel, bound)| {
            let at = areas(tree, &bound)
                .iter()
                .position(|area| *area == focused)?;
            Some(Place {
                part,
                panel,
                widget: focused,
                at: At::Area(at),
            })
        })
}

/// The choices from a list among `bound`, in its order, each with the command its rows run.
fn choices(tree: &mut impl Tree, bound: &[(WidgetId, Bound)]) -> Vec<(WidgetId, Option<String>)> {
    let picks = bound.iter().filter(|(_, bound)| *bound == Bound::Pick);
    let choice = |(id, _): &(WidgetId, Bound)| {
        let command = tree.edit_id(*id, |mut field| {
            let field = field.downcast::<ZoomField>();
            field.widget.command().map(str::to_string)
        })?;
        Some((*id, command))
    };
    picks.filter_map(choice).collect()
}

/// The place of the choice from a list `focused`, which has or had the focus, where it keeps that and
/// its part is not `held`: a panel is made anew by the choice's own command and again as a job ends,
/// so every refresh asks.
fn focused_choice(
    tree: &mut impl Tree,
    state: &FrameState,
    last: &FrameShown,
    held: Option<Part>,
    focused: WidgetId,
) -> Option<Place> {
    let (part, _, _) = (state.bound.iter())
        .find(|(_, id, bound)| *id == focused && *bound == Bound::Pick)
        .filter(|(part, _, _)| Some(*part) != held)?;
    let keeps = |mut field: WidgetMut<'_, dyn Widget>| field.downcast::<ZoomField>().widget.keeps();
    if !tree.edit_id(focused, keeps)? {
        return None;
    }
    let (part, panel, bound) = (panels(state, last).into_iter())
        .find(|(of, _, bound)| of == part && bound.iter().any(|(id, _)| *id == focused))?;
    let choices = choices(tree, &bound);
    let at = choices.iter().position(|(id, _)| *id == focused)?;
    let command = choices.get(at)?.1.clone();
    let before = choices.iter().take(at).filter(|(_, of)| *of == command);
    let at = At::Choice(command.clone(), before.count());
    Some(Place {
        part,
        panel,
        widget: focused,
        at,
    })
}

/// The place of the row `focused`, as [`focused_choice`]: its own command, or a job's end, makes its
/// list anew.
fn focused_row(
    state: &FrameState,
    last: &FrameShown,
    held: Option<Part>,
    focused: WidgetId,
) -> Option<Place> {
    let (part, panel, bound) = (panels(state, last).into_iter()).find(|(part, _, bound)| {
        Some(*part) != held && bound.iter().any(|(id, _)| *id == focused)
    })?;
    let runs = rows(&bound);
    let at = match runs.iter().find(|(id, _)| *id == focused) {
        Some((_, run)) => {
            let before = runs.iter().take_while(|(id, _)| *id != focused);
            let before = before.filter(|(_, of)| of == run).count();
            At::Row((*run).clone(), before)
        }
        None => {
            let list = long_shown(last.drawer.as_ref()).filter(|_| part == Part::Drawer)?;
            let late = (state.drawer.rows.iter())
                .find(|(_, row)| row.late && row.own.iter().any(|(id, _)| *id == focused));
            At::Late(LateRow::of(list, *late?.0))
        }
    };
    Some(Place {
        part,
        panel,
        widget: focused,
        at,
    })
}

/// The rows among `bound` that run a command, in its order, each with the command.
fn rows(bound: &[(WidgetId, Bound)]) -> Vec<(WidgetId, &Invocation)> {
    let row = |(id, bound)| match bound {
        &Bound::Row {
            run: Some(ref run), ..
        } => Some((id, run)),
        _ => None,
    };
    bound
        .iter()
        .map(|(id, bound)| (*id, bound))
        .filter_map(row)
        .collect()
}

/// What F1 asks the help for, a reference the help resolves: the panel, a side
/// section or the drawer, that holds the keyboard focus; else the Quality Control check that is
/// on, `check`; else the current tool; with no document window, `front` none, Start. The focus is
/// the most specific sign of what one works with: a window always has a tool, and a check often
/// stays on for a whole session.
pub(crate) fn help_context<T: Tree>(
    front: Option<(&mut T, &FrameState)>,
    check: Option<&str>,
) -> String {
    let Some((tree, state)) = front else {
        return ifpdf_view_help::START.to_string();
    };
    let Some(last) = state.last.as_ref() else {
        return ifpdf_view_help::START.to_string();
    };
    if let Some(focused) = tree.focused() {
        for (part, panel, bound) in panels(state, last) {
            let holds = part != Part::Options
                && (bound.iter().any(|(id, _)| *id == focused)
                    || areas(tree, &bound).contains(&focused));
            if holds {
                return format!("panel:{panel}");
            }
        }
    }
    match check {
        Some(check) => format!("check:{check}"),
        None => last.help.clone(),
    }
}

/// The focus given to the text area or the choice from a list at `place` where its own is gone, its
/// part made anew with the same panel there: Tab from one field to the next goes on when the command
/// of the first makes the item of the second anew, and a choice keeps the keys when
/// its own command, or a job's end, makes its panel anew.
fn refocus(tree: &mut (impl Tree + Focus), state: &FrameState, shown: &FrameShown, place: &Place) {
    if tree.edit_id(place.widget, |_| ()).is_some() {
        return;
    }
    let panel = (panels(state, shown).into_iter())
        .find(|(part, panel, _)| *part == place.part && *panel == place.panel);
    let Some((_, _, bound)) = panel else {
        return;
    };
    match &place.at {
        At::Area(at) => {
            if let Some(area) = areas(tree, &bound).get(*at) {
                tree.focus_text(*area);
            }
        }
        At::Choice(command, before) => {
            let choices = choices(tree, &bound).into_iter();
            let mut alike = choices.filter(|(_, of)| of == command);
            if let Some((choice, _)) = alike.nth(*before)
                && tree.focus(choice)
            {
                state.given_back.set(Some(choice));
            }
        }
        At::Row(run, before) => {
            let mut alike = rows(&bound).into_iter().filter(|(_, of)| *of == run);
            if let Some((row, _)) = alike.nth(*before)
                && tree.focus(row)
            {
                state.given_back.set(Some(row));
            }
        }
        At::Late(late) => {
            let same = |list: &&PanelRows| LateRow::of(list, late.index) == *late;
            let row = (long_shown(shown.drawer.as_ref()).filter(same))
                .and_then(|_| state.drawer.rows.get(&late.index))
                .and_then(|row| {
                    row.own
                        .iter()
                        .rfind(|(_, b)| matches!(b, Bound::Row { .. }))
                });
            if let Some((row, _)) = row
                && tree.focus(*row)
            {
                state.given_back.set(Some(*row));
            }
        }
    }
}

/// How many text areas the panel of `place` has, as `shown` has it.
fn fields_beside(
    tree: &mut impl Tree,
    state: &FrameState,
    shown: &FrameShown,
    place: &Place,
) -> usize {
    (panels(state, shown).into_iter())
        .find(|(part, panel, _)| *part == place.part && *panel == place.panel)
        .map_or(0, |(_, _, bound)| areas(tree, &bound).len())
}

/// The place of `widget`, which a press on a swatch took the focus from, among the panels `last`
/// showed, with the number of its panel's fields.
fn place_before(
    tree: &mut impl Tree,
    state: &FrameState,
    last: Option<&FrameShown>,
    widget: WidgetId,
) -> Option<(Place, usize)> {
    let last = last?;
    let place = focused_place(tree, state, last, widget)
        .or_else(|| focused_choice(tree, state, last, None, widget))?;
    let fields = fields_beside(tree, state, last, &place);
    Some((place, fields))
}

/// The focus given back, as the color picker closes, to the widget the press on the swatch took it
/// from, or to the same one of its panel made anew; to none where that is gone: with a field more or
/// less there, another may stand at its place.
fn give_back(
    tree: &mut (impl Tree + Focus),
    state: &FrameState,
    shown: &FrameShown,
    before: Before,
) {
    if tree.focus(before.widget) {
        state.given_back.set(Some(before.widget));
    } else if let Some((place, fields)) = before.place
        && fields_beside(tree, state, shown, &place) == fields
    {
        refocus(tree, state, shown, &place);
    }
}

/// The color picker, its actions bound while it is open.
fn refresh_picker(tree: &mut impl Tree, texts: &Texts, shown: &FrameShown, state: &mut FrameState) {
    let before = state.picker.widget();
    let side = &state.side_rect;
    let of = (texts, state.platform);
    (state.picker).refresh(tree, ROOT, of, shown.picker.as_ref(), side);
    let now = state.picker.widget();
    if now == before {
        return;
    }
    state.bound.retain(|(part, _, _)| *part != Part::Picker);
    if let Some(id) = now {
        state.bound.push((Part::Picker, id, Bound::Picker));
        // The picker is modal: a field's chords stop with it open.
        state.field.set(None);
    }
}

/// A tool's menu: opened as a subwindow attached to the root, its point
/// turned into the window's coordinates, or closed; it takes the focus once the subwindow is in.
fn refresh_menu(
    tree: &mut (impl Tree + Focus),
    texts: &Texts,
    last: Option<&FrameShown>,
    shown: &FrameShown,
    state: &mut FrameState,
) {
    let old = last.and_then(|last| last.tool_menu.as_ref());
    let new = shown.tool_menu.as_ref();
    if old.map(|menu| menu.opening) != new.map(|menu| menu.opening) || last.is_none() {
        if state.menu.take().is_some() {
            tree.edit(ROOT, |mut root| {
                if let Some(id) = root.ctx.get_attached_subwindow::<ToolMenu>() {
                    root.ctx.remove_subwindow(id);
                }
            });
        }
        state.bound.retain(|(part, _, _)| *part != Part::Menu);
        state.menu_focus = false;
        if let Some(menu) = new {
            let MenuAt::Surface([x, y]) = menu.at;
            let at = tree.edit(view::SURFACE, |surface| {
                surface.ctx.to_window(Point::new(x, y))
            });
            let rows = menu_rows(texts, &menu.entries);
            let widget = crate::widgets::tool_menu::new(rows, at);
            state.menu = Some(widget.id());
            state.menu_focus = true;
            state
                .bound
                .push((Part::Menu, widget.id(), Bound::ToolMenu(menu.opening)));
            tree.edit(ROOT, |mut root| {
                root.ctx
                    .create_attached_subwindow(SubwindowType::Other, widget, Point::ZERO);
            });
        }
    }
    if state.menu_focus && state.menu.is_some_and(|id| tree.focus(id)) {
        state.menu_focus = false;
    }
}

/// A tool's menu as the dropdowns draw it: no chords.
fn menu_rows(texts: &Texts, entries: &[ifpdf_view_commands::MenuEntry]) -> Vec<Row> {
    use ifpdf_view_commands::MenuEntry;
    let row = |entry: &MenuEntry| match entry {
        MenuEntry::Run {
            label,
            run,
            checked,
            swatch,
        } => Row::Run {
            title: content::text(texts, label),
            chord: String::new(),
            checked: *checked,
            run: run.clone(),
            swatch: swatch.map(|[r, g, b]| masonry::peniko::Color::from_rgb8(r, g, b)),
        },
        MenuEntry::Submenu { label, entries } => Row::Submenu {
            title: content::text(texts, label),
            rows: menu_rows(texts, entries),
        },
        MenuEntry::Separator => Row::Separator,
    };
    entries.iter().map(row).collect()
}

/// The bindings of a section's or the drawer's widgets: its header's, and per item of a listed
/// content, or the whole content's as one item.
#[derive(Default)]
pub(crate) struct SectionBound {
    header: Vec<(WidgetId, Bound)>,
    items: Vec<Vec<(WidgetId, Bound)>>,
    /// The rows of the drawer's long list by their index, and the list they are in.
    rows: BTreeMap<u32, RowBound>,
    list: Option<WidgetId>,
}

/// The bindings of a row of a long list, and whether it is late.
struct RowBound {
    late: bool,
    own: Vec<(WidgetId, Bound)>,
}

impl SectionBound {
    fn all(&self) -> impl Iterator<Item = (WidgetId, Bound)> {
        let items = self.items.iter().flatten();
        let rows = self.rows.values().flat_map(|row| &row.own);
        self.header.iter().chain(items).chain(rows).cloned()
    }
}

/// A part of the frame a help scene crops to or points at (`scene.rs`).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Spot<'a> {
    /// The document's area.
    Document,
    Toolbar,
    /// The tool options bar: its band of `OPTIONS` at the center column's top. The widget is as
    /// high as the column, its rows from the second on over the document.
    Options,
    /// The status line.
    Status,
    /// The toolbar button of a tool or a command.
    Button(&'a str),
    /// A side panel section, whole or its header.
    Section(&'a str),
    SectionHeader(&'a str),
    /// The open drawer, whole or its title line.
    Drawer(&'a str),
    DrawerTitle(&'a str),
    /// A check's icon in the Quality Control section, or a switch's beside them, by its command.
    Check(&'a str),
}

/// The rectangle `spot` takes in the window, logical pixels; `None` while it is not shown.
pub(crate) fn spot_rect(
    root: &masonry::app::RenderRoot,
    state: &FrameState,
    spot: Spot<'_>,
) -> Option<Rect> {
    let of = |widget: masonry::core::WidgetRef<'_, dyn Widget>| {
        let ctx = widget.ctx();
        let rect = ctx.window_transform().transform_rect_bbox(ctx.border_box());
        (!ctx.is_stashed() && rect.area() > 0.0).then_some(rect)
    };
    let by_id = |id: WidgetId| root.get_widget(id).and_then(of);
    fn tagged<W: Widget + masonry::core::FromDynWidget + ?Sized>(
        root: &masonry::app::RenderRoot,
        tag: WidgetTag<W>,
    ) -> Option<masonry::core::WidgetRef<'_, dyn Widget>> {
        let id = root.get_widget_with_tag(tag)?.id();
        root.get_widget(id)
    }
    // A section's fold button: its header begins with it, its close button ends it.
    let fold = |panel: &str| {
        state.sections.iter().find_map(|section| {
            let fold = section.header.iter().find(|(_, bound)| {
                matches!(bound, Bound::Run(run) if run.id == SECTION_FOLD.as_str()
                    && run.settings.get("id").and_then(serde_json::Value::as_str) == Some(panel))
            })?;
            Some((fold.0, section.header.get(1).map(|(close, _)| *close)))
        })
    };
    let drawer_open = |panel: &str| {
        let last = state.last.as_ref()?.drawer.as_ref()?;
        (last.id == panel).then_some(())
    };
    match spot {
        Spot::Document => tagged(root, view::SURFACE).and_then(of),
        Spot::Toolbar => tagged(root, TOOLBAR_ROW).and_then(of),
        Spot::Options => tagged(root, OPTIONS_ROW).and_then(of).map(|rect| {
            Rect::new(
                rect.x0,
                rect.y0,
                rect.x1,
                rect.y0 + OPTIONS.min(rect.height()),
            )
        }),
        Spot::Status => tagged(root, STATUS_LINE).and_then(of),
        Spot::Button(id) => state.bound.iter().find_map(|(part, widget, bound)| {
            let run = match bound {
                Bound::Run(run) | Bound::Twice { run, .. } => run,
                _ => return None,
            };
            let named = run.settings.get("id").and_then(serde_json::Value::as_str);
            let hits = run.id == id
                || (run.id == ifpdf_view_commands::TOOL_PICK.as_str() && named == Some(id));
            (*part == Part::Toolbar && hits)
                .then(|| by_id(*widget))
                .flatten()
        }),
        Spot::SectionHeader(panel) => {
            let (fold, close) = fold(panel)?;
            let header = by_id(fold)?;
            Some(
                close
                    .and_then(by_id)
                    .map_or(header, |close| header.union(close)),
            )
        }
        Spot::Section(panel) => {
            let (fold, _) = fold(panel)?;
            let side = tagged(root, SIDE)?;
            let section = side
                .children()
                .into_iter()
                .find(|child| child.find_widget_by_id(fold).is_some())?;
            of(section)
        }
        Spot::Drawer(panel) => {
            drawer_open(panel)?;
            tagged(root, DRAWER).and_then(of)
        }
        Spot::DrawerTitle(panel) => {
            drawer_open(panel)?;
            let drawer = tagged(root, DRAWER)?;
            drawer.children().into_iter().next().and_then(of)
        }
        Spot::Check(check) => state.bound.iter().find_map(|(part, widget, bound)| {
            let Bound::Run(run) = bound else {
                return None;
            };
            let named = run.settings.get("id").and_then(serde_json::Value::as_str);
            let hits = run.id == check
                || (run.id == ifpdf_view_commands::CHECK_PICK.as_str() && named == Some(check));
            (*part == Part::Sections && hits)
                .then(|| by_id(*widget))
                .flatten()
        }),
    }
}

/// Puts a text on the bench's clipboard; the application's way is `Driver::copy`.
#[cfg(any(test, feature = "testing"))]
#[allow(clippy::disallowed_methods)]
pub(crate) fn copy(tree: &mut impl Tree, text: String) {
    tree.edit(view::SURFACE, |mut surface| surface.ctx.set_clipboard(text));
}

/// The items of a section or the drawer that differ from the last frame's, by index, when only items differ:
/// the same title, fold and mode, unfolded, a listed content of the same length.
/// `None`: the panel is rebuilt whole.
fn items_changed<'a>(old: &PanelShown, new: &'a PanelShown) -> Option<Vec<(usize, &'a Content)>> {
    let same = old.title == new.title
        && old.folded == new.folded
        && !new.folded
        && old.full_mode == new.full_mode
        && old.full == new.full;
    match (&old.content, &new.content) {
        // The whole content one item: its rows alone differ at almost every move.
        (Content::Rows(a), Content::Rows(b)) if same && a.list() == b.list() => {
            Some((a != b).then_some((0, &new.content)).into_iter().collect())
        }
        (Content::List(a), Content::List(b)) if same && a.len() == b.len() => Some(
            a.iter()
                .zip(b)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(at, (_, b))| (at, b))
                .collect(),
        ),
        _ => None,
    }
}

/// The items of a panel's content: a list's own, a long list alone as one, none of another content.
fn listed_items(content: &Content) -> &[Content] {
    match content {
        Content::List(items) => items,
        Content::Rows(_) => std::slice::from_ref(content),
        _ => &[],
    }
}

/// Brings the `changed` items of a listed panel from `old` to `new`, for a section and the drawer
/// alike: an item whose texts alone differ keeps its widgets, any other is made again.
fn update_items(
    texts: &Texts,
    items: &mut WidgetMut<'_, Flex>,
    old: &PanelShown,
    new: &PanelShown,
    changed: Vec<(usize, &Content)>,
    rows: bool,
    bound: &mut SectionBound,
) {
    let (old_items, new_items) = (listed_items(&old.content), listed_items(&new.content));
    debug_assert_eq!(old.id, new.id, "one panel's items");
    for (at, item) in changed {



        if let (Some(before), Some(slot)) = (old_items.get(at), bound.items.get(at)) {
            let ids: Vec<WidgetId> = slot
                .iter()
                .filter(|(_, b)| b.in_place())
                .map(|(id, _)| *id)
                .collect();
            let mut now = Vec::new();
            shows(texts, item, &mut now);
            if ids.len() == now.len() && blank(before) == blank(item) {
                for (id, now) in ids.into_iter().zip(now) {
                    items.ctx.mutate_later(id, move |widget| show(widget, now));
                }
                continue;
            }
        }
        let mut item_bound = Vec::new();
        let widget = section_item(
            texts,
            item,
            Stands::of(new_items, at, rows),
            &mut item_bound,
        );
        Flex::set_fixed(items, at, widget);
        if let Some(slot) = bound.items.get_mut(at) {
            *slot = item_bound;
        }
    }
}

/// The text of a panel's mode button, "More" or, while full, "Less"; none without a full mode.
fn mode_text(texts: &Texts, panel: &PanelShown) -> Option<String> {
    let id = if panel.full {
        "section-less"
    } else {
        "section-more"
    };
    (panel.full_mode).then(|| content::text(texts, &ifpdf_view_commands::Text::Key(key(id))))
}

/// What a panel's mode button runs.
fn mode_run(panel: &PanelShown) -> Bound {
    Bound::Run(Invocation {
        id: SECTION_FULL.as_str().to_string(),
        settings: json!({ "id": panel.id }),
    })
}

/// The run of a "?": the help at `help`, a reference (`panel:view.inks`).
fn help_run(help: &str) -> Bound {
    Bound::Run(Invocation {
        id: HELP_SHOW.as_str().to_string(),
        settings: json!({ "page": help }),
    })
}

/// The "?" of a header brought to `help` in place, its widgets kept: the Quality Control section's
/// follows the check that is on.
fn rebind_help(bound: &mut SectionBound, help: &str) {
    for (_, run) in &mut bound.header {
        if matches!(run, Bound::Run(asked) if asked.id == HELP_SHOW.as_str()) {
            *run = help_run(help);
        }
    }
}

/// A listed content: a column of one widget per item, so an item can be rebuilt alone.
fn listed(
    texts: &Texts,
    items: &[Content],
    rows: bool,
    bound: &mut SectionBound,
) -> NewWidget<Flex> {
    let mut list = Flex::column().cross_axis_alignment(if rows {
        CrossAxisAlignment::Stretch
    } else {
        CrossAxisAlignment::Start
    });
    for (at, item) in items.iter().enumerate() {
        let mut item_bound = Vec::new();
        let stands = Stands::of(items, at, rows);
        list = list.with_fixed(section_item(texts, item, stands, &mut item_bound));
        bound.items.push(item_bound);
    }
    let list = NewWidget::new(list);
    match items.first() {
        _ if rows => list.with_props(Gap::ZERO),
        // A tool's settings stand 4 apart, 10 under the icons.
        Some(Content::Palette(_)) => list.with_props(Gap::new(4.0.px())),
        Some(Content::Navigator(_)) => list.with_props(Gap::new(6.0.px())),
        _ => list,
    }
}

/// A content that is no list: its widget, its bindings as one item.
fn whole(texts: &Texts, content: &Content, bound: &mut SectionBound) -> NewWidget<dyn Widget> {
    let mut item_bound = Vec::new();
    let widget = content::build(texts, content, false, &mut item_bound);
    bound.items.push(item_bound);
    widget
}

/// A section: a column of its header and, unfolded, its content.
fn section_widget(texts: &Texts, panel: &PanelShown) -> (NewWidget<Flex>, SectionBound) {
    let text = |id: &str| content::text(texts, &ifpdf_view_commands::Text::Key(key(id)));
    let mode = mode_text(texts, panel);
    let own = panel.window.map(|_| text("panel-show-window"));
    let (header, [fold, close, help], mode, window) = section::header(
        &panel.title,
        panel.folded,
        [
            &text("frame-fold"),
            &text("frame-close"),
            &text("frame-help"),
        ],
        mode.as_deref(),
        own.as_deref(),
    );
    let run = |id: &str, settings| Invocation {
        id: id.to_string(),
        settings,
    };
    let mut bound = SectionBound::default();
    bound.header.push((
        fold,
        Bound::Run(run(SECTION_FOLD.as_str(), json!({ "id": panel.id }))),
    ));
    bound.header.push((
        close,
        Bound::Run(run(
            WINDOW_SECTION.as_str(),
            json!({ "id": panel.id, "open": false }),
        )),
    ));
    bound.header.extend(mode.map(|id| (id, mode_run(panel))));
    bound.header.push((help, help_run(&panel.help)));
    if let (Some(id), Some(command)) = (window, panel.window) {
        bound
            .header
            .push((id, Bound::Run(run(command, json!({ "on": true })))));
    }
    let mut column = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_fixed(header);
    if !panel.folded {
        let content = match &panel.content {
            // A row of a sortable list let go outside the listed items is canceled.
            Content::List(items) => {
                let list = listed(texts, items, holds_rows(&panel.content), &mut bound);
                NewWidget::new(DropArea::new(list)).erased()
            }
            other => whole(texts, other, &mut bound),
        };
        column = column.with_fixed(NewWidget::new(SizedBox::new(content)).with_props(
            if holds_rows(&panel.content) {
                Padding::from_vh(4.0.px(), 0.0.px())
            } else {
                Padding::from_vh(4.0.px(), 8.0.px())
            },
        ));
    }
    let column = NewWidget::new(column).with_props(Gap::new(SECTIONS.px()));
    (column, bound)
}

/// Whether a section's listed content holds rows: then the
/// rows stand back to back across the section's width, the other items 4 in from its left, the
/// first after a row 8 under it.
fn holds_rows(content: &Content) -> bool {
    matches!(content, Content::List(items) if items.iter().any(|item| matches!(item, Content::Row { .. })))
}

/// The height of the hairline over the repeat's lines, the line in its middle.
const RULE: f64 = 5.0;

/// The height of a line of a panel's text: the toolkit's 15 at 1.2.
const LINE: f64 = 18.0;

/// A note right under a row of a drawer says something of that row, so it stands nearer to it than
/// to what follows: its first line this far under the row, both by their middles, and the next row
/// or heading [`NOTE_OVER`] under its last line.
const NOTE_UNDER: f64 = 18.0;
const NOTE_OVER: f64 = 24.0;

/// How much nearer than the list's gap the item at `at` of a drawer stands to the one above it:
/// notes one after another under a row are one text, line under line. A text shown whole right under
/// a row is its note too, but the next one is a text of its own and keeps the list's gap.
/// A note after a tree is of the whole tree and not of its last row, so it keeps the gap as well.
fn nearer(items: &[Content], at: usize) -> f64 {
    let note = |item: &&Content| matches!(item.told(), Content::Note(_));
    let before = items.get(..at).unwrap_or_default();
    let notes = before.iter().rev().take_while(note).count();
    let whole = matches!(before.last().map(Content::told), Some(Content::Whole(_)));
    let under = notes + usize::from(whole);
    if !matches!(
        before.iter().rev().nth(under),
        Some(Content::Row { tree: None, .. })
    ) {
        return 0.0;
    }
    let gap = DEFAULT_GAP.get();
    match (items.get(at).map(Content::told), under) {
        (Some(Content::Note(_) | Content::Whole(_)), 0) => (ROW + LINE) / 2.0 + gap - NOTE_UNDER,
        (Some(Content::Note(_)), _) if !whole => gap,
        (Some(Content::Row { .. }), 1..) => (LINE + ROW) / 2.0 + gap - NOTE_OVER,
        (Some(Content::Heading { .. }), 1..) => LINE + gap - NOTE_OVER,
        _ => 0.0,
    }
}

/// Whether every item of a drawer stands in `new` as far under the one above it as in `old`: an
/// item made again alone leaves the next one where it stands.
fn stand_alike(old: &PanelShown, new: &PanelShown) -> bool {
    match (&old.content, &new.content) {
        (Content::List(old), Content::List(new)) => {
            (0..new.len()).all(|at| nearer(old, at) == nearer(new, at))
        }
        _ => true,
    }
}

/// An item of a drawer that stands `by` nearer to the one above it than the list's gap: it begins
/// that much over its own place, and takes that much less of the list.
struct Nearer {
    child: WidgetPod<dyn Widget>,
    by: f64,
}

impl Widget for Nearer {
    type Action = masonry::core::NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.child);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let length = ctx.redirect_measurement(&mut self.child, axis, cross_length);
        match axis {
            Axis::Horizontal => length,
            Axis::Vertical => (length.get() - self.by).max(0.0).px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let whole = Size::new(size.width, size.height + self.by);
        ctx.run_layout(&mut self.child, whole);
        ctx.place_child(&mut self.child, Point::new(0.0, -self.by));
        ctx.derive_baselines(&self.child);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.child.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Nearer", id = id.trace())
    }
}

/// How an item of a section stands among the others.
#[derive(Clone, Copy)]
struct Stands {
    /// In a list of rows.
    rows: bool,
    /// The last, or over a hairline.
    last: bool,
    /// Under the icons of the tools, after their settings or with none.
    tools: bool,
    /// Nearer to the item above it than the list's gap ([`nearer`]).
    nearer: f64,
}

impl Stands {
    fn of(items: &[Content], at: usize, rows: bool) -> Stands {
        Stands {
            rows,
            last: items.get(at + 1).is_none_or(|next| *next == Content::Rule),
            tools: matches!(items.first(), Some(Content::Palette(_))),
            nearer: if rows { 0.0 } else { nearer(items, at) },
        }
    }
}

/// A listed item of a section or the drawer: in a section's list of rows, an item other than a row
/// is padded; the icons of the tools keep 6 more to the settings under them, so not where
/// they are the `last`; the hairline under them or their settings is 6 under, in [`RULE`]. An item
/// of a drawer is [`Nearer`] to the one above it where a note stands under a row.
fn section_item(
    texts: &Texts,
    item: &Content,
    Stands {
        rows,
        last,
        tools,
        nearer,
    }: Stands,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let widget = match item {
        // Its text wrapped at the panel's edge, so a narrow side panel keeps its width,
        // a tool's checkbox too.
        Content::Toggle {
            label,
            on,
            run,
            enabled,
            hint: None,
        } => {
            let text = content::text(texts, label);
            content::toggle(&text, (*on, *enabled), run, LineBreaking::WordWrap, bound)
        }
        Content::Button {
            label,
            run,
            enabled,
        } if !rows => content::wrapped_button(&content::text(texts, label), *enabled, run, bound),
        _ => content::build(texts, item, false, bound),
    };
    if nearer > 0.0 {
        let child = widget.to_pod();
        return NewWidget::new(Nearer { child, by: nearer }).erased();
    }
    if matches!(item, Content::Palette(_)) && !last {
        let icons = NewWidget::new(SizedBox::new(widget));
        return icons.with_props(Padding::bottom(6.0.px())).erased();
    }
    if tools && *item == Content::Rule {
        return NewWidget::new(SizedBox::new(widget).height(RULE.px())).erased();
    }
    if !rows
        || matches!(
            item,
            Content::Row { .. } | Content::Sortable { .. } | Content::SubstrateRow { .. }
        )
    {
        return widget;
    }
    // A button at its own width under the toggle's text.
    let (widget, left) = match item {
        Content::Button { .. } => (
            NewWidget::new(Flex::row().with_fixed(widget)).erased(),
            32.0,
        ),
        _ => (widget, 4.0),
    };
    NewWidget::new(SizedBox::new(widget))
        .with_props(Padding {
            top: 8.0.px(),
            bottom: 0.0.px(),
            left: left.px(),
            right: 0.0.px(),
        })
        .erased()
}

/// What a widget's action asks of the shell: a bound widget runs what it is bound to; the
/// empty view's button and the surface go to the view.
pub(crate) fn input_of(
    state: &FrameState,
    widget: WidgetId,
    action: ErasedAction,
) -> Option<Input> {
    if let Some(PressedAgain(run)) = action.downcast_ref() {
        return Some(Input::Again(run.clone()));
    }
    if widget == state.zoom || widget == state.page {
        return field_input(state, widget, action);
    }
    let (part, bound) = state
        .bound
        .iter()
        .find(|(_, id, _)| *id == widget)
        .map(|(part, _, bound)| (*part, bound.clone()))
        .unzip();
    match bound {
        Some(Bound::Run(run)) => Some(Input::Run(run)),
        Some(Bound::CloseNotice) => Some(Input::CloseNotice),
        Some(Bound::Twice { run, twice }) => {
            let second = (action.downcast::<Pressed>()).is_ok_and(|pressed| pressed.twice);
            Some(Input::Run(if second { twice } else { run }))
        }
        // A form's field in a section is no field in use: no chord is taken from it.
        Some(bound @ (Bound::Amount { .. } | Bound::Count { .. } | Bound::Field { .. })) => {
            let (text, left) = match *action.downcast::<AmountAct>().ok()? {
                AmountAct::Focused => {
                    if !matches!(bound, Bound::Field { .. }) {
                        state.field.set(Some(widget));
                    }
                    return None;
                }
                AmountAct::Left(text) => {
                    state.left(widget);
                    (text?, true)
                }
                AmountAct::Entered(text) => (text, false),
            };
            typed_input(state, bound, &text, left)
        }
        Some(bound @ Bound::Entry { .. }) => match *action.downcast::<ZoomAct>().ok()? {
            ZoomAct::Focused => {
                state.field.set(Some(widget));
                None
            }
            ZoomAct::Left(text) => {
                state.left(widget);
                typed_input(state, bound, &text?, true)
            }
            ZoomAct::Escape | ZoomAct::Pressed => None,
            ZoomAct::Entered(text) => typed_input(state, bound, &text, false),
            ZoomAct::List(run) => Some(Input::Run(run)),
        },
        Some(Bound::Pick) => match *action.downcast::<ZoomAct>().ok()? {
            ZoomAct::List(run) => Some(Input::Run(run)),
            ZoomAct::Focused => {
                if state.given_back.take() != Some(widget) {
                    state.focused.set(Some(widget));
                }
                None
            }
            _ => None,
        },
        Some(Bound::Split(face)) => match *action.downcast::<ZoomAct>().ok()? {
            ZoomAct::List(run) => Some(Input::Run(run)),
            ZoomAct::Pressed => Some(Input::Run(face)),
            _ => None,
        },
        Some(Bound::Width(place)) => {
            // The end of a drag. The width is the drawn one: in a narrowed window the stored one is
            // wider than what the boundary shows.
            action.downcast::<Dragged>().ok()?;
            state.drag.take()?;
            let (drawer, side) = state.drawn.get();
            let width = if place == "drawer" { drawer } else { side };
            Some(Input::Run(Invocation {
                id: WINDOW_WIDTH.as_str().to_string(),
                settings: json!({ "place": place, "width": width }),
            }))
        }
        Some(Bound::Menu) => {
            let picked = action.downcast::<Picked>().ok()?;
            Some(Input::Menu(picked.0))
        }
        Some(Bound::Swatch(run)) => {
            let pressed = action.downcast::<SwatchPressed>().ok()?;
            state.pressed.set(pressed.focused);
            // The picker's top at the row's: the swatch stands 4 down in its row.
            let top = pressed.top - (ROW - 16.0) / 2.0;
            if run.id == SUBSTRATE_PICKER {
                return Some(Input::Picker(PickerInput::OpenSubstrate { top }));
            }
            if run.id == MARK_PICKER {
                // A color's cell is as high as its row. The options bar's swatch opens it under
                // itself; a section's by the section's rule.
                let command = crate::picker::mark_command(&run)?;
                let corner = [pressed.corner.x, pressed.corner.y];
                let corner = (part == Some(Part::Options)).then_some(corner);
                let top = pressed.top;
                let open = PickerInput::OpenMark {
                    command,
                    top,
                    corner,
                    panel: None,
                };
                return Some(Input::Picker(open));
            }
            if run.id != INK_PICKER {
                return Some(Input::Run(run));
            }
            let ink = run.settings.get("ink")?.as_str()?.to_string();
            Some(Input::Picker(PickerInput::Open { ink, top }))
        }
        Some(Bound::Picker) => {
            let input = action.downcast::<PickerInput>().ok()?;
            Some(Input::Picker(*input))
        }
        Some(Bound::ToolMenu(opening)) => {
            let closed = action.downcast::<Closed>().ok()?;
            Some(Input::MenuClosed {
                opening,
                run: closed.0,
            })
        }
        Some(Bound::Sortable(run)) => {
            // A row let go inside the Inks section (its `DropArea` let the action through) and
            // inside the side panel moves; elsewhere the drag is canceled.
            let dropped = action.downcast::<Dropped>().ok()?;
            let inside = state.side_rect.get().contains(dropped.at);
            inside.then(|| Input::Run(run(&dropped.key, dropped.to)))
        }
        Some(Bound::Row {
            run,
            context,
            hover,
        }) => {
            // A row's hover: `enter` as the pointer comes onto it,
            // `leave` as it goes off.
            // The `leave` of a row other than the one entered last comes after that one's
            // `enter`: it would take the newer row's drawing away, so it runs nothing.
            let click = match *action.downcast::<RowAct>().ok()? {
                RowAct::Click(click) => click,
                RowAct::Hover(on) => {
                    let hover = hover?;
                    let mut hovered = state.hovered.borrow_mut();
                    if on {
                        *hovered = Some((widget, hover.leave));
                        return Some(Input::Hover(hover.enter));
                    }
                    let (_, leave) = hovered.take_if(|(row, _)| *row == widget)?;
                    return Some(Input::Hover(leave));
                }
                RowAct::Focused => {
                    if state.given_back.take() != Some(widget) {
                        state.focused.set(Some(widget));
                    }
                    return None;
                }
            };
            state.clicked.set(None);
            // a right click, or on macOS a Control-click, shows the ink alone.
            let secondary = click.secondary || (click.control && state.platform == Platform::MacOs);
            state.second.clicked(run.as_ref().filter(|_| !secondary));
            match click.again {
                _ if secondary => context.map(Input::Run),
                true => run.map(Input::Again),
                false => run.map(Input::Run),
            }
        }
        Some(Bound::Navigate) => Some(Input::Navigate(*action.downcast().ok()?)),
        Some(Bound::Thumbnails(run)) => match *action.downcast::<Act>().ok()? {
            Act::Go { page, .. } => {
                content::with_number(run, "page".to_string(), page as f64).map(Input::Run)
            }
            Act::Near(near) => Some(Input::Near(near)),
        },
        Some(Bound::Rows) => Some(Input::RowsNear(*action.downcast().ok()?)),
        Some(Bound::Picture { panel, id }) => Some(Input::Picture {
            panel,
            id,
            own_window: false,
            done: *action.downcast().ok()?,
        }),
        Some(Bound::Slide(run, key, max)) => match *action.downcast::<NavigatorAct>().ok()? {
            NavigatorAct::Slide(at) => content::with_number(run, key, at * max).map(Input::Run),
            _ => None,
        },
        Some(Bound::Rail(run, key, range)) => match *action.downcast::<NavigatorAct>().ok()? {
            NavigatorAct::Slide(at) => content::railed(run, key, range, at).map(Input::Run),
            _ => None,
        },
        Some(Bound::Graph(runs)) => {
            let act = action.downcast::<GraphAct>().ok()?;
            let (run, key) = runs.into_iter().nth(act.mark)?;
            content::with_number(run, key, act.percent).map(Input::Run)
        }
        Some(
            Bound::Meter
            | Bound::Cells
            | Bound::Note
            | Bound::Tip
            | Bound::Explain
            | Bound::Choice
            | Bound::Stepped(..),
        ) => None,
        None => view::input_of(action, widget == state.open),
    }
}

/// What a field's `text` runs by its binding, at Enter or `left` in it when its focus went;
/// where it runs, a left text marks the next
/// refresh to keep the focus in the fields' place.
fn typed_input(state: &FrameState, bound: Bound, text: &str, left: bool) -> Option<Input> {
    let run = typed_run(bound, text, left)?;
    if left {
        state.typed.set(true);
    }
    Some(Input::Run(run))
}

/// The text typed in the field `id` and not taken yet, the value in effect shown in it again: for a
/// chord taken from it and for its window's close. The toolbar's fields, which have no binding, and
/// a tool's own are one widget, a number another, a form's text a third.
fn take_edit(tree: &mut impl Tree, id: WidgetId, bound: Option<&Bound>) -> Option<String> {
    let take = |mut widget: WidgetMut<'_, dyn Widget>| match bound {
        None | Some(Bound::Entry { .. }) => ZoomField::take(&mut widget.downcast()),
        Some(Bound::Amount { .. } | Bound::Count { .. }) => Amount::take(&mut widget.downcast()),
        Some(Bound::Field { .. }) => Typed::take(&mut widget.downcast()),
        _ => None,
    };
    tree.edit_id(id, take).flatten()
}

/// What the field being typed in among `bound` runs as its window closes: what it runs when the
/// focus leaves it. Nothing where the text is no value of it, or
/// where Enter alone enters it (a new printing method's name).
pub(crate) fn closing_run<'a>(
    tree: &mut impl Tree,
    bound: impl Iterator<Item = (WidgetId, &'a Bound)>,
) -> Option<Invocation> {
    let mut fields = bound.filter(|(_, bound)| {
        let entered = matches!(
            bound,
            Bound::Entry {
                entered: Some(_),
                ..
            }
        );
        !entered
    });
    fields.find_map(|(id, bound)| {
        let text = take_edit(tree, id, Some(bound))?;
        typed_run(bound.clone(), &text, true)
    })
}

/// The same of a field in any window.
pub(crate) fn typed_run(bound: Bound, text: &str, left: bool) -> Option<Invocation> {
    match bound {
        Bound::Amount {
            run,
            key,
            decimals,
            length,
            range,
        } => content::amount(run, key, (decimals, length), range, text),
        Bound::Count { run, key, given } => content::count(run, key, &given, text),
        Bound::Entry {
            run,
            key,
            length,
            angle,
            given,
            entered,
        } => content::entry(run, key, (length, angle), &given, (text, left), entered),
        Bound::Field { run, key } if left => content::left(run, key, text.to_string()),
        Bound::Field { run, key } => Some(content::entered(run, key, text.to_string())),
        _ => None,
    }
}

/// A key the field in use would type that runs as a chord instead:
/// only while a field has the focus and no picker is
/// open, but for the steps of an ink's opacity in the picker; a chord by [`field_chord`]. Alt+Down in the zoom field or a tool's or a panel's own is
/// taken too: it opens the field's list.
///
/// Before all that, field or not, Escape while a panel's boundary is dragged ([`drag_key`]), and
/// where the bar is in the window Alt and the letter of one of its menus ([`bar_menu`]).
pub(crate) fn takes_key(
    state: &FrameState,
    event: &KeyboardEvent,
    bound: impl Fn(Chord) -> bool,
) -> Option<(Chord, KeyEvent)> {
    if let Some(taken) = drag_key(state, event) {
        return Some(taken);
    }
    if state.picker.widget().is_some() {
        let step = crate::keys::of(event).filter(|(chord, _)| step_chord(*chord));
        return step.filter(|_| state.picker.in_percent());
    }
    let taken = crate::keys::of(event);
    if let Some(taken) = taken.filter(|(chord, key)| bar_menu(state, *chord, key).is_some()) {
        return Some(taken);
    }
    state.field.get()?;
    if let Some(step) = stepped(field_bound(state), event) {
        return Some(step);
    }
    if let Some(taken) = crate::keys::of(event).filter(|(chord, _)| opens_list(*chord)) {
        return list_field(state).map(|_| taken);
    }
    field_chord(event, bound)
}

/// The number of the bar's menu that Alt and a letter open ([`menu_of`]): none with other modifiers,
/// nor while a tool's menu is open. The bar is in the window on Linux alone.
fn bar_menu(state: &FrameState, chord: Chord, key: &KeyEvent) -> Option<usize> {
    let asks = state.platform == Platform::Linux
        && state.menu.is_none()
        && chord.mods == Mods::ALT
        && !key.text.is_empty();
    (asks.then(|| menu_of(&state.letters, &key.text, chord.key)))?
}

/// Escape while a panel's boundary is dragged, which ends the drag ([`run_taken`]), then its repeats
/// and its release, which do nothing: taken before the widgets, so the focus has no part in it.
fn drag_key(state: &FrameState, event: &KeyboardEvent) -> Option<(Chord, KeyEvent)> {
    if event.code != Code::Escape {
        return None;
    }
    let first = event.state == KeyState::Down && !event.repeat;
    let taken = state.drag.get().is_some() || state.escaped.get() && !first;
    state.escaped.set(taken && event.state == KeyState::Down);
    let key = KeyEvent {
        key: Key::Escape,
        mods: Mods::NONE,
        text: String::new(),
    };
    taken.then(|| (Chord::new(Mods::NONE, Key::Escape), key))
}

/// The chord a field in use gives away in every window: a key down with Primary or Control held (on
/// macOS a person's own chord may have Control alone, and no menu item carries it), a character key, a chord the registry or a tool binds (`bound`), its character not a, c, v, x or z (the text
/// area's select all, copy, cut, the window's paste).
/// With Shift, a is given away too. The chord is by the key's sign ([`crate::keys::Presses::own`]),
/// under a layout of another alphabet by its place, and so is the undo's: it never runs a command of
/// the page from a field. What stays and types nothing is dropped after ([`crate::keys::types_nothing`]).
pub(crate) fn field_chord(
    event: &KeyboardEvent,
    bound: impl Fn(Chord) -> bool,
) -> Option<(Chord, KeyEvent)> {
    let Logical::Character(text) = &event.key else {
        return None;
    };
    let is = |letter: &str| text.eq_ignore_ascii_case(letter);
    if ["c", "v", "x", "z"].into_iter().any(is) || is("a") && !event.modifiers.shift() {
        return None;
    }
    let (chord, key) = crate::keys::of(event)?;
    let held = chord.mods.primary || chord.mods.control;
    (held && chord.key != Key::Z && bound(chord)).then_some((chord, key))
}

/// What becomes of a key that no field in use gave away, where a text field of any window has the
/// keys: a chord of [`field_chord`] runs, as one from a field in use does, and
/// any other that types nothing ([`crate::keys::types_nothing`]) is dropped. None: the field gets it.
pub(crate) fn not_typed(
    event: &KeyboardEvent,
    bound: impl Fn(Chord) -> bool,
) -> Option<Option<(Chord, KeyEvent)>> {
    let chord = field_chord(event, bound);
    (chord.is_some() || crate::keys::types_nothing(event)).then_some(chord)
}

/// The field in use where it is one that may have a list.
fn list_field(state: &FrameState) -> Option<WidgetId> {
    let id = state.field.get()?;
    let entry =
        |(_, b, bound): &(_, WidgetId, Bound)| *b == id && matches!(bound, Bound::Entry { .. });
    (id == state.zoom || state.bound.iter().any(entry)).then_some(id)
}

/// The bindings of the field in use.
fn field_bound(state: &FrameState) -> impl Iterator<Item = &Bound> {
    let field = state.field.get();
    (state.bound.iter())
        .filter(move |(_, id, _)| Some(*id) == field)
        .map(|(_, _, bound)| bound)
}

/// Up or Down, with Shift or not, in the field in use of any window, bound by `field`, where it is
/// one of `Content::Stepped`: taken before the text area moves its caret, so
/// the value in effect is stepped ([`step_run`]).
pub(crate) fn stepped<'a>(
    mut field: impl Iterator<Item = &'a Bound>,
    event: &KeyboardEvent,
) -> Option<(Chord, KeyEvent)> {
    let steps = field.any(|bound| matches!(bound, Bound::Stepped(..)));
    let (chord, key) = crate::keys::of(event)?;
    (steps && step_chord(chord)).then_some((chord, key))
}

/// Up or Down, with Shift or not.
fn step_chord(chord: Chord) -> bool {
    let mods = chord.mods;
    let arrow = matches!(chord.key, Key::Up | Key::Down);
    arrow && !mods.primary && !mods.alt && !mods.control
}

/// What the value in effect of a stepped field, bound by `field`, moved by one step runs:
/// Up adds, Down takes away, the first step, with Shift the second, no
/// further than the end of the field's range; nothing where that is the same value. None for another
/// chord or field.
pub(crate) fn step_run<'a>(
    field: impl Iterator<Item = &'a Bound>,
    chord: Chord,
) -> Option<Option<Invocation>> {
    let (mut steps, mut amount) = (None, None);
    for bound in field {
        match bound {
            Bound::Stepped(value, step) => steps = Some((*value, *step)),
            Bound::Amount {
                run, key, range, ..
            } => amount = Some((run, key, *range)),
            _ => {}
        }
    }
    let ((value, [small, large]), (run, key, range)) = steps.zip(amount)?;
    let by = if chord.mods.shift { large } else { small };
    let by = match chord.key {
        Key::Up => by,
        Key::Down => -by,
        _ => return None,
    };
    let to = range.map_or(value + by, |[least, most]| (value + by).clamp(least, most));
    let run = (to != value).then(|| content::with_number(run.clone(), key.clone(), to));
    Some(run.flatten())
}

/// Of the bindings `bound` of the Settings window or a panel's own, those of its field in use.
pub(crate) fn of_field<'a>(
    bound: impl Iterator<Item = (WidgetId, &'a Bound)>,
    field: Option<WidgetId>,
) -> impl Iterator<Item = &'a Bound> {
    let own = bound.filter(move |(id, _)| Some(*id) == field);
    own.map(|(_, bound)| bound)
}

/// What a step of the number of `field`, the field in use of the Settings window or a panel's own
/// among `bound`, runs ([`step_run`]), a text typed in it dropped; the focus stays in the field. None
/// where `chord` is no step of it.
pub(crate) fn step_in<'a>(
    tree: &mut impl Tree,
    bound: impl Iterator<Item = (WidgetId, &'a Bound)>,
    field: Option<WidgetId>,
    chord: Chord,
) -> Option<Option<Invocation>> {
    let run = step_run(of_field(bound, field), chord)?;
    tree.edit_id(field?, |mut field| {
        Amount::restore(&mut field.downcast::<Amount>());
    });
    Some(run)
}

/// Whether a row offered now holds a chord.
pub(crate) fn bound_chord(shell: &Shell, chord: Chord) -> bool {
    shell.session().shortcuts().run_of(chord).is_some()
}

/// A chord [`takes_key`] took from the field in use: the field's edit taken as its leaving takes
/// it, the value in effect shown, then the shell runs the key; the focus stays in
/// the field. One from a field of the picker ([`not_typed`]) leaves what is typed there. The key of a list opens it, which drops the edit. The application's `Signal::Key` and
/// the test bench's keys (`Bench::key_event`) both come here; `repeat`: of a held key.
pub(crate) fn run_taken(
    tree: &mut (impl Tree + Focus),
    state: &FrameState,
    shell: &mut Shell,
    window: ifpdf_view_commands::WindowId,
    chord: Chord,
    event: &KeyEvent,
    repeat: bool,
) {
    // No field gives Escape away: it is a drag's ([`drag_key`]).
    if chord.key == Key::Escape {
        tree.edit(ROOT, |mut root| FrameRoot::stop_drag(&mut root));
        return;
    }
    if state.picker.widget().is_none()
        && let Some(menu) = bar_menu(state, chord, event)
    {
        // A field's open list has all keys, as the bar's own menu has all but these.
        if !repeat && !list_open(tree, state) {
            let bar = tree.edit(MENUS, |bar| bar.ctx.widget_id());
            tree.focus(bar);
            tree.edit(MENUS, |mut bar| MenuBar::open(&mut bar, menu));
        }
        return;
    }
    if let Some(id) = state.picker.widget().filter(|_| step_chord(chord)) {
        let take =
            |mut picker: WidgetMut<'_, dyn Widget>| Picker::take_percent(&mut picker.downcast());
        let step = PickerInput::OpacityStep {
            up: chord.key == Key::Up,
            greater: chord.mods.shift,
            text: tree.edit_id(id, take).flatten(),
        };
        shell.input(window, Input::Picker(step));
        return;
    }
    if opens_list(chord)
        && let Some(id) = list_field(state)
    {
        tree.open_list(id);
        return;
    }
    if let Some(id) = state.field.get() {
        let bound = (state.bound.iter())
            .find(|(_, b, _)| *b == id)
            .map(|(_, _, bound)| bound.clone());
        let toolbar = id == state.zoom || id == state.page;
        if let Some(run) = step_run(field_bound(state), chord) {
            // The edit dropped, the value in effect stepped; the focus stays in the field.
            take_edit(tree, id, bound.as_ref());
            if let Some(run) = run {
                state.typed.set(true);
                shell.input(window, Input::Run(run));
            }
            return;
        }
        let text = take_edit(tree, id, bound.as_ref());
        let input = match (text, bound) {
            (Some(text), _) if toolbar => field_typed(state, id, &text),
            (Some(text), Some(bound)) => typed_input(state, bound, &text, true),
            _ => None,
        };
        if let Some(input) = input {
            shell.input(window, input);
        }
    }
    if !repeat || shell.repeats(chord) {
        shell.key(window, chord, event);
    }
}

/// The action of the toolbar's zoom field or page field, `field`: Enter and leaving with a typed
/// text run the field's command where the text is a value of it ([`field_run`]); Escape runs
/// nothing; a row of the list runs its invocation.
fn field_input(state: &FrameState, field: WidgetId, action: ErasedAction) -> Option<Input> {
    let act = action.downcast::<ZoomAct>().ok()?;
    match *act {
        ZoomAct::Focused => {
            state.field.set(Some(field));
            None
        }
        ZoomAct::Left(text) => {
            state.left(field);
            field_typed(state, field, &text?)
        }
        ZoomAct::Escape | ZoomAct::Pressed => None,
        ZoomAct::Entered(text) => field_run(state, field, &text),
        ZoomAct::List(run) => Some(Input::Run(run)),
    }
}

/// What a text typed into `field`, the toolbar's zoom field or its page field, runs.
fn field_run(state: &FrameState, field: WidgetId, text: &str) -> Option<Input> {
    if field == state.page {
        page_run(state, text)
    } else {
        zoom_run(text)
    }
}

/// `view.page.go` with a typed page: a whole number from 1 to the page count shown.
fn page_run(state: &FrameState, text: &str) -> Option<Input> {
    let text = text.trim();
    let digits = text.bytes().all(|byte| byte.is_ascii_digit());
    let page: usize = text.parse().ok().filter(|_| digits)?;
    let pages = state.last.as_ref()?.page.pages;
    (1..=pages).contains(&page).then(|| {
        Input::Run(Invocation {
            id: PAGE_GO.as_str().to_string(),
            settings: json!({ "page": page }),
        })
    })
}

/// `view.zoom.set` with a typed percentage, where it parses.
fn zoom_run(text: &str) -> Option<Input> {
    let percent = parse(text)?;
    Some(Input::Run(Invocation {
        id: ZOOM_SET.as_str().to_string(),
        settings: json!({ "percent": percent }),
    }))
}

/// The text left in `field`, one of the toolbar's two, or taken from it with a chord.
///
fn field_typed(state: &FrameState, field: WidgetId, text: &str) -> Option<Input> {
    let input = field_run(state, field, text)?;
    state.typed.set(true);
    Some(input)
}

/// A text set in place: a meter's percent and covered area, a row's values in columns,
/// a note or the note behind an amount's mark.
pub(crate) enum Shows {
    Meter(String, Option<String>),
    Cells(Vec<String>, bool),
    Note(String),
    Tip(String),
    Navigator(Navigator),
    /// The pages in small, with the tooltip of the signs at the one shown.
    Thumbnails(Thumbnails, Option<String>),
    /// The slider's place and the zoom as a text.
    Slider(f64, String),
    /// An extension's picture and its name.
    Picture(PanelPicture, String),
    /// The number of a long list's rows and their height; the rows come by [`bring_rows`].
    Rows(u32, f64),
    /// A graph's line and marks.
    Graph(Graph),
    /// A choice's words and its list's rows.
    Pick(String, Vec<Row>),
}

/// Sets the texts of a meter, a row's values, a note, a tip or a choice in place.
pub(crate) fn show(mut widget: WidgetMut<'_, dyn Widget>, now: Shows) {
    match now {
        Shows::Meter(text, area) => Meter::set(&mut widget.downcast::<Meter>(), text, area),
        Shows::Cells(texts, original) => {
            Cells::set(&mut widget.downcast::<Cells>(), texts, original);
        }
        Shows::Note(text) => Label::set_text(&mut widget.downcast::<Label>(), text),
        Shows::Tip(text) => Tip::set(&mut widget.downcast::<Tip>(), text),
        Shows::Navigator(now) => {
            NavigatorView::set(&mut widget.downcast::<NavigatorView>(), now);
        }
        Shows::Thumbnails(now, tip) => {
            Grid::set(&mut widget.downcast::<Grid>(), now, tip);
        }
        Shows::Slider(at, text) => {
            ZoomSlider::set(&mut widget.downcast::<ZoomSlider>(), at, text);
        }
        Shows::Picture(now, name) => {
            PictureView::set(&mut widget.downcast::<PictureView>(), &now, name);
        }
        Shows::Rows(count, height) => Rows::set(&mut widget.downcast::<Rows>(), count, height),
        Shows::Graph(now) => GraphView::set(&mut widget.downcast::<GraphView>(), now),
        Shows::Pick(given, rows) => {
            ZoomField::show_chosen(&mut widget.downcast::<ZoomField>(), given, rows);
        }
    }
}

/// The texts of a content's meters, values, notes, tips and choices, in the order its widgets are
/// made.
pub(crate) fn shows(texts: &Texts, item: &Content, out: &mut Vec<Shows>) {
    match item {
        Content::Meter { text, area } => out.push(Shows::Meter(
            content::text(texts, text),
            area.as_ref().map(|area| content::text(texts, area)),
        )),
        Content::Cells {
            texts: cells,
            original,
        } => {
            let cells = cells.iter().map(|cell| content::text(texts, cell));
            out.push(Shows::Cells(cells.collect(), *original));
        }
        Content::Under { text, .. } => shows(texts, text, out),
        Content::Note(note) | Content::Warning(note) => {
            out.push(Shows::Note(content::text(texts, note)));
        }
        Content::Heading { tip, right, .. } => {
            out.extend(tip.iter().map(|tip| Shows::Tip(content::text(texts, tip))));
            out.extend((right.iter()).map(|right| Shows::Note(content::text(texts, right))));
        }
        Content::Amount { tip, .. } => {
            out.extend(tip.iter().map(|tip| Shows::Tip(content::text(texts, tip))));
        }
        Content::Navigator(page) => out.push(Shows::Navigator(page.clone())),
        Content::Thumbnails(pages) => {
            let tip = pages.signs.as_ref();
            let tip = tip.map(|signs| content::text(texts, &signs.tip));
            out.push(Shows::Thumbnails(pages.clone(), tip));
        }
        Content::ZoomRow { at, text } | Content::Slider { at, text, .. } => {
            let text = content::text(texts, text);
            out.push(Shows::Slider(*at, text.clone()));
            out.push(Shows::Note(text));
        }
        Content::Rail { at, text, .. } => {
            out.push(Shows::Slider(*at, content::text(texts, text)));
        }
        Content::Picture(shown) => {
            out.push(Shows::Picture(
                shown.clone(),
                content::text(texts, &shown.name),
            ));
        }
        Content::Rows(list) => out.push(Shows::Rows(list.count, list.height)),
        Content::Stepped { amount, .. } => shows(texts, amount, out),
        Content::Graph(graph) => out.push(Shows::Graph(graph.clone())),
        Content::Pick {
            options, chosen, ..
        } => {
            let (given, rows) = content::picked(texts, options, *chosen);
            out.push(Shows::Pick(given, rows));
        }
        // The control's before the note, as `content::build` binds them.
        Content::Setting { control, note, .. } => {
            shows(texts, control, out);
            let under = note.iter().map(|note| content::text(texts, note.text()));
            out.extend(under.map(Shows::Note));
        }
        Content::Group {
            side,
            folded,
            content,
            ..
        } => {
            side.iter().for_each(|side| shows(texts, side, out));
            // Folded, its content has no widgets.
            if !*folded {
                shows(texts, content, out);
            }
        }
        Content::Line(first, second) => {
            shows(texts, first, out);
            shows(texts, second, out);
        }
        Content::List(items) | Content::Row { items, .. } => {
            for item in items {
                shows(texts, item, out);
            }
        }
        Content::Sortable { rows, .. } => {
            for row in rows {
                shows(texts, row, out);
            }
        }
        _ => {}
    }
}

/// A content with its meters', values', notes' and tips' texts and its choices' chosen options
/// blanked: equal blanks differ only in those.
pub(crate) fn blank(item: &Content) -> Content {
    let none = || ifpdf_view_commands::Text::Plain(String::new());
    let mut out = item.clone();
    match &mut out {
        Content::Meter { text, area } => {
            *text = none();
            if let Some(area) = area {
                *area = none();
            }
        }
        Content::Cells {
            texts: cells,
            original,
        } => {
            cells.fill(none());
            *original = false;
        }
        Content::Under { text, .. } => **text = blank(text),
        Content::Note(note)
        | Content::Warning(note)
        | Content::Amount {
            tip: Some(note), ..
        } => *note = none(),
        Content::Heading { tip, right, .. } => {
            for text in tip.iter_mut().chain(right) {
                *text = none();
            }
        }
        Content::Navigator(page) => *page = Navigator::default(),
        // Another document's pages are another grid.
        Content::Thumbnails(pages) => {
            (pages.size, pages.page, pages.signs) = (0.0, 0, None);
            pages.pictures.clear();
        }
        Content::ZoomRow { at, text }
        | Content::Slider { at, text, .. }
        | Content::Rail { at, text, .. } => {
            (*at, *text) = (0.0, none());
        }
        // Its panel and its own name are what its widget is.
        Content::Picture(shown) => {
            (shown.image, shown.ratio, shown.name) = (None, 0.0, none());
        }
        // Its panel and its own name are what the list is.
        Content::Rows(list) => {
            (list.count, list.height, list.show) = (0, 0.0, None);
            list.rows.clear();
        }
        Content::Stepped { amount, .. } => **amount = blank(amount),
        Content::Pick { chosen, .. } => *chosen = 0,
        Content::Setting { control, note, .. } => {
            **control = blank(control);
            // In a panel each kind is a line under the control.
            *note = note.take().map(|_| SettingNote::InSight(none()));
        }
        // Not what its widget is made of: the part shown, the names, what the marks run.
        Content::Graph(graph) => {
            graph.line.clear();
            graph.dots.clear();
            graph.lines.iter_mut().for_each(|line| line.at.clear());
            for mark in &mut graph.marks {
                (mark.at, mark.least, mark.most, mark.shown) = ([0.0; 2], 0.0, 0.0, false);
            }
        }
        Content::Group { side, content, .. } => {
            for part in side.iter_mut().chain([content]) {
                **part = blank(part);
            }
        }
        Content::Line(first, second) => {
            for part in [first, second] {
                **part = blank(part);
            }
        }
        Content::List(items) | Content::Row { items, .. } => {
            for item in items.iter_mut() {
                *item = blank(item);
            }
        }
        Content::Sortable { rows, .. } => {
            for row in rows.iter_mut() {
                *row = blank(row);
            }
        }
        _ => {}
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use ifpdf_view_commands::ShownKind;
    use ifpdf_view_commands::{
        BREAK, BREAK_COLOR, CHECK_PICK, COVERAGE, Check, CheckGroup, CheckSpec, Chord, Command,
        CommandId, Content, DisplayColor, Error, Extension, FLEXO, GuestMaker, Icon, Invocation,
        KeptMethod, Key, Language, MARK_PICKER, MESSAGES, MISREGISTRATION, MenuId, MethodKind,
        Mods, NoOutput, NoSettings, OVERLAP, PAGE_GO, PanSettings, Panel, PanelContext, PanelSpec,
        PanelView, PickOption, PieceSize, PointerEvent, PointerKind, QUALITY, Registrar, Reply,
        RunContext, SECTION_FULL, SettingsTab, Spec, THUMBNAILS_SIZE, TOOL_PICK, Text, Tool,
        ToolContext, ToolSpec, ToolView, ToolbarPlace, TreeItem, TreeNode, ViewExtension,
        WINDOW_DRAWER, WINDOW_SECTION, WINDOW_WIDTH,
    };
    use ifpdf_view_commands::{
        CLOSE_WINDOW, INK_ALL, INK_ALONE, INK_ALONE_NEXT, KEYS_GIVE, MIRROR, PAGE_NEXT,
        PAGE_PREVIOUS, PLACE_PREVIOUS, QUIT, TextKey, WindowRequest, ZOOM_FIT, ZOOM_IN,
        ZOOM_NATURAL, ZOOM_OUT, ZOOM_PIXELS, ZOOM_SET, Zoom,
    };
    use ifpdf_view_document::{Applied, FileKind};
    use ifpdf_view_drawing::{EngineRender, InkKind, Render, SubstrateKind};
    use ifpdf_view_gauge::testing::{DOCUMENT as GIVEN_DOCUMENT, INCH, MARK, SMALL, TAB, giver};

    use crate::widgets::amount::Amount;
    use crate::widgets::elided::{Elided, lay_text};
    use crate::widgets::icon::IconButton;
    use imaging_wgpu::{TextureRenderer as _, TextureViewTarget, wgpu};
    use masonry::accesskit::{NodeId, TreeId};
    use masonry::core::keyboard::{Code, Key as Logical, KeyState, NamedKey};
    use masonry::core::pointer::{
        PointerButtonEvent, PointerEvent as Pointer, PointerState, PointerUpdate,
    };
    use masonry::core::{
        FromDynWidget, KeyboardEvent, Modifiers, PointerButton, StyleSet, TextEvent, Widget,
        WidgetId, WidgetMut, WidgetTag, WindowEvent,
    };
    use masonry::dpi::{PhysicalPosition, PhysicalSize};
    use masonry::imaging::record::Scene;
    use masonry::kurbo::Point;
    use masonry::kurbo::{Rect, Size, Vec2};
    use masonry::peniko::Color;
    use masonry::theme::{self, default_property_set};
    use masonry::widgets::{Checkbox, Label};
    use masonry_testing::{PRIMARY_MOUSE, TestHarness, TestHarnessParams, assert_render_snapshot};
    use serde_json::{Value, json};

    use super::{
        CENTER, DRAWER, DRAWER_SCROLL, FrameRoot, FrameState, Grid, MENUS, OPTIONS, OPTIONS_ROW,
        PAGE, Part, SIDE, SIDE_SCROLL, STATUS_LINE, STRIP, STRIP_COLUMN, TOOLBAR_ROW, ZOOM,
        bound_chord, input_of, nearer, refresh, stand_alike, takes_key,
    };
    use crate::app::LEAST;
    use crate::app::own::{Echo, Frame, Told};
    use crate::content::Bound;
    use crate::menu::{Item, Platform, model, plain_title};
    use crate::picker::{Form, Model, PickerInput};
    use crate::platform::system::{private_bytes, resident_bytes};
    use crate::renderer::{DrawnBy, Processor, WindowRenderer, composed};
    use crate::shell::{Input, PanelShown, Shell, ToolbarEntry};
    use crate::testing::chord_text;
    use crate::testing::{self, Bench, apply, data, press, pump, rect, round};
    use crate::view::tests::{File, Stub, three_pages};
    use crate::view::{self, Tree};
    use crate::widgets::link::Link;
    use crate::widgets::picker::{BOX, Picker};
    use crate::widgets::tool_menu::ToolMenu;
    use crate::widgets::zoom_field::{Listed, ZoomField, ZoomList};

    /// which row of a drawer a note stands by, and when a drawer is built whole. A note
    /// after a tree is not its last row's. Items of other kinds in the same number stand otherwise,
    /// so none may keep its old place; other texts alone move nothing.
    #[test]
    fn a_note_stands_by_the_row_it_tells_of() {
        let text = |text: &str| Text::Plain(text.to_string());
        let note = |of: &str| Content::Note(text(of));
        let row = |tree: Option<TreeItem>| Content::Row {
            items: vec![Content::Label(text("a row"))],
            selected: false,
            dimmed: false,
            tooltip: None,
            run: None,
            context: None,
            tree,
            hover: None,
        };
        let heading = || Content::Heading {
            text: text("a heading"),
            tip: None,
            right: None,
            button: None,
        };
        let level = TreeItem {
            level: 1,
            expanded: None,
        };
        assert!(nearer(&[row(None), note("its reason")], 1) > 0.0);
        let tree = [row(Some(level)), note("of the page"), note("another")];
        assert_eq!([1, 2].map(|at| nearer(&tree, at)), [0.0, 0.0]);

        let shown = |items: Vec<Content>| PanelShown {
            id: MESSAGES,
            title: String::new(),
            folded: false,
            full_mode: false,
            full: false,
            content: Content::List(items),
            help: String::new(),
            window: None,
        };
        let two_lists = |reason: &str| {
            let first = [heading(), note("nothing is missing")];
            shown(Vec::from_iter(first.into_iter().chain([
                heading(),
                row(None),
                note(reason),
            ])))
        };
        let one_list = shown(vec![heading(), row(None), note("a"), row(None), note("b")]);
        assert!(!stand_alike(&two_lists("a"), &one_list));
        assert!(stand_alike(&two_lists("a"), &two_lists("b")));
    }

    /// The shell, its window and the frame in a harness of `width` × `height` at scale 1, the
    /// frame made for Linux.
    fn bench(render: Arc<dyn Render>, width: u32, height: u32) -> Bench {
        bench_with(render, width, height, &[])
    }

    /// As [`bench`], with `more` registered after View's extension.
    fn bench_with(
        render: Arc<dyn Render>,
        width: u32,
        height: u32,
        more: &[&dyn Extension],
    ) -> Bench {
        bench_at(render, (width, height), 1.0, more)
    }

    /// As [`bench_with`], on a display of `scale`.
    fn bench_at(
        render: Arc<dyn Render>,
        size: (u32, u32),
        scale: f64,
        more: &[&dyn Extension],
    ) -> Bench {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        for extension in more {
            registrar.add(*extension).expect("the extension registers");
        }
        testing::bench_at("ifPDF View", registrar, render, size, scale, None)
    }

    /// Runs an invocation in the window as a frame widget runs it.
    fn run(bench: &mut Bench, id: &str, settings: Value) {
        let input = Input::Run(Invocation {
            id: id.to_string(),
            settings,
        });
        bench.shell.input(bench.window, input);
        pump(bench);
    }

    /// The file opened in the window.
    fn open(bench: &mut Bench, file: &File) {
        let path = file.path().to_str().expect("a Unicode path");
        bench.shell.run(bench.window, Invocation::open_path(path));
        pump(bench);
    }

    /// The widget of `part` bound to run `id` with `settings`.
    fn bound(bench: &Bench, part: Part, id: &str, settings: Value) -> WidgetId {
        bench
            .state
            .bound
            .iter()
            .find_map(|(p, widget, bound)| match bound {
                Bound::Run(run)
                | Bound::Swatch(run)
                | Bound::Amount { run, .. }
                | Bound::Twice { run, .. }
                    if *p == part && run.id == id && run.settings == settings =>
                {
                    Some(*widget)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("a widget of {part:?} runs {id} {settings}"))
    }

    /// A click on the widget's center, then the driver's round.
    fn click(bench: &mut Bench, widget: WidgetId) {
        press(bench, widget);
        pump(bench);
    }

    /// A drag from the widget's center by `dx` logical pixels, then the driver's round.
    fn drag(bench: &mut Bench, widget: WidgetId, dx: f64) {
        testing::drag(bench, widget, Vec2::new(dx, 0.0));
        pump(bench);
    }

    /// The whole text of a label, elided or not.
    fn label_text(widget: &masonry::core::WidgetRef<'_, dyn Widget>) -> Option<String> {
        widget
            .downcast::<Label>()
            .map(|label| label.inner().text().to_string())
            .or_else(|| {
                widget
                    .downcast::<crate::widgets::elided::Elided>()
                    .map(|label| label.inner().text().to_string())
            })
    }

    /// The texts of the labels under a tagged widget, in the tree's order.
    fn labels<W: Widget + FromDynWidget + ?Sized>(bench: &Bench, tag: WidgetTag<W>) -> Vec<String> {
        labels_under(bench, bench.harness.get_widget(tag).id())
    }

    /// The texts of the labels under `root` in the tree's order; under the surface but for what is
    /// stashed, as the line of a tool's box that says how many rows are left out.
    fn labels_under(bench: &Bench, root: WidgetId) -> Vec<String> {
        type Ref<'a> = masonry::core::WidgetRef<'a, dyn Widget>;
        fn walk(widget: Ref<'_>, shown: bool, out: &mut Vec<String>) {
            if shown && widget.ctx().is_stashed() {
                return;
            }
            if let Some(text) = label_text(&widget) {
                out.push(text);
            }
            for child in widget.children() {
                walk(child, shown, out);
            }
        }
        let mut out = Vec::new();
        let root = bench.harness.get_widget_with_id(root);
        let surface = root.downcast::<crate::surface::Surface>().is_some();
        walk(root, surface, &mut out);
        out
    }

    /// The label under a tagged widget that reads `text`.
    pub(crate) fn label_id<W: Widget + FromDynWidget + ?Sized>(
        bench: &Bench,
        tag: WidgetTag<W>,
        text: &str,
    ) -> WidgetId {
        fn walk(widget: masonry::core::WidgetRef<'_, dyn Widget>, text: &str) -> Option<WidgetId> {
            if label_text(&widget).is_some_and(|label| label == text) {
                return Some(widget.id());
            }
            widget
                .children()
                .into_iter()
                .find_map(|child| walk(child, text))
        }
        let id = bench.harness.get_widget(tag).id();
        walk(bench.harness.get_widget_with_id(id), text)
            .unwrap_or_else(|| panic!("a label reads {text}"))
    }

    /// A key pressed and released with no modifier, by its physical code.
    fn key(bench: &mut Bench, code: Code) {
        testing::key(bench, code, &Logical::Named(NamedKey::Unidentified));
    }

    /// The title of the bar's open menu.
    fn open_menu(bench: &Bench) -> Option<String> {
        let bar = bench.harness.get_widget(MENUS);
        bar.inner().open_menu().map(str::to_string)
    }

    /// The invocation of an item of the Linux model's Window menu, by the titles on its path.
    fn window_item(bench: &Bench, path: &[&str]) -> Invocation {
        let menus = model(&bench.shell, bench.window, Platform::Linux);
        let menu = menus
            .into_iter()
            .find(|menu| menu.id == MenuId::Window)
            .expect("the Window menu");
        let mut items = menu.items;
        for (index, title) in path.iter().enumerate() {
            let found = items.into_iter().find_map(|item| match item {
                Item::Run { title: t, run, .. } if plain_title(&t) == *title => {
                    Some((Vec::new(), Some(run)))
                }
                Item::Submenu { title: t, items } if plain_title(&t) == *title => {
                    Some((items, None))
                }
                _ => None,
            });
            match found {
                Some((_, Some(run))) if index + 1 == path.len() => return run,
                Some((inner, None)) => items = inner,
                _ => break,
            }
        }
        panic!("the Window menu has {path:?}")
    }

    /// the frame at the defaults with no document; the title; Zoom In's tooltip carries
    /// its hot key.
    #[test]
    fn frame_at_the_defaults() {
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        assert_render_snapshot!(bench.harness, "frame_1_empty");
        let data = data(&bench);
        assert_eq!(data.title, "ifPDF View");
        let zoom_in = data
            .toolbar
            .iter()
            .find_map(|(_, entry)| match entry {
                ToolbarEntry::Button(item) if item.title == "Zoom In" => Some(item),
                _ => None,
            })
            .expect("Zoom In is on the toolbar");
        let chord = chord_text(Chord::new(Mods::PRIMARY, Key::Equal), Platform::Linux);
        assert_eq!(zoom_in.tooltip, format!("Zoom In ({chord})"));
    }




    #[test]
    fn a_language_switch_rebuilds_the_frame() {
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        assert!(!data(&bench).sections.is_empty(), "the side panel is shown");
        let before = bench.harness.render();
        // The zoom field's and its chevron's names, as a screen reader reads them.
        let names = |bench: &Bench| {
            let field = (bench.harness.access_node(ZOOM)).expect("the zoom field's node");
            let mut names: Vec<String> = field.label().into_iter().collect();
            names.extend(field.children().filter_map(|child| child.label()));
            names
        };
        assert_eq!(names(&bench), ["Zoom", "Zoom Levels"]);
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        assert_render_snapshot!(bench.harness, "frame_6_russian");
        assert_eq!(
            names(&bench),
            ["Масштаб", "Выбрать масштаб"],
            "named in Russian"
        );
        run(&mut bench, "app.language", json!({ "language": "en" }));
        assert!(bench.harness.render() == before, "the render before");
        assert_eq!(names(&bench), ["Zoom", "Zoom Levels"]);
    }

    /// The least window, in pixels at scale 1.
    fn least() -> (u32, u32) {
        (LEAST.width as u32, LEAST.height as u32)
    }

    /// The center column's width in the least window with both panels open.
    const LEAST_CENTER: f64 =
        (LEAST.width - super::STRIP - super::DRAWER_MIN - super::SIDE_MIN).min(super::CENTER_MIN);

    /// in a window too narrow the toolbar's labels go first, then Rotate, Mirror and
    /// Back Side together, with them the modes' switch, then Smooth Edges; a
    /// wider one brings all back. What stays stands whole, clear of the window's edge and of the
    /// others.
    ///
    ///
    ///
    ///
    #[test]
    fn the_toolbar_gives_way() {
        let turns = [
            "view.turn.clockwise",
            "view.mirror",
            "view.back",
            "view.preview",
            "view.wireframe",
        ];
        let file = File::new("gives-way", &three_pages());
        let least = least();
        // What has gone at each width: 1 the labels, 2 the page count, 3 the turns, 4 Smooth Edges,
        // 5 the page field.
        let empty: &[(u32, u8)] = &[(1200, 0), (900, 1), (720, 3), (least.0, 4), (1200, 0)];
        let paged: &[(u32, u8)] = &[
            (1200, 0),
            (964, 1),
            (904, 2),
            (764, 3),
            (684, 4),
            (least.0, 5),
            (1200, 0),
        ];
        let cases = [("en", empty), ("en", paged), ("ru", empty), ("ru", paged)];
        for (language, widths) in cases {
            let pages = widths == paged;
            let mut bench = bench_with(Arc::new(Stub), 1200, 480, &[]);
            run(&mut bench, "app.language", json!({ "language": language }));
            if pages {
                open(&mut bench, &file);
            }
            let mut whole: Vec<Size> = Vec::new();



            for &(width, gone) in widths {
                let narrowest = pages && width == least.0;
                let size = PhysicalSize::new(width, if narrowest { least.1 } else { 480 });
                (bench.harness).process_window_event(WindowEvent::Resize(size));
                pump(&mut bench);
                let entries = data(&bench).toolbar;
                // The buttons of the modes' switch, its children, each as one of the row's.
                let shown: Vec<(bool, Rect)> = (bench.harness.get_widget(TOOLBAR_ROW).children())
                    .into_iter()
                    .flat_map(|child| match child.short_type_name() {
                        "Switch" => child.children(),
                        _ => std::iter::once(child).collect(),
                    })
                    .map(|child| (!child.ctx().is_stashed(), rect(&bench, child.id())))
                    .collect();
                // Without a place the page field is a child all the same, stashed.
                assert_eq!(shown.len(), entries.len() + usize::from(!pages));
                assert!(shown[entries.len()..].iter().all(|(shown, _)| !shown));
                if whole.is_empty() {
                    whole.extend(shown.iter().map(|(_, at)| at.size()));
                }
                let mut end = 0.0;
                for (((shown, at), (_, entry)), whole) in shown.iter().zip(&entries).zip(&whole) {
                    let goes = match entry {
                        ToolbarEntry::Name(_) => gone >= 1,
                        ToolbarEntry::Count(_) => gone >= 2,
                        ToolbarEntry::Button(item) if turns.contains(&item.run.id.as_str()) => {
                            gone >= 3
                        }
                        ToolbarEntry::Button(item) if item.run.id == "view.smoothing" => gone >= 4,
                        ToolbarEntry::Page => gone >= 5,
                        _ => false,
                    };
                    let case = format!("{language}, {width} wide: {entry:?}");
                    assert_ne!(*shown, goes, "{case}");
                    if *shown {
                        assert_eq!(at.size(), *whole, "whole: {case}");
                        assert!(at.x0 >= end + 4.0, "{case} at {at:?}, over {end}");
                        end = at.x1;
                    }
                }
                assert!(end + 4.0 <= f64::from(width), "{language}: ends at {end}");
                if narrowest {
                    let icons = bench.harness.get_widget(STRIP_COLUMN).children();
                    let last = icons.into_iter().map(|icon| rect(&bench, icon.id()).y1);
                    let last = last.fold(0.0, f64::max);
                    let line = rect(&bench, bench.harness.get_widget(STATUS_LINE).id());
                    assert!(
                        last > 0.0 && last <= line.y0,
                        "{language}: {last} over {line:?}"
                    );
                }
            }
        }
        // The picture of the least window: the bench draws at the size it was made with.
        let mut bench = bench_with(Arc::new(EngineRender), least.0, least.1, &[]);
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        assert_render_snapshot!(bench.harness, "toolbar_1_least");
    }

    /// Print View and Wireframe are one switch, told to a screen reader as a
    /// choice of one: exactly one is pressed; a click on it changes nothing, while its key a second
    /// time brings Print View back; without the other there is no switch, and the window is in
    /// Preview.
    #[test]
    fn the_modes_are_one_switch() {
        use ifpdf_view_commands::Mode;
        use masonry::accesskit::{NodeId, Role, Toggled, TreeId};

        const MODES: [(&str, &str, Mode); 2] = [
            ("view.preview", "Print View", Mode::Preview),
            ("view.wireframe", "Wireframe", Mode::Of("view.wireframe")),
        ];
        let mode = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window);
            view.expect("the window").mode()
        };
        // The modes' buttons on the toolbar, each with whether it is pressed.
        let buttons = |bench: &Bench| -> Vec<(WidgetId, String, bool)> {
            (data(bench).toolbar.into_iter())
                .filter_map(|(_, entry)| match entry {
                    ToolbarEntry::Button(item) => Some(item),
                    _ => None,
                })
                .filter(|item| MODES.iter().any(|(id, ..)| *id == item.run.id))
                .map(|item| {
                    let button = bound(bench, Part::Toolbar, &item.run.id, item.run.settings);
                    (button, item.run.id, item.current)
                })
                .collect()
        };
        let pressed = |bench: &Bench| -> Vec<String> {
            let on = buttons(bench).into_iter().filter(|(.., current)| *current);
            on.map(|(_, id, _)| id).collect()
        };
        // What a screen reader hears of them: the group's name, then each one's name and state.
        let told = |bench: &mut Bench| {
            bench.harness.redraw();
            let ids: Vec<WidgetId> = buttons(bench).into_iter().map(|(id, ..)| id).collect();
            let tree = bench.harness.access_tree();
            let node = |id: &WidgetId| {
                let node = (tree.state()).node_by_tree_local_id(NodeId::from(*id), TreeId::ROOT);
                node.expect("an accessibility node")
            };
            let group = node(&ids[0]).parent().expect("the switch");
            assert_eq!(group.role(), Role::RadioGroup);
            assert_eq!(group.label().as_deref(), Some("View"));
            let within: Vec<_> = group.children().map(|child| child.id()).collect();
            assert_eq!(
                within,
                ids.iter().map(|id| node(id).id()).collect::<Vec<_>>()
            );
            let one = |id: &WidgetId| {
                let node = node(id);
                assert_eq!(node.role(), Role::RadioButton);
                (node.label().unwrap_or_default(), node.toggled())
            };
            ids.iter().map(one).collect::<Vec<_>>()
        };

        let file = File::new("one-switch", &three_pages());
        let mut bench = bench(Arc::new(Stub), 1200, 480);
        open(&mut bench, &file);
        assert_eq!(pressed(&bench), ["view.preview"], "as a window opens");
        // Each twice: the second click is on the pressed one.
        let turns = [1, 1, 0, 0, 1, 0];
        for (id, _, set) in turns.map(|at| MODES[at]) {
            let all = buttons(&bench);
            let (button, ..) = all.iter().find(|(_, of, _)| of == id).expect("its button");
            click(&mut bench, *button);
            assert_eq!((mode(&bench), pressed(&bench)), (set, vec![id.to_string()]));
            let told = told(&mut bench);
            assert_eq!(told.len(), MODES.len());
            for ((name, toggled), (_, title, of)) in told.iter().zip(MODES) {
                assert!(name.starts_with(title), "{name}: {title}");
                assert_eq!(*toggled, Some(Toggled::from(of == set)), "{title} in {id}");
            }
        }
        for (id, _, set) in &MODES[1..] {
            let registry = bench.shell.registrar().registry();
            let spec = registry.specs().find(|spec| spec.id.as_str() == *id);
            let keys = spec.and_then(|spec| spec.chord).expect("its key");
            for (set, on) in [(*set, *id), (Mode::Preview, "view.preview")] {
                let event = ifpdf_view_commands::KeyEvent {
                    key: keys.key,
                    mods: keys.mods,
                    text: String::new(),
                };
                bench.shell.key(bench.window, keys, &event);
                pump(&mut bench);
                assert_eq!((mode(&bench), pressed(&bench)), (set, vec![on.to_string()]));
            }
        }

        run(&mut bench, "view.wireframe", json!({ "on": true }));
        let extensions = |bench: &mut Bench, on: bool| {
            let settings = json!({ "id": "view.modes", "on": on });
            run(bench, "app.extension", settings);
        };
        extensions(&mut bench, false);
        assert_eq!((mode(&bench), buttons(&bench)), (Mode::Preview, Vec::new()));
        extensions(&mut bench, true);
        assert_eq!(buttons(&bench).len(), 2);
        assert_eq!(pressed(&bench), ["view.preview"]);
    }

    /// The grid of the Pages drawer.
    fn grid(bench: &Bench) -> WidgetId {
        let bound = bench.state.drawer.all();
        let grid = |(id, bound)| matches!(bound, Bound::Thumbnails(_)).then_some(id);
        { bound }.find_map(grid).expect("the grid of the pages")
    }

    /// The cell of a page in it.
    fn page_cell(bench: &Bench, page: usize) -> WidgetId {
        let grid = bench.harness.get_widget_with_id(grid(bench));
        let grid = grid.downcast::<Grid>().expect("a grid");
        grid.inner().cell(page).expect("a cell of the page")
    }

    /// a document in the frame; the title follows it; the strip's Pages opens the drawer,
    /// its "Page 3" shows page 3, the strip's Objects reads it.
    #[test]
    fn frame_with_a_document() {
        let file = File::new("three", &three_pages());
        let mut bench = bench(Arc::new(Stub), 1200, 750);
        open(&mut bench, &file);
        assert_render_snapshot!(bench.harness, "frame_2_document");
        assert_eq!(data(&bench).title, "three.pdf — ifPDF View");
        let drawer = |id: &str| (WINDOW_DRAWER.as_str(), json!({ "id": id }));
        let (id, settings) = drawer("view.pages");
        let pages = bound(&bench, Part::Strip, id, settings);
        click(&mut bench, pages);
        assert_render_snapshot!(bench.harness, "frame_3_pages");
        let page_3 = page_cell(&bench, 3);
        click(&mut bench, page_3);
        let status = data(&bench).status;
        assert!(status.starts_with("Page 3 of 3"), "status: {status}");
        let (id, settings) = drawer("view.objects");
        let objects = bound(&bench, Part::Strip, id, settings);
        click(&mut bench, objects);
        let read = labels(&bench, DRAWER);
        assert!(
            read.iter().any(|text| text == "Page 3 of 3"),
            "the drawer reads {read:?}"
        );
    }

    /// Every widget of the open drawer inside the drawer's column across; down, each
    /// whole in the window at some place of the scroll between the drawer's top and its end, both
    /// reached by the wheel: nothing is clipped without a way to it. Leaves the drawer at
    /// its top.
    fn fits_the_drawer(bench: &mut Bench) {
        fn walk(
            bench: &Bench,
            widget: masonry::core::WidgetRef<'_, dyn Widget>,
            out: &mut Vec<(WidgetId, &'static str, Rect)>,
        ) {
            for child in widget.children() {
                out.push((child.id(), child.short_type_name(), rect(bench, child.id())));
                walk(bench, child, out);
            }
        }
        let drawer = bench.harness.get_widget(DRAWER).id();
        let shown = rect(bench, bench.harness.get_widget(DRAWER_SCROLL).id());
        let status = rect(bench, bench.harness.get_widget(STATUS_LINE).id());
        assert!(shown.y1 <= status.y0, "{shown:?} over {status:?}");
        let mut places = Vec::new();
        for wheel in [10_000.0, -10_000.0] {
            bench.harness.mouse_move(shown.center());
            bench.harness.mouse_wheel(Vec2::new(0.0, wheel));
            pump(bench);
            let mut out = Vec::new();
            walk(bench, bench.harness.get_widget_with_id(drawer), &mut out);
            places.push(out);
        }
        bench.harness.mouse_wheel(Vec2::new(0.0, 10_000.0));
        pump(bench);
        let [top, end] = places.as_slice() else {
            panic!("two places")
        };
        assert_eq!(top.len(), end.len());
        for ((id, name, at), (same, _, then)) in top.iter().zip(end) {
            assert_eq!(id, same);
            assert!(at.x1 <= shown.x1, "{name} at {at:?}: outside {shown:?}");
            // Whole by a scroll of at least what its foot lies under the view and at most what its
            // head lies under the view's top, of those the drawer has.
            let (least, most) = (at.y1 - shown.y1, at.y0 - shown.y0);
            let whole = least.max(0.0) <= most.min(at.y0 - then.y0);
            // Taller than the view, as the column of all the rows may be: its top shows at the
            // drawer's top and its end at the drawer's end; its rows are each held whole.
            let ends = at.height() > shown.height() && at.y0 >= shown.y0 && then.y1 <= shown.y1;
            assert!(
                whole || ends,
                "{name} at {at:?}, scrolled at {then:?}: never whole in {shown:?}"
            );
        }
    }

    /// the Debug drawer. (a) An empty window, Show Debug Panel on, the strip's
    /// Debug clicked: the picture, the Window menu's Debug, every widget inside the drawer in
    /// English and in Russian, Defaults disabled: no click, no key, disabled for a screen
    /// reader; a piece size chosen, the picture with it enabled, and a click sets the defaults.
    /// (b) A document opened and zoomed: the first readout changes in
    /// place while Stop Drawing keeps its widget, and a click on 4 × 4 then sets this window's
    /// mode. (c) Another drawer opens at its top.
    #[test]
    fn the_debug_drawer() {
        let mut bench = bench(Arc::new(Stub), 1200, 750);
        // The application's defaults, the map for the lens on: the bench sets it off.
        bench.shell.set_map(true);
        run(&mut bench, "app.debug", json!({ "on": true }));
        let debug = json!({ "id": "view.debug" });
        let strip = bound(&bench, Part::Strip, WINDOW_DRAWER.as_str(), debug.clone());
        click(&mut bench, strip);
        assert_render_snapshot!(bench.harness, "debug_1_drawer");
        let item = window_item(&bench, &["Debug"]);
        assert_eq!(
            (item.id.as_str(), item.settings),
            (WINDOW_DRAWER.as_str(), debug)
        );
        fits_the_drawer(&mut bench);
        let defaults = |bench: &Bench| bound(bench, Part::Drawer, "app.debug.defaults", json!({}));
        let disabled = |bench: &mut Bench| {
            use masonry::accesskit::{NodeId, TreeId};
            let button = defaults(bench);
            let _ = bench.harness.render();
            let tree = bench.harness.access_tree();
            let node = tree
                .state()
                .node_by_tree_local_id(NodeId::from(button), TreeId::ROOT);
            node.expect("an accessibility node").data().is_disabled()
        };
        assert!(disabled(&mut bench), "at the defaults");
        let button = defaults(&bench);
        let center = rect(&bench, button).center();
        bench.harness.mouse_move(center);
        let primary = Some(PointerButton::Primary);
        bench.harness.mouse_button_press(primary);
        bench.harness.mouse_button_release(primary);
        assert!(
            bench.harness.pop_action_erased().is_none(),
            "a disabled button takes no click"
        );
        // The keys go to the focus; Tab, walked round the window, gives it to the button only
        // while it is enabled.
        let tabs_to = |bench: &mut Bench, button: WidgetId| {
            bench.harness.clear_focus();
            (0..64).any(|_| {
                bench.harness.press_tab_key(false);
                bench.harness.focused_widget().map(|widget| widget.id()) == Some(button)
            })
        };
        let stop = bound(&bench, Part::Drawer, "view.draw.stop", json!({}));
        assert!(tabs_to(&mut bench, stop), "Tab reaches Stop Drawing");
        assert!(
            !tabs_to(&mut bench, button),
            "a disabled button takes no key"
        );
        bench.harness.clear_focus();
        run(&mut bench, "app.piece", json!({ "size": "256" }));
        assert!(!disabled(&mut bench), "256 chosen");
        let away = rect(&bench, bench.harness.get_widget(STATUS_LINE).id()).center();
        bench.harness.mouse_move(away);
        assert_render_snapshot!(bench.harness, "debug_2_chosen");
        let button = defaults(&bench);
        assert!(tabs_to(&mut bench, button), "Tab reaches it enabled");
        bench.harness.clear_focus();
        click(&mut bench, button);
        assert_eq!(bench.shell.session().piece(), PieceSize::Auto);
        assert!(disabled(&mut bench), "the defaults again");
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        pump(&mut bench);
        assert!(labels(&bench, DRAWER).contains(&"Действий пока нет".to_string()));
        fits_the_drawer(&mut bench);
        run(&mut bench, "app.language", json!({ "language": "en" }));

        // (b)
        let file = File::new("debug", &three_pages());
        open(&mut bench, &file);
        std::thread::sleep(std::time::Duration::from_millis(260));
        pump(&mut bench);
        let stop = label_id(&bench, DRAWER, "Stop Drawing");
        let first = |bench: &Bench| {
            let read = labels(bench, DRAWER);
            let at = read.iter().position(|text| text == "Last Action");
            at.and_then(|at| read.get(at + 1).cloned())
                .unwrap_or_else(|| panic!("the first readout: {read:?}"))
        };
        let before = first(&bench);
        run(&mut bench, ZOOM_IN.as_str(), json!({}));
        std::thread::sleep(std::time::Duration::from_millis(260));
        pump(&mut bench);
        let after = first(&bench);
        assert!(
            after != before && after.starts_with("Zoom In"),
            "{before} then {after}"
        );
        assert_eq!(
            label_id(&bench, DRAWER, "Stop Drawing"),
            stop,
            "the drawer's widgets stay"
        );
        let four = label_id(&bench, DRAWER, "4 × 4");
        click(&mut bench, four);
        let mode =
            (bench.shell.session().view(bench.window)).map(|view| view.smoothing().mode().name());
        assert_eq!(mode, Some("4x4"), "this window's mode");

        // (c) In a low window, where both outgrow it: Debug scrolled down, Pages opens at the page
        // shown, whatever Debug's offset was.
        let mut low = self::bench(Arc::new(Stub), 1200, 300);
        open(&mut low, &file);
        run(&mut low, "app.debug", json!({ "on": true }));
        let scroll = low.harness.get_widget(DRAWER_SCROLL).id();
        let offset = |low: &mut Bench, id: &str, wheel: f64| {
            run(
                low,
                WINDOW_DRAWER.as_str(),
                json!({ "id": id, "open": true }),
            );
            let shown = rect(low, scroll);
            low.harness.mouse_move(shown.center());
            low.harness.mouse_wheel(Vec2::new(0.0, wheel));
            let drawer = low.harness.get_widget(DRAWER).id();
            shown.y0 - rect(low, drawer).y0
        };
        assert!(offset(&mut low, "view.debug", -100.0) > 0.0, "scrolled");
        offset(&mut low, "view.pages", 0.0);
        let shown = rect(&low, low.harness.get_widget(DRAWER_SCROLL).id());
        let one = rect(&low, page_cell(&low, 1));
        assert_eq!(one.y1, shown.y1, "brought up by the least");
        assert!(
            offset(&mut low, "view.pages", -100.0) > 0.0,
            "Pages scrolls"
        );
    }

    /// in a low window, where the Pages drawer and the side panel outgrow it, a click on a
    /// button that rebuilds nothing leaves the keys with the document and the column in its
    /// place. Tab goes on from that button; the keys then scroll the column, after Enter on a
    /// button too.
    #[test]
    fn a_click_in_a_column_leaves_the_keys_with_the_document() {
        let file = File::new("keys", &three_pages());
        let probing = Probing(Arc::new(AtomicUsize::new(0)));
        let mut bench = bench_with(Arc::new(Stub), 1200, 300, &[&probing]);
        open(&mut bench, &file);
        let pages = json!({ "id": "view.pages" });
        run(&mut bench, WINDOW_DRAWER.as_str(), pages);
        // The toolkit scrolls by the logical key, the registry goes by the physical one.
        let press = |bench: &mut Bench, code: Code, named: NamedKey| {
            for state in [KeyState::Down, KeyState::Up] {
                let event = KeyboardEvent {
                    state,
                    code,
                    key: Logical::Named(named),
                    ..KeyboardEvent::default()
                };
                (bench.harness).process_text_event(TextEvent::Keyboard(event));
            }
            pump(bench);
        };
        let page = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window);
            view.map(|view| (view.page(), view.origin()))
                .expect("a view")
        };
        let tag = |part: Part| if part == Part::Drawer { DRAWER } else { SIDE };
        let top =
            |bench: &Bench, part: Part| rect(bench, bench.harness.get_widget(tag(part)).id()).y0;
        // Every page in one row, whole in view: following the page shown moves nothing.
        let size = json!({ "size": 48 });
        run(&mut bench, THUMBNAILS_SIZE.as_str(), size);
        // The button brought by the wheel to a place with room to scroll both ways, then clicked.
        let click_shown = |bench: &mut Bench, part: Part| {
            let shown = page(bench).0;
            let control = |bench: &Bench| match part {
                Part::Drawer => page_cell(bench, shown),
                _ => label_id(bench, tag(part), "A button"),
            };
            let button = control(bench);
            let at = rect(bench, button).center();
            let to = if part == Part::Drawer { 160.0 } else { 240.0 };
            bench.harness.mouse_move(Point::new(at.x, to));
            bench.harness.mouse_wheel(Vec2::new(0.0, to - at.y));
            click(bench, button);
            assert_eq!(control(bench), button, "nothing rebuilt");
            top(bench, part)
        };
        for part in [Part::Drawer, Part::Sections] {
            if part == Part::Sections {
                let probe = json!({ "id": "test.probe" });
                run(&mut bench, TOOL_PICK.as_str(), probe);
            }
            for (code, named, then) in [
                (Code::PageDown, NamedKey::PageDown, 2),
                (Code::End, NamedKey::End, 3),
                (Code::PageUp, NamedKey::PageUp, 2),
                (Code::Home, NamedKey::Home, 1),
            ] {
                let place = click_shown(&mut bench, part);
                press(&mut bench, code, named);
                let now = (page(&bench).0, top(&bench, part));
                assert_eq!(now, (then, place), "{part:?}, {named:?}");
            }
        }
        // Page 1 and 2 in a row, 3 under them: the drawer has room to scroll down.
        let size = json!({ "size": 96 });
        run(&mut bench, THUMBNAILS_SIZE.as_str(), size);
        // The arrows: the Hand moves the page.
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.hand" }));
        run(&mut bench, ZOOM_NATURAL.as_str(), json!({}));
        let place = click_shown(&mut bench, Part::Drawer);
        let before = page(&bench);
        press(&mut bench, Code::ArrowDown, NamedKey::ArrowDown);
        assert!(page(&bench).1 != before.1, "the page moves");
        assert_eq!(top(&bench, Part::Drawer), place, "the drawer stays");
        // Tab to the next page's button and back to this one's.
        bench.harness.press_tab_key(false);
        bench.harness.press_tab_key(true);
        let this = page_cell(&bench, 1);
        assert_eq!(bench.harness.focused_widget_id(), Some(this));
        press(&mut bench, Code::Enter, NamedKey::Enter);
        press(&mut bench, Code::PageDown, NamedKey::PageDown);
        assert_eq!(page(&bench).0, 1, "the keys stay with the drawer");
        assert!(top(&bench, Part::Drawer) < place, "and scroll it");
    }

    /// the Window menu's items rebuild the frame; Reset Arrangement gives the defaults.
    #[test]
    fn frame_arranged_by_the_window_menu() {
        let file = File::in_folder("arranged", "three", &three_pages());
        let mut bench = bench(Arc::new(Stub), 1200, 750);
        open(&mut bench, &file);
        for path in [
            &["Inks"][..],
            &["Fold Section", "Layers"],
            &["Move Section Up", "Layers"],
            &["Toolbar"],
        ] {
            let item = window_item(&bench, path);
            bench.shell.input(bench.window, Input::Run(item));
            pump(&mut bench);
        }
        assert_render_snapshot!(bench.harness, "frame_4_arranged");
        let item = window_item(&bench, &["Reset Arrangement"]);
        bench.shell.input(bench.window, Input::Run(item));
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "frame_2_document");
    }

    /// where the toolkit's event becomes ours, a wheel's step (lines) obeys the
    /// rows, `app.wheel` none at Zoom here: the scale changes; a trackpad's scroll (pixels, the
    /// harness's `mouse_wheel`) moves the page whatever the rows say: the scale stays.
    #[test]
    fn a_wheel_step_is_not_a_trackpad() {
        use masonry::core::ScrollDelta;
        use masonry::core::pointer::PointerScrollEvent;

        let file = File::in_folder("t-r4", "three", &three_pages());
        let mut bench = bench(Arc::new(Stub), 800, 600);
        open(&mut bench, &file);
        run(
            &mut bench,
            "app.wheel",
            json!({ "held": "none", "does": "zoom" }),
        );
        run(&mut bench, ZOOM_SET.as_str(), json!({ "percent": 400.0 }));
        let shown = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window).expect("a view");
            (view.scale(), view.area_point([0.0, 0.0]).expect("a page"))
        };
        let surface = rect(&bench, bench.harness.get_widget(crate::view::SURFACE).id());
        let over = surface.center();
        bench.harness.mouse_move(over);
        let (scale, _) = shown(&bench);
        bench
            .harness
            .process_pointer_event(Pointer::Scroll(PointerScrollEvent {
                pointer: PRIMARY_MOUSE,
                delta: ScrollDelta::LineDelta(0.0, 1.0),
                state: PointerState {
                    position: PhysicalPosition::new(over.x, over.y),
                    scale_factor: 1.0,
                    ..PointerState::default()
                },
            }));
        pump(&mut bench);
        let (stepped, page) = shown(&bench);
        assert_ne!(stepped, scale, "a wheel's step zooms");
        bench.harness.mouse_wheel(Vec2::new(0.0, 40.0));
        pump(&mut bench);
        let (after, moved) = shown(&bench);
        assert_eq!(after, stepped, "a trackpad's scroll does not zoom");
        assert_ne!(moved, page, "it moves the page");
    }

    /// the in-window bar by keys and pointer; Escape stays the bar's; with the bar closed,
    /// a hot key passes through it to its command.
    #[test]
    fn the_menu_bar_in_the_window() {
        let file = File::in_folder("bar", "three", &three_pages());
        let mut bench = bench(Arc::new(Stub), 1200, 750);
        open(&mut bench, &file);
        key(&mut bench, Code::F10);
        assert_eq!(open_menu(&bench).as_deref(), Some("File"));
        assert_render_snapshot!(bench.harness, "menu_1_file");

        for _ in 0..5 {
            key(&mut bench, Code::ArrowRight);
        }
        assert_eq!(open_menu(&bench).as_deref(), Some("Window"));
        assert_render_snapshot!(bench.harness, "menu_2_window");
        // Minimize, New Window, Timing Log, then Toolbar past the separator.
        for _ in 0..4 {
            key(&mut bench, Code::ArrowDown);
        }
        key(&mut bench, Code::Enter);
        assert!(!data(&bench).arrangement.toolbar, "the toolbar is hidden");
        assert_eq!(open_menu(&bench), None);
        // An open menu has all keys: none reaches the page behind it.
        key(&mut bench, Code::F10);
        ran(&mut bench);
        key(&mut bench, Code::PageDown);
        chord(&mut bench, Code::KeyM, "M", primary() | Modifiers::SHIFT);
        assert_eq!(ran(&mut bench), []);
        assert_eq!(open_menu(&bench).as_deref(), Some("File"));
        key(&mut bench, Code::Escape);
        assert_eq!(open_menu(&bench), None);
        let status = data(&bench).status;
        assert!(!status.contains("Drawing stopped"), "status: {status}");
        let view = label_id(&bench, MENUS, "View");
        click(&mut bench, view);
        assert_eq!(open_menu(&bench).as_deref(), Some("View"));
        let document = bench.harness.get_widget(CENTER).id();
        click(&mut bench, document);
        assert_eq!(open_menu(&bench), None);
        key(&mut bench, Code::PageDown);
        let status = data(&bench).status;
        assert!(status.contains("Page 2 of 3"), "status: {status}");

        // Alt and a menu's letter: the character typed, from a field too, which
        // types nothing (Dvorak has "d" at the key H); of another alphabet the Latin letter at the
        // key's place; a Latin letter of no menu opens nothing (AZERTY has "z" at the key W).
        run(&mut bench, "window.toolbar", json!({ "shown": true }));
        click_on(&mut bench, into_field);
        let text = field_text(&bench);
        let alt = Modifiers::ALT;
        chord(&mut bench, Code::KeyH, "d", alt);
        assert_eq!(open_menu(&bench).as_deref(), Some("Document"));
        assert_eq!(field_text(&bench), text);
        chord(&mut bench, Code::KeyV, "м", alt);
        assert_eq!(open_menu(&bench).as_deref(), Some("View"));
        key(&mut bench, Code::Escape);
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        chord(&mut bench, Code::KeyD, "в", alt);
        assert_eq!(open_menu(&bench).as_deref(), Some("Вид"));
        key(&mut bench, Code::Escape);
        run(&mut bench, "app.language", json!({ "language": "en" }));
        chord(&mut bench, Code::KeyW, "z", alt);
        assert_eq!(open_menu(&bench), None);

        // Another layout renames the keys of a bar already made: its chords are the same.
        bench
            .shell
            .set_layout(testing::layout_of(testing::GERMAN, testing::GERMAN));
        pump(&mut bench);
        chord(&mut bench, Code::KeyV, "v", alt);
        let list = bench.harness.render_root().get_subwindow_root(1).id();
        let rows = labels_under(&bench, list);
        assert!(rows.contains(&"Ctrl++".to_string()), "{rows:?}");
    }

    /// The Window menu with three open windows, one of a long name, in both languages.
    #[test]
    fn the_open_windows_in_the_menu_bar() {
        let long = "Folding carton 250 × 180 × 60, coated board 300 g, Ink & Paper, back side.pdf";
        let file = File::in_folder("bar windows", "three", &three_pages());
        let long = File::named("bar windows", long, &three_pages());
        let mut bench = bench(Arc::new(Stub), 1200, 750);
        open(&mut bench, &file);
        bench.shell.open_window();
        let third = bench.shell.open_window();
        (bench.shell).open_path(third, long.path(), crate::shell::OpenFrom::CommandLine);
        bench.shell.settle();
        pump(&mut bench);
        for (language, name) in [("en", "menu_3_windows"), ("ru", "menu_4_windows_ru")] {
            let settings = json!({ "language": language });
            run(&mut bench, "app.language", settings);
            key(&mut bench, Code::F10);
            for _ in 0..5 {
                key(&mut bench, Code::ArrowRight);
            }
            assert_render_snapshot!(bench.harness, name);
            key(&mut bench, Code::Escape);
        }
    }

    /// `test.count`: counts its runs.
    struct Count(Arc<AtomicUsize>);

    impl Command for Count {
        type Settings = NoSettings;
        type Output = NoOutput;

        fn spec(&self) -> Spec {
            Spec::new(CommandId::new("test.count"))
        }

        fn run(&self, _: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(NoOutput {})
        }
    }

    fn plain(text: &str) -> Text {
        Text::Plain(text.to_string())
    }

    fn count() -> Invocation {
        Invocation::bare("test.count")
    }

    /// `test.probe`: a tool on the toolbar with a long row of options.
    struct Probe;

    impl Tool for Probe {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                id: "test.probe",
                chord: None,
                icon: Icon("M5 5H19V19H5Z"),
                toolbar: Some(ToolbarPlace::new(9, 0)),
                shape: ifpdf_view_commands::PointerShape::default(),
            }
        }

        fn pointer(&mut self, _: &mut ToolContext<'_>, _: &PointerEvent) -> Reply {
            Reply::Ignored
        }

        fn options(&self, _: &ToolView<'_>) -> Option<Content> {
            Some(Content::List(vec![
                Content::Value {
                    label: plain("Value"),
                    value: plain(&"0123456789".repeat(20)),
                },
                Content::Toggle {
                    label: plain("Toggle"),
                    on: false,
                    run: count(),
                    enabled: true,
                    hint: None,
                },
            ]))
        }
    }

    /// `test.probe.all`: a section for the probe with one of each `Content` variant.
    struct All;

    impl Panel for All {
        fn spec(&self) -> PanelSpec {
            PanelSpec::side("test.probe.all").when(PanelContext::Tool("test.probe"))
        }

        fn content(&self, _: &PanelView<'_>) -> Content {
            let node = |text: &str, children| TreeNode {
                content: Content::Label(plain(text)),
                children,
            };
            Content::List(vec![
                Content::Label(plain("A label")),
                Content::Value {
                    label: plain("A value"),
                    value: plain("42"),
                },
                Content::Toggle {
                    label: plain("A toggle"),
                    on: true,
                    run: count(),
                    enabled: true,
                    hint: None,
                },
                Content::Button {
                    label: plain("A button"),
                    run: count(),
                    enabled: true,
                },
                Content::Field {
                    label: plain("A field"),
                    value: json!("text"),
                    run: Invocation {
                        id: "test.count".to_string(),
                        settings: json!({}),
                    },
                    key: "value".to_string(),
                },
                Content::List(vec![Content::Label(plain("A listed label"))]),
                Content::Tree(vec![node("A node", vec![node("A child", Vec::new())])]),
            ])
        }
    }

    /// A section with one wide field, which runs nothing that matters.
    struct Wide;

    impl Panel for Wide {
        fn spec(&self) -> PanelSpec {
            PanelSpec::side("test.wide.all")
        }

        fn content(&self, _: &PanelView<'_>) -> Content {
            Content::Entry {
                label: plain("Note"),
                list: plain("Notes"),
                value: plain(""),
                takes: ifpdf_view_commands::Takes::Words,
                rows: vec![vec![ifpdf_view_commands::EntryRow {
                    label: plain("One"),
                    note: None,
                    chosen: false,
                    run: count(),
                }]],
                tabs: None,
                run: count(),
                key: "note".to_string(),
                wide: true,
                entered: None,
                focus: false,
            }
        }
    }

    impl Extension for Wide {
        fn name(&self) -> &'static str {
            "wide"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.command(Count(Arc::default()))?;
            r.panel(Box::new(Wide))?;
            r.texts(
                Language::ENGLISH,
                "panel-test-wide-all = Wide\ncommand-test-count = Count\n",
            )
        }
    }

    /// a wide field of a section is as wide as its room at the side panel's least width
    /// and 250 at the usual one, back again at the least; its chevron stays inside. Defects: the
    /// width taken as it is; the narrow one kept after the panel is wide again.
    #[test]
    fn a_wide_field_keeps_to_its_room() {
        let mut bench = bench_with(Arc::new(EngineRender), 1200, 750, &[&Wide]);
        let [usual, least, _] = ifpdf_view_commands::SIDE_WIDTH;
        let field = |bench: &Bench| {
            let mut found = bench.state.bound.iter().filter_map(|(part, id, _)| {
                let widget = bench.harness.get_widget_with_id(*id);
                widget.downcast::<ZoomField>()?;
                (*part == Part::Sections).then_some(*id)
            });
            let one = found.next().expect("the section's field");
            assert!(found.next().is_none(), "one field");
            one
        };
        // The field's box: its input, not the widget the section stretches to its room.
        let boxed = |bench: &Bench, id: WidgetId| {
            let input = bench.harness.get_widget_with_id(id).children()[0].id();
            rect(bench, input)
        };
        for width in [least, usual, least] {
            let settings = json!({ "place": "side", "width": width });
            run(&mut bench, WINDOW_WIDTH.as_str(), settings);
            ran(&mut bench);
            let id = field(&bench);
            let at = boxed(&bench, id);
            let side = rect(&bench, bench.harness.get_widget(SIDE).id());
            let room = bench.state.side_rect.get();
            assert!(at.x1 <= side.x1.min(room.x1), "{width}: {at:?} in {side:?}");
            if width == usual {
                assert_eq!(at.width(), 250.0, "{width}");
            } else {
                assert!(at.width() < 250.0, "{width}: {at:?}");
            }
            let chevron = bench.harness.get_widget_with_id(id).children()[1].id();
            let chevron = rect(&bench, chevron);
            assert!(
                at.x0 <= chevron.x0 && chevron.x1 <= at.x1,
                "{width}: the chevron at {chevron:?} is outside the field at {at:?}"
            );
        }
    }

    struct Probing(Arc<AtomicUsize>);

    impl Extension for Probing {
        fn name(&self) -> &'static str {
            "probing"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.command(Count(self.0.clone()))?;
            r.tool(Box::new(|| Box::new(Probe)))?;
            r.panel(Box::new(All))?;
            r.texts(
                Language::ENGLISH,
                "tool-test-probe = Probe\npanel-test-probe-all = Probe's section\ncommand-test-count = Count\n",
            )
        }
    }

    /// the frame follows the current tool: its button highlighted, its options in a row,
    /// its section after View's; the section's toggle runs once; F10 from the section's focused
    /// field opens the bar's File; back to the hand, View's.
    #[test]
    fn frame_follows_the_tool() {
        let counted = Arc::new(AtomicUsize::new(0));
        let probing = Probing(counted.clone());
        let mut bench = bench_with(Arc::new(EngineRender), 1200, 750, &[&probing]);
        let probe = bound(
            &bench,
            Part::Toolbar,
            TOOL_PICK.as_str(),
            json!({ "id": "test.probe" }),
        );
        click(&mut bench, probe);
        assert_render_snapshot!(bench.harness, "frame_5_context");
        let toggle = bench
            .state
            .bound
            .iter()
            .find(|(part, widget, _)| {
                *part == Part::Sections
                    && bench
                        .harness
                        .get_widget_with_id(*widget)
                        .downcast::<Checkbox>()
                        .is_some()
            })
            .map(|(_, widget, _)| *widget)
            .expect("the section's toggle");
        click(&mut bench, toggle);
        assert_eq!(counted.load(Ordering::SeqCst), 1);
        let field = bench
            .state
            .bound
            .iter()
            .find(|(part, _, bound)| {
                *part == Part::Sections && matches!(bound, Bound::Field { .. })
            })
            .map(|(_, widget, _)| *widget)
            .expect("the section's field");
        let field = (bench.harness.get_widget_with_id(field))
            .downcast::<crate::widgets::amount::Typed>()
            .expect("a form's field")
            .inner()
            .area();
        click(&mut bench, field);
        assert_eq!(bench.harness.focused_widget_id(), Some(field));
        key(&mut bench, Code::F10);
        assert_eq!(open_menu(&bench).as_deref(), Some("File"));
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.hand" }));
        assert_eq!(labels(&bench, OPTIONS_ROW), ["Hand"]);
        assert_eq!(
            labels(&bench, SIDE),
            [
                "Navigator",
                "No document is open.",
                "Quality Control",
                // the inks section's content.
                "Inks",
                "No document is open.",
                // the layers section's content.
                "Layers",
                "No document is open."
            ]
        );
    }

    /// the boundaries' drags reach the arrangement; a narrow window takes from the side
    /// panel, then the drawer, never the center; the stored widths stay; a drag there starts
    /// from the drawn width.
    #[test]
    fn boundaries_and_a_narrow_window() {
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        let handle = |bench: &Bench, place: &'static str| {
            bench
                .state
                .bound
                .iter()
                .find(|(_, _, bound)| *bound == Bound::Width(place))
                .map(|(_, widget, _)| *widget)
                .expect("the handle")
        };
        let side = handle(&bench, "side");
        drag(&mut bench, side, -100.0);
        assert_eq!(data(&bench).arrangement.side_width, 380.0);
        drag(&mut bench, side, 1000.0);
        assert_eq!(data(&bench).arrangement.side_width, 200.0);
        run(
            &mut bench,
            WINDOW_DRAWER.as_str(),
            json!({ "id": "view.pages" }),
        );
        let drawer = handle(&bench, "drawer");
        drag(&mut bench, drawer, 100.0);
        assert_eq!(data(&bench).arrangement.drawer_width, 340.0);

        let mut bench = self::bench(Arc::new(EngineRender), 720, 480);
        run(
            &mut bench,
            WINDOW_DRAWER.as_str(),
            json!({ "id": "view.pages" }),
        );
        for place in ["drawer", "side"] {
            let settings = json!({ "place": place, "width": 480 });
            run(&mut bench, WINDOW_WIDTH.as_str(), settings);
        }
        let center = rect(&bench, bench.harness.get_widget(CENTER).id());
        let drawn = (center.x0 - super::STRIP, center.width(), 720.0 - center.x1);
        assert_eq!(drawn, (240.0, 240.0, 200.0));
        let a = data(&bench).arrangement;
        assert_eq!((a.drawer_width, a.side_width), (480.0, 480.0));
        let drawer = handle(&bench, "drawer");
        drag(&mut bench, drawer, -40.0);
        let center = rect(&bench, bench.harness.get_widget(CENTER).id());
        let drawn = center.x0 - super::STRIP;
        let stored = data(&bench).arrangement.drawer_width;
        assert_eq!(
            (drawn, stored),
            (200.0, 200.0),
            "240 drawn, dragged left 40"
        );
    }

    /// The boundary of the drawer or the side panel.
    fn boundary(bench: &Bench, place: &'static str) -> WidgetId {
        let mut bound = bench.state.bound.iter();
        let found = bound.find(|(_, _, bound)| *bound == Bound::Width(place));
        found.map(|(_, widget, _)| *widget).expect("the boundary")
    }

    /// A press in the middle of a boundary; where it is.
    fn press_boundary(bench: &mut Bench, place: &'static str) -> Point {
        let at = rect(bench, boundary(bench, place)).center();
        bench.harness.mouse_move(at);
        bench
            .harness
            .mouse_button_press(Some(PointerButton::Primary));
        pump(bench);
        at
    }

    /// The pointer `dx` to the right of `from`; where the boundary's middle is after it.
    fn pull_boundary(bench: &mut Bench, place: &'static str, from: Point, dx: f64) -> f64 {
        bench.harness.mouse_move(from + Vec2::new(dx, 0.0));
        pump(bench);
        rect(bench, boundary(bench, place)).center().x
    }

    fn let_go(bench: &mut Bench) {
        bench
            .harness
            .mouse_button_release(Some(PointerButton::Primary));
        pump(bench);
    }

    fn kept_width(place: &str, width: f64) -> Invocation {
        let settings = json!({ "place": place, "width": width });
        invocation(WINDOW_WIDTH.as_str(), settings)
    }

    /// A window with the Pages drawer and the side panel open.
    fn two_panels(width: u32, height: u32) -> Bench {
        let mut bench = bench(Arc::new(EngineRender), width, height);
        let pages = json!({ "id": "view.pages" });
        run(&mut bench, WINDOW_DRAWER.as_str(), pages);
        ran(&mut bench);
        bench
    }

    /// while a boundary is dragged it stands at the pointer, the document has what is left,
    /// and the arrangement is as before; the release keeps the width shown, once.
    #[test]
    fn a_dragged_boundary_follows_the_pointer() {
        for (place, sign) in [("drawer", 1.0), ("side", -1.0)] {
            let (mut bench, _file) = zoom_bench("boundary");
            let pages = json!({ "id": "view.pages" });
            run(&mut bench, WINDOW_DRAWER.as_str(), pages);
            ran(&mut bench);
            let before = data(&bench).arrangement;
            let drawn = bench.state.drawn.get();
            let from = press_boundary(&mut bench, place);
            for by in [30.0, 75.0] {
                let edge = pull_boundary(&mut bench, place, from, sign * by);
                assert_eq!(edge, from.x + sign * by, "{place}: at the pointer");
                let left = 1200.0 - super::STRIP - drawn.0 - drawn.1 - by;
                let view = bench.shell.session().view(bench.window).expect("a view");
                assert_eq!(view.area().width, left, "{place}: the document's area");
                let options = rect(&bench, bench.harness.get_widget(OPTIONS_ROW).id());
                assert_eq!(options.width(), left, "{place}: the tool options bar");
                assert_eq!(data(&bench).arrangement, before, "{place}: nothing kept");
                assert_eq!(ran(&mut bench), [], "{place}: nothing run");
            }
            let_go(&mut bench);
            let (now, a) = (bench.state.drawn.get(), data(&bench).arrangement);
            let (was, shown, kept) = match place {
                "drawer" => (drawn.0, now.0, a.drawer_width),
                _ => (drawn.1, now.1, a.side_width),
            };
            assert_eq!((shown, kept), (was + 75.0, was + 75.0), "{place}");
            assert_eq!(ran(&mut bench), [kept_width(place, shown)], "{place}: once");
            // Let go where it was pressed.
            press_boundary(&mut bench, place);
            let_go(&mut bench);
            assert_eq!(ran(&mut bench), [], "{place}: a press alone");
        }
    }

    /// a boundary dragged past a bound stops there; the pointer back, it is at it again.
    #[test]
    fn a_boundary_stops_at_its_bounds() {
        for (place, sign, [_, least, most]) in [
            ("drawer", 1.0, ifpdf_view_commands::DRAWER_WIDTH),
            ("side", -1.0, ifpdf_view_commands::SIDE_WIDTH),
        ] {
            let mut bench = two_panels(1200, 750);
            let (drawer, side) = bench.state.drawn.get();
            let was = if place == "drawer" { drawer } else { side };
            let from = press_boundary(&mut bench, place);
            for (past, bound, back) in [(1000.0, most, 20.0), (-1000.0, least, -20.0)] {
                let edge = pull_boundary(&mut bench, place, from, sign * past);
                assert_eq!(edge, from.x + sign * (bound - was), "{place}: at {bound}");
                let edge = pull_boundary(&mut bench, place, from, sign * back);
                assert_eq!(edge, from.x + sign * back, "{place}: back from {bound}");
            }
        }
    }

    /// in a window too narrow for the stored widths a drag starts from the drawn one, stops
    /// where the window's bounds hold the panel, and keeps what is drawn; the other panel's stored
    /// width stays.
    #[test]
    fn a_boundary_dragged_in_a_narrow_window() {
        for (place, sign) in [("drawer", 1.0), ("side", -1.0)] {
            for by in [-40.0, 1000.0] {
                let mut bench = two_panels(720, 480);
                // The side panel yields first: beside a drawer at its widest it has nothing to give.
                let other = if place == "drawer" { 480.0 } else { 200.0 };
                for (panel, width) in [("drawer", other), ("side", 480.0)] {
                    run(
                        &mut bench,
                        WINDOW_WIDTH.as_str(),
                        json!({ "place": panel, "width": width }),
                    );
                }
                ran(&mut bench);
                let start = bench.state.drawn.get();
                assert_eq!(
                    start,
                    if place == "drawer" {
                        (240.0, 200.0)
                    } else {
                        (200.0, 240.0)
                    }
                );
                let from = press_boundary(&mut bench, place);
                let edge = pull_boundary(&mut bench, place, from, sign * by);
                // Drawn at the window's bound already: it goes no wider.
                let went = by.min(0.0);
                assert_eq!(edge, from.x + sign * went, "{place} by {by}");
                let_go(&mut bench);
                let width = 240.0 + went;
                assert_eq!(
                    ran(&mut bench),
                    [kept_width(place, width)],
                    "{place} by {by}"
                );
                let a = data(&bench).arrangement;
                let now = bench.state.drawn.get();
                if place == "drawer" {
                    assert_eq!((now.0, a.drawer_width, a.side_width), (width, width, 480.0));
                } else {
                    assert_eq!((now.1, a.side_width, a.drawer_width), (width, width, 200.0));
                }
                assert_eq!(rect(&bench, boundary(&bench, place)).center().x, edge);
            }
        }
    }

    /// Escape in a drag gives the former width back and is used up, the rest of the drag does
    /// nothing, and the keys and a field typed into are as a press on the boundary alone leaves them.
    #[test]
    fn escape_ends_the_drag_of_a_boundary() {
        for typed in [false, true] {
            let after = |escape: bool| {
                let (mut bench, _file) = zoom_bench("boundary-escape");
                if typed {
                    click_on(&mut bench, into_field);
                    type_text(&mut bench, "200");
                    assert_eq!(bench.state.field.get(), Some(bench.state.zoom));
                }
                let drawn = bench.state.drawn.get();
                let from = press_boundary(&mut bench, "side");
                if escape {
                    assert_ne!(pull_boundary(&mut bench, "side", from, -50.0), from.x);
                    // Held until it repeats.
                    for (state, repeat) in [
                        (KeyState::Down, false),
                        (KeyState::Down, true),
                        (KeyState::Up, false),
                    ] {
                        bench.key_event(KeyboardEvent {
                            state,
                            code: Code::Escape,
                            repeat,
                            ..KeyboardEvent::default()
                        });
                    }
                    assert_eq!(bench.state.drawn.get(), drawn, "the former width");
                    assert_eq!(pull_boundary(&mut bench, "side", from, -90.0), from.x);
                }
                let_go(&mut bench);
                assert_eq!(bench.state.drawn.get(), drawn);
                let commands = ran(&mut bench);
                let focus = bench.harness.focused_widget_id();
                let field = (bench.state.field.get(), field_text(&bench));
                // The next Escape is the document's again.
                key(&mut bench, Code::Escape);
                let stop = Invocation::bare(ifpdf_view_commands::DRAW_STOP.as_str());
                assert_eq!(ran(&mut bench), [stop]);
                (commands, focus.is_some(), field.0.is_some(), field.1)
            };
            let pressed = after(false);
            let zoomed = if typed { vec![zoom_set(200.0)] } else { vec![] };
            assert_eq!(pressed.0, zoomed, "a press alone");
            assert_eq!(after(true), pressed, "typed: {typed}");
        }
    }

    /// a drag the system cancels, the window's focus lost, and one whose release no window
    /// heard of, a move with no button held, give the former width back; nothing is kept, and the
    /// next press away from the boundary does not move it.
    #[test]
    fn a_boundary_let_go_unheard() {
        for canceled in [true, false] {
            let mut bench = two_panels(1200, 750);
            let drawn = bench.state.drawn.get();
            let from = press_boundary(&mut bench, "side");
            assert_ne!(pull_boundary(&mut bench, "side", from, -50.0), from.x);
            if canceled {
                let lost = TextEvent::WindowFocusChange(false);
                bench.harness.process_text_event(lost);
            } else {
                let current = PointerState {
                    position: PhysicalPosition::new(from.x - 60.0, from.y),
                    ..PointerState::default()
                };
                let unheld = Pointer::Move(PointerUpdate {
                    pointer: PRIMARY_MOUSE,
                    current,
                    coalesced: vec![],
                    predicted: vec![],
                });
                bench.harness.process_pointer_event(unheld);
            }
            pump(&mut bench);
            assert_eq!(bench.state.drawn.get(), drawn, "canceled: {canceled}");
            assert_eq!(pull_boundary(&mut bench, "side", from, -90.0), from.x);
            let primary = Some(PointerButton::Primary);
            bench.harness.mouse_button_press(primary);
            pump(&mut bench);
            assert_eq!(pull_boundary(&mut bench, "side", from, -150.0), from.x);
            let_go(&mut bench);
            assert_eq!(ran(&mut bench), [], "canceled: {canceled}: nothing kept");
        }
    }

    /// a refresh of the window in the middle of a drag, one that brings another stored width
    /// too, leaves the boundary at the pointer; the drawer closed ends its drag, and opened again
    /// under the same press it has the former width.
    #[test]
    fn a_refresh_during_the_drag_of_a_boundary() {
        let mut bench = two_panels(1200, 750);
        let former = bench.state.drawn.get().0;
        let from = press_boundary(&mut bench, "drawer");
        let edge = pull_boundary(&mut bench, "drawer", from, 50.0);
        run(
            &mut bench,
            ifpdf_view_commands::WINDOW_TOOLBAR.as_str(),
            json!({}),
        );
        assert_eq!(rect(&bench, boundary(&bench, "drawer")).center().x, edge);
        run(
            &mut bench,
            WINDOW_WIDTH.as_str(),
            json!({ "place": "side", "width": 300 }),
        );
        assert_eq!(bench.state.drawn.get(), (former + 50.0, 300.0));
        ran(&mut bench);

        let pages = json!({ "id": "view.pages" });
        for _ in 0..2 {
            run(&mut bench, WINDOW_DRAWER.as_str(), pages.clone());
        }
        ran(&mut bench);
        assert_eq!(bench.state.drawn.get().0, former, "the drag is over");
        pull_boundary(&mut bench, "drawer", from, 90.0);
        let_go(&mut bench);
        assert_eq!(bench.state.drawn.get().0, former);
        assert_eq!(ran(&mut bench), [], "nothing kept");
    }

    /// A drawer with a full mode: none of View's has one. Full, a line far
    /// wider than the drawer.
    struct FullDrawer;

    impl ifpdf_view_commands::Panel for FullDrawer {
        fn spec(&self) -> ifpdf_view_commands::PanelSpec {
            ifpdf_view_commands::PanelSpec::drawer("test.full", Icon("M4 4H20V20H4Z"))
                .with_full_mode()
        }

        fn content(&self, cx: &PanelView<'_>) -> Content {
            let line = if cx.full() {
                "the full mode's line, far wider than any drawer is ever drawn"
            } else {
                "short"
            };
            Content::List(vec![Content::Label(plain(line))])
        }
    }

    impl Extension for FullDrawer {
        fn name(&self) -> &'static str {
            "full"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.panel(Box::new(FullDrawer))
        }
    }

    /// Document at the drawer's first width, of a file whose own profile has a name longer than
    /// a line: the mark stands whole under the name cut short, in both languages.
    #[test]
    fn the_mark_of_the_files_own_profile() {
        use ifpdf_view_document::testing::{cmyk_profile, printed_pdf};
        let name = "Offset on uncoated wood-free paper, 60 lines per cm, positive plates";
        let file = File::new("own-profile", &printed_pdf(Some(cmyk_profile(name))));
        let mut bench = bench(Arc::new(OwnPage), 1200, 640);
        open(&mut bench, &file);
        run(
            &mut bench,
            WINDOW_DRAWER.as_str(),
            json!({ "id": "view.document" }),
        );
        for language in ["en", "ru"] {
            run(&mut bench, "app.language", json!({ "language": language }));
            let place = rect(&bench, bench.harness.get_widget(DRAWER_SCROLL).id());
            let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("screenshots");
            let name = format!("info_own_profile_{language}");
            testing::Picture::of(&mut bench.harness, place).check(&folder, &name);
        }
    }

    /// Messages at the drawer's first width with the three warnings
    /// of the colors View converts, whole in both languages.
    #[test]
    fn the_warnings_of_converted_colors() {
        let pdf = ifpdf_view_document::testing::mixed_colors_pdf();
        let file = File::new("converted-colors", &pdf);
        let mut bench = bench(Arc::new(OwnPage), 1200, 640);
        open(&mut bench, &file);
        run(
            &mut bench,
            WINDOW_DRAWER.as_str(),
            json!({ "id": "view.messages" }),
        );
        for language in ["en", "ru"] {
            run(&mut bench, "app.language", json!({ "language": language }));
            let place = rect(&bench, bench.harness.get_widget(DRAWER_SCROLL).id());
            let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("screenshots");
            let name = format!("color_warnings_{language}");
            testing::Picture::of(&mut bench.harness, place).check(&folder, &name);
        }
    }

    /// Document under both choices and Messages, of a file with
    /// two embedded profiles, one of them on two ranges of pages, in both languages; at the drawer's
    /// least width nothing of either stands out of it.
    #[test]
    fn the_profiles_of_cmyk_objects() {
        let pdf = ifpdf_view_document::testing::two_profiles_pdf();
        let file = File::new("two-profiles", &pdf);
        let mut bench = bench(Arc::new(EngineRender), 1560, 1200);
        open(&mut bench, &file);
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("screenshots");
        let shown = [
            ("view.document", "used", true),
            ("view.document", "ignored", false),
            ("view.messages", "messages", true),
        ];
        let mut open = "";
        for language in ["en", "ru"] {
            run(&mut bench, "app.language", json!({ "language": language }));
            for (panel, name, on) in shown {
                run(&mut bench, "profiles.used", json!({ "on": on }));
                // The command closes the panel that is open.
                if std::mem::replace(&mut open, panel) != panel {
                    run(&mut bench, WINDOW_DRAWER.as_str(), json!({ "id": panel }));
                }
                let place = rect(&bench, bench.harness.get_widget(DRAWER_SCROLL).id());
                let name = format!("profiles_{name}_{language}");
                testing::Picture::of(&mut bench.harness, place).check(&folder, &name);
                for (width, least) in [(160, true), (240, false)] {
                    let settings = json!({ "place": "drawer", "width": width });
                    run(&mut bench, WINDOW_WIDTH.as_str(), settings);
                    if least {
                        fits_the_drawer(&mut bench);
                    }
                }
            }
        }
    }





    #[test]
    fn file_information_in_the_frame() {
        let file = File::new("info", &ifpdf_view_document::testing::info_pdf());
        let mut bench = bench(Arc::new(OwnPage), 1200, 750);
        open(&mut bench, &file);
        let drawer = |bench: &mut Bench, id: &str| {
            let strip = json!({ "id": id });
            let strip = bound(bench, Part::Strip, WINDOW_DRAWER.as_str(), strip);
            click(bench, strip);
        };
        drawer(&mut bench, "view.pages");
        assert_render_snapshot!(bench.harness, "info_1_pages");

        // At 750 high the profile node's last rows fall under the status line.
        let mut bench = self::bench(Arc::new(OwnPage), 1200, 920);
        open(&mut bench, &file);
        drawer(&mut bench, "view.document");
        let still = rect(&bench, bench.harness.get_widget(STATUS_LINE).id()).center();
        bench.harness.mouse_move(still);
        assert_render_snapshot!(bench.harness, "info_2_document");
        run(
            &mut bench,
            WINDOW_WIDTH.as_str(),
            json!({ "place": "drawer", "width": 160 }),
        );
        fits_the_drawer(&mut bench);
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        fits_the_drawer(&mut bench);

        let mut bench = self::bench(Arc::new(ThreeFonts), 1200, 750);
        open(&mut bench, &file);
        drawer(&mut bench, "view.fonts");
        assert_render_snapshot!(bench.harness, "fonts_1_drawer");
        run(
            &mut bench,
            WINDOW_WIDTH.as_str(),
            json!({ "place": "drawer", "width": 160 }),
        );
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        fits_the_drawer(&mut bench);

        let mut bench = bench_with(Arc::new(OwnPage), 1200, 750, &[&FullDrawer]);
        open(&mut bench, &file);
        drawer(&mut bench, "test.full");
        let more = |bench: &Bench| {
            let full = json!({ "id": "test.full" });
            bound(bench, Part::Drawer, SECTION_FULL.as_str(), full)
        };
        let button = more(&bench);
        click(&mut bench, button);
        let arranged = bench.shell.session().arrangement(bench.window).cloned();
        let full = arranged.and_then(|a| a.section("test.full").map(|s| s.full));
        assert_eq!(full, Some(true), "More made it full");
        // The panel keeps its width, and the title's button stays in it.
        let right = rect(&bench, more(&bench)).x1;
        let drawn = STRIP + bench.state.drawn.get().0;
        assert!(
            right <= drawn,
            "Less ends at {right}, the drawer at {drawn}"
        );
    }



    struct ThreeFonts;

    impl Render for ThreeFonts {
        fn plates(
            &self,
            d: &ifpdf_view_document::Document,
            r: &ifpdf_view_drawing::PlatesRequest,
        ) -> Result<Vec<ifpdf_view_drawing::Tile>, ifpdf_view_drawing::DrawError> {
            OwnPage.plates(d, r)
        }

        fn composite(
            &self,
            d: &ifpdf_view_document::Document,
            t: &ifpdf_view_drawing::Tile,
            s: &ifpdf_view_drawing::ShownInks,
        ) -> Result<ifpdf_view_drawing::Composite, ifpdf_view_drawing::DrawError> {
            OwnPage.composite(d, t, s)
        }

        fn swatch(
            &self,
            d: &ifpdf_view_document::Document,
            e: [u16; 4],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            OwnPage.swatch(d, e)
        }

        fn from_lab(
            &self,
            d: &ifpdf_view_document::Document,
            lab: [f32; 3],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            OwnPage.from_lab(d, lab)
        }

        fn to_lab(
            &self,
            d: &ifpdf_view_document::Document,
            rgb: [u8; 3],
        ) -> Result<[f32; 3], ifpdf_view_drawing::DrawError> {
            OwnPage.to_lab(d, rgb)
        }

        fn size(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
        ) -> Result<[f64; 2], ifpdf_view_drawing::DrawError> {
            OwnPage.size(d, page)
        }

        fn raster(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
            ppi: u32,
        ) -> Result<(u32, u32), ifpdf_view_drawing::DrawError> {
            OwnPage.raster(d, page, ppi)
        }

        fn info(
            &self,
            document: &ifpdf_view_document::Document,
            cancel: &ifpdf_host::Cancel,
        ) -> ifpdf_view_document::FileInfo {
            let mut info = document.info(cancel);
            if let Ok(report) = &mut info.report {
                let fonts = &mut report.data.fonts;
                let mut subset = fonts[0].clone();
                subset.name = Some("ABCDEF+Subset".to_string());
                (subset.embedded, subset.subset) = (true, true);
                let mut whole = fonts[0].clone();
                whole.name = Some("Whole".to_string());
                (whole.embedded, whole.subset) = (true, false);
                fonts.insert(0, whole);
                fonts.insert(0, subset);
            }
            info
        }
    }

    /// [`OwnPage`] whose page 1 comes with one Fill left out and the note it carries,
    /// and by reason how many more the engine only counted.
    struct Omits(&'static [(&'static str, u64)]);

    impl Render for Omits {
        fn plates_noted(
            &self,
            d: &ifpdf_view_document::Document,
            r: &ifpdf_view_drawing::PlatesRequest,
        ) -> Result<
            (Vec<ifpdf_view_drawing::Tile>, ifpdf_view_drawing::PageNotes),
            ifpdf_view_drawing::DrawError,
        > {
            let text = "a fill is not drawn";
            let note = ifpdf_view_drawing::PageNote::new("test.lost", text, None);
            let fill = ifpdf_view_drawing::Omission::new(
                ifpdf_view_drawing::Kind::Fill,
                "operands",
                "test.lost",
                text,
            )
            .with_bounds([0.0, 0.0, 300.0, 200.0]);
            let counted = self.0.iter().map(|&(id, more)| (id.to_string(), more));
            let notes = (r.page == 1).then(|| {
                ifpdf_view_drawing::PageNotes::new([note]).with_omissions([fill], counted)
            });
            Ok((self.plates(d, r)?, notes.unwrap_or_default()))
        }

        fn plates(
            &self,
            d: &ifpdf_view_document::Document,
            r: &ifpdf_view_drawing::PlatesRequest,
        ) -> Result<Vec<ifpdf_view_drawing::Tile>, ifpdf_view_drawing::DrawError> {
            OwnPage.plates(d, r)
        }

        fn composite(
            &self,
            d: &ifpdf_view_document::Document,
            t: &ifpdf_view_drawing::Tile,
            s: &ifpdf_view_drawing::ShownInks,
        ) -> Result<ifpdf_view_drawing::Composite, ifpdf_view_drawing::DrawError> {
            OwnPage.composite(d, t, s)
        }

        fn swatch(
            &self,
            d: &ifpdf_view_document::Document,
            e: [u16; 4],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            OwnPage.swatch(d, e)
        }

        fn from_lab(
            &self,
            d: &ifpdf_view_document::Document,
            lab: [f32; 3],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            OwnPage.from_lab(d, lab)
        }

        fn to_lab(
            &self,
            d: &ifpdf_view_document::Document,
            rgb: [u8; 3],
        ) -> Result<[f32; 3], ifpdf_view_drawing::DrawError> {
            OwnPage.to_lab(d, rgb)
        }

        fn size(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
        ) -> Result<[f64; 2], ifpdf_view_drawing::DrawError> {
            OwnPage.size(d, page)
        }

        fn raster(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
            ppi: u32,
        ) -> Result<(u32, u32), ifpdf_view_drawing::DrawError> {
            OwnPage.raster(d, page, ppi)
        }
    }

    /// the shell composes what the engine left out of the page shown: the
    /// status part with its "see Messages" and the triangle on the page, for a page with an object
    /// left out; for a clean page, neither. With the Hand current, the pointer over the triangle
    /// is the arrow, and a press and release there opens Messages while the page stays; away from
    /// it the Hand has its press.
    ///
    ///
    #[test]
    fn a_page_drawn_with_omissions_says_so_at_the_page() {
        let file = File::new("omits", &ifpdf_view_document::testing::info_pdf());
        let mut bench = bench(Arc::new(Omits(&[])), 1200, 750);
        open(&mut bench, &file);
        let part = "Drawn with omissions (1 object): see Messages";
        let triangle = |shown: &crate::shell::Shown| {
            shown.overlay.iter().any(|mark| {
                matches!(mark.shape, ifpdf_view_commands::Shape::Polygon(_))
                    && mark.space == ifpdf_view_commands::Space::Surface
                    && matches!(mark.style, ifpdf_view_commands::Style::Sign(_))
            })
        };
        let status = data(&bench).status;
        assert!(status.contains(part), "status: {status}");
        assert!(triangle(&bench.shell.shown(bench.window)), "the triangle");

        // Turned twice, the triangle still stands right of the shown page.
        run(&mut bench, "view.turn.clockwise", json!({}));
        run(&mut bench, "view.turn.clockwise", json!({}));
        pump(&mut bench);
        let view = bench.shell.session().view(bench.window).expect("a view");
        let [width, height] = view.page_size().expect("the page's size");
        let corners = [[0.0, 0.0], [width, 0.0], [0.0, height], [width, height]];
        let right = (corners.iter())
            .filter_map(|&corner| view.area_point(corner))
            .map(|[x, _]| x)
            .fold(f64::MIN, f64::max);
        let shown = bench.shell.shown(bench.window);
        let left = shown.overlay.iter().find_map(|mark| match &mark.shape {
            ifpdf_view_commands::Shape::Polygon(points)
                if matches!(mark.style, ifpdf_view_commands::Style::Sign(_)) =>
            {
                points.iter().map(|point| point[0]).reduce(f64::min)
            }
            _ => None,
        });
        let left = left.expect("the triangle, turned");
        assert!(left >= right, "the triangle at {left}, the page to {right}");

        // The triangle's press before the Hand's, and the arrow over it; the
        // page larger than the area, so that the Hand can move it.
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.hand" }));
        run(&mut bench, "view.zoom.set", json!({ "scale": 4.0 }));
        pump(&mut bench);
        let shown = bench.shell.shown(bench.window);
        let triangle_at = shown.overlay.iter().find_map(|mark| match &mark.shape {
            ifpdf_view_commands::Shape::Polygon(points)
                if matches!(mark.style, ifpdf_view_commands::Style::Sign(_)) =>
            {
                let xs = points.iter().map(|point| point[0]);
                let ys = points.iter().map(|point| point[1]);
                let (x0, x1) = (
                    xs.clone().fold(f64::MAX, f64::min),
                    xs.fold(f64::MIN, f64::max),
                );
                let (y0, y1) = (
                    ys.clone().fold(f64::MAX, f64::min),
                    ys.fold(f64::MIN, f64::max),
                );
                Some([(x0 + x1) / 2.0, (y0 + y1) / 2.0])
            }
            _ => None,
        });
        let at = triangle_at.expect("the triangle's middle");
        let area = (bench.shell.session().view(bench.window))
            .expect("a view")
            .area();
        let away = [area.width / 2.0, area.height / 2.0];
        let shape = |bench: &Bench| bench.shell.shape(bench.window);
        mouse(&mut bench, PointerKind::Move, false, at, false);
        assert_eq!(shape(&bench), ifpdf_view_commands::PointerShape::default());
        mouse(&mut bench, PointerKind::Move, false, away, false);
        assert_eq!(shape(&bench), ifpdf_view_commands::PointerShape::Hand);
        let drawer = |bench: &Bench| {
            (bench.shell.session().arrangement(bench.window)).and_then(|a| a.drawer.clone())
        };
        let corner = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window).expect("a view");
            view.area_point([0.0, 0.0]).expect("the corner")
        };
        mouse(&mut bench, PointerKind::Move, false, at, false);
        mouse(&mut bench, PointerKind::Down, true, at, false);
        mouse(&mut bench, PointerKind::Up, false, at, false);
        assert_eq!(
            drawer(&bench).as_deref(),
            Some(ifpdf_view_commands::MESSAGES)
        );
        let closed = json!({ "id": ifpdf_view_commands::MESSAGES, "open": false });
        run(&mut bench, "window.drawer", closed);
        pump(&mut bench);
        // A press on the triangle, moved off it: the page stays and nothing opens.
        let before = corner(&bench);
        let left_of = |[x, y]: [f64; 2]| [x - 40.0, y];
        mouse(&mut bench, PointerKind::Down, true, at, false);
        mouse(&mut bench, PointerKind::Move, true, left_of(at), false);
        mouse(&mut bench, PointerKind::Up, false, left_of(at), false);
        assert_eq!(corner(&bench), before, "the page stays");
        assert_eq!(drawer(&bench), None, "nothing opens");
        // The same away from it: the Hand moves the page.
        mouse(&mut bench, PointerKind::Move, false, away, false);
        mouse(&mut bench, PointerKind::Down, true, away, false);
        mouse(&mut bench, PointerKind::Move, true, left_of(away), false);
        mouse(&mut bench, PointerKind::Up, false, left_of(away), false);
        let after = corner(&bench);
        assert!(
            (after[0] - (before[0] - 40.0)).abs() < 0.5 && (after[1] - before[1]).abs() < 0.5,
            "the page from {before:?} to {after:?}"
        );

        run(&mut bench, PAGE_GO.as_str(), json!({ "page": 2 }));
        pump(&mut bench);
        let status = data(&bench).status;
        assert!(status.contains("Page 2 of 2"), "status: {status}");
        assert!(!status.contains("Drawn with omissions"), "status: {status}");
        assert!(!triangle(&bench.shell.shown(bench.window)), "no triangle");
    }

    /// a page the engine draws without an image it does not draw yet, through the
    /// engine, Messages open: the triangle at the page, the frame at the image's bounds, the row
    /// of page 1's Image with the line that says the engine does not draw it yet, and the status
    /// part. Defect: that line clipped or overflowing in the drawer at 1200 × 750; the first
    /// picture of an omission's row and frame.
    #[test]
    fn a_page_the_engine_does_not_draw_in_full_in_the_window() {
        let file = File::new("unmodeled", &ifpdf_view_document::testing::unmodeled_pdf());
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        open(&mut bench, &file);
        let messages = json!({ "id": ifpdf_view_commands::MESSAGES, "open": true });
        run(&mut bench, "window.drawer", messages);
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "omitted_1_not_yet");
    }

    /// the engine's notes unfolded in the drawer at its least width, on a page with a note on
    /// a layer and one on a form XObject whose place is hidden, through the engine; then in
    /// Russian, where the heading's words do not fit. Defects: a note's text in a strip a few
    /// letters wide, a cut number of the form or a cut "Hidden"; the count of the notes cut with
    /// the words.
    #[test]
    fn the_engine_notes_in_the_drawer_at_its_least_width() {
        let file = File::new("notes", &ifpdf_view_document::testing::stray_layers_pdf());
        let mut bench = bench(Arc::new(EngineRender), 400, 700);
        open(&mut bench, &file);
        run(&mut bench, PAGE_GO.as_str(), json!({ "page": 2 }));
        let messages = json!({ "id": ifpdf_view_commands::MESSAGES, "open": true });
        run(&mut bench, "window.drawer", messages);
        let narrow = json!({ "place": "drawer", "width": 160 });
        run(&mut bench, WINDOW_WIDTH.as_str(), narrow);
        run(&mut bench, "omitted.others", json!({ "shown": true }));
        assert_render_snapshot!(bench.harness, "omitted_2_notes_narrow");

        run(&mut bench, "app.language", json!({ "language": "ru" }));
        let words = drawer_labels(&bench, &|text| text == "Технические замечания");
        let count = drawer_labels(&bench, &|text| text == "2");
        let ([(_, words)], [(_, count)]) = (words.as_slice(), count.as_slice()) else {
            panic!("the heading's words {words:?} and count {count:?}");
        };
        let row = drawer_row(&bench, "2");
        assert!(
            words.x1 <= count.x0 && count.width() > 0.0 && count.x1 <= row.x1,
            "the count at {count:?} after {words:?} in the row {row:?}"
        );
    }

    /// the engine's notes on layers and on a form unfolded, that of the "Dieline" shown:
    /// its row selected, and the bold frame round what the layer draws on the page. Defects: a long
    /// name of a layer or "Place unknown" cut in the drawer, a frame that is not seen.
    #[test]
    fn a_note_of_the_engine_shows_its_layer_in_the_window() {
        let file = File::new("layers", &ifpdf_view_document::testing::stray_layers_pdf());
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        open(&mut bench, &file);
        let messages = json!({ "id": ifpdf_view_commands::MESSAGES, "open": true });
        run(&mut bench, "window.drawer", messages);
        run(&mut bench, "omitted.others", json!({ "shown": true }));
        run(&mut bench, "notes.show", json!({ "note": 1 }));
        assert_render_snapshot!(bench.harness, "omitted_3_note_of_a_layer");
    }

    /// the engine's note on two empty forms unfolded, the one whose box is a line shown:
    /// its row selected, and the bold frame flat along the line. Defects: a frame round a line that is
    /// not seen; the row's words cut.
    #[test]
    fn a_note_of_the_engine_shows_an_empty_form_in_the_window() {
        let file = File::new("empty", &ifpdf_view_document::testing::noted_pdf());
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        open(&mut bench, &file);
        run(&mut bench, PAGE_GO.as_str(), json!({ "page": 2 }));
        let messages = json!({ "id": ifpdf_view_commands::MESSAGES, "open": true });
        run(&mut bench, "window.drawer", messages);
        run(&mut bench, "omitted.others", json!({ "shown": true }));
        run(&mut bench, "notes.show", json!({ "note": 1 }));
        assert_render_snapshot!(bench.harness, "omitted_4_note_of_an_empty_form");
    }

    /// The box of the drawer's row that holds the label `text`.
    fn drawer_row(bench: &Bench, text: &str) -> Rect {
        fn holds(widget: masonry::core::WidgetRef<'_, dyn Widget>, text: &str) -> bool {
            label_text(&widget).is_some_and(|label| label == text)
                || (widget.children().into_iter()).any(|child| holds(child, text))
        }
        fn find(widget: masonry::core::WidgetRef<'_, dyn Widget>, text: &str) -> Option<WidgetId> {
            if widget.short_type_name() == "InkRow" && holds(widget, text) {
                return Some(widget.id());
            }
            let children = widget.children();
            children.into_iter().find_map(|child| find(child, text))
        }
        let drawer = bench.harness.get_widget(DRAWER).id();
        let row = find(bench.harness.get_widget_with_id(drawer), text);
        rect(bench, row.expect("the row of the label"))
    }

    /// a page the engine draws with repairs and without an image, through the engine,
    /// Messages open, at scale 4: the Image under "Not Drawn" and in red; the two defects under
    /// "Repaired", their four objects in dashed frames; the triangle and right of it the wrench,
    /// outside the page's top right corner; both numbers in the status line. Defect: a wrench that
    /// does not draw or is a blot at 16 pixels, a dashed frame the surface leaves out, texts cut
    /// in the drawer.
    #[test]
    fn a_page_drawn_with_repairs_beside_what_is_missing_in_the_window() {
        let file = File::new("repairs", &ifpdf_view_document::testing::repairs_pdf());
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        open(&mut bench, &file);
        let messages = json!({ "id": ifpdf_view_commands::MESSAGES, "open": true });
        run(&mut bench, "window.drawer", messages);
        run(&mut bench, "view.zoom.set", json!({ "scale": 4.0 }));
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "repaired_1_beside_missing");
    }

    /// The toy of a format that gives a PDF, registered as a module is.
    struct Wraps(Arc<testing::wrapped::Switches>);

    impl Extension for Wraps {
        fn name(&self) -> &'static str {
            "test.wraps"
        }

        fn register(
            &self,
            r: &mut ifpdf_view_commands::Registrar,
        ) -> Result<(), ifpdf_view_commands::Error> {
            let maker = testing::wrapped::maker(&self.0);
            r.guest_made(ifpdf_view_commands::Origin::Module, maker)
        }
    }

    /// A window showing the PDF `pdf` the toy makes of a file, with `remarks` about it.
    fn told_of(
        render: Arc<dyn Render>,
        (size, scale): ((u32, u32), f64),
        pdf: Vec<u8>,
        remarks: Vec<ifpdf_view_extension::Remark>,
    ) -> Bench {
        use testing::wrapped::{Switches, give, wrap};
        static FILES: AtomicUsize = AtomicUsize::new(0);
        let file = FILES.fetch_add(1, Ordering::Relaxed);
        let name = format!("ifpdf-view-remarks-{}-{file}.wrapped", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, wrap(&pdf)).expect("the file is written");
        let switches: Arc<Switches> = Arc::default();
        switches.makes(move |reach| give(reach, &pdf, remarks.clone()));
        let mut bench = bench_at(render, size, scale, &[&Wraps(switches)]);
        let open = Invocation::open_path(path.to_str().expect("a Unicode path"));
        bench.shell.run(bench.window, open);
        pump(&mut bench);
        std::fs::remove_file(&path).expect("the file goes");
        bench
    }

    /// A remark about the objects at `places` of page 1.
    fn placed(
        level: ifpdf_view_extension::Level,
        text: &str,
        places: &[[f64; 4]],
    ) -> ifpdf_view_extension::Remark {
        let of = |&rect| ifpdf_view_extension::PageRect { page: 1, rect };
        ifpdf_view_extension::Remark {
            places: places.iter().map(of).collect(),
            ..about(level, text)
        }
    }

    fn about(level: ifpdf_view_extension::Level, text: &str) -> ifpdf_view_extension::Remark {
        ifpdf_view_extension::Remark {
            level,
            text: ifpdf_view_extension::Text::Plain(text.to_string()),
            places: Vec::new(),
            asks: false,
        }
    }

    /// what the triangle says changes where its box does not: a warning about the
    /// file, then on another page an object not drawn too. Its name, its tooltip and the heading
    /// its press opens Messages at are the new ones. Defect: the texts of the page before.
    #[test]
    fn a_sign_says_what_it_stands_for_where_its_box_stays() {
        use crate::widgets::page_sign::PageSign;
        use ifpdf_view_extension::Level;

        let pdf = ifpdf_view_document::testing::info_pdf();
        let remarks = vec![testing::wrapped::told(Level::Warning, 1)];
        let render = Arc::new(Omits(&[]));
        let mut bench = told_of(render, ((1200, 750), 1.0), pdf, remarks);
        run(&mut bench, "view.zoom.set", json!({ "scale": 8.0 }));
        let mut says = |page: usize| {
            run(&mut bench, PAGE_GO.as_str(), json!({ "page": page }));
            pump(&mut bench);
            let surface = bench.harness.get_widget(crate::view::SURFACE);
            let children = surface.children();
            let sign = (children.iter())
                .find_map(|child| child.downcast::<PageSign>())
                .expect("the triangle");
            let says = sign.inner().says().clone();
            (rect(&bench, sign.id()), says)
        };
        let (at, warned) = says(2);
        assert_eq!(
            (warned.name.as_str(), warned.tip.as_str(), warned.heading),
            (
                "File with warnings",
                "This file has warnings: they are in Messages.",
                "remarks-title"
            )
        );
        let (still, both) = says(1);
        assert_eq!(still, at, "the box stays");
        assert_eq!(
            (both.name.as_str(), both.tip.as_str(), both.heading),
            (
                "Drawn with omissions",
                "Drawn with omissions: the objects are in Messages. \
                 This file has warnings: they are in Messages.",
                "omitted-title"
            )
        );
    }

    /// Messages with three errors, a warning and a note about the file over an object not
    /// drawn, the triangle at the page and those of the rows red, the warning's yellow, each text
    /// whole. Defects: a text cut or run out of the drawer, a sign's color of the wrong level.
    #[test]
    fn the_remarks_about_a_file_in_the_window() {
        use ifpdf_view_extension::{Level, Remark, Text};

        let remarks = vec![
            Remark::from(Text::Plain("Made from 2 pages.".to_string())),
            placed(
                Level::Warning,
                "The font HolmGrotesk-Medium is taken from the system: its letters may differ.",
                &[[12.0, 14.0, 40.0, 40.0]],
            ),
            placed(
                Level::Error,
                "The font AldermoorCondensed-ExtraBoldItalicDisplay is not on this computer: the \
                 text in it is set in another font, and its lines may break elsewhere.",
                &[
                    [10.0, 70.0, 40.0, 90.0],
                    [44.0, 70.0, 62.0, 90.0],
                    [66.0, 70.0, 90.0, 90.0],
                ],
            ),
            about(
                Level::Error,
                "The font Quillon-Book is not on this computer.",
            ),
            about(Level::Error, "The picture back.tif was not found."),
        ];
        let pdf = ifpdf_view_document::testing::unmodeled_pdf();
        let mut bench = told_of(Arc::new(EngineRender), ((1200, 750), 1.0), pdf, remarks);
        let messages = json!({ "id": ifpdf_view_commands::MESSAGES, "open": true });
        run(&mut bench, "window.drawer", messages);
        let show = json!({ "remark": 1, "place": 2 });
        run(&mut bench, "remarks.show", show);
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "remarks_1_messages");
    }

    /// a press on the text of a remark with places is one on its row, and a
    /// screen reader meets one row for the two. Defect: the line "Error" alone can be pressed; two
    /// controls that do one thing.
    #[test]
    fn a_press_on_the_text_of_a_message_shows_its_place() {
        use ifpdf_view_extension::Level;
        use masonry::accesskit::{NodeId, Role, TreeId};

        let text = "A picture was not found.";
        let remarks = vec![placed(Level::Error, text, &[[10.0, 70.0, 40.0, 90.0]; 2])];
        let pdf = ifpdf_view_document::testing::info_pdf();
        let mut bench = told_of(Arc::new(EngineRender), ((1200, 750), 1.0), pdf, remarks);
        let messages = json!({ "id": ifpdf_view_commands::MESSAGES, "open": true });
        run(&mut bench, "window.drawer", messages);
        pump(&mut bench);
        let controls = |bench: &Bench| -> Vec<WidgetId> {
            (bench.state.bound.iter())
                .filter(|(_, _, bound)| {
                    matches!(bound, Bound::Row { run: Some(run), .. } if run.id == "remarks.show")
                })
                .map(|(_, id, _)| *id)
                .collect()
        };
        let [row, under] = controls(&bench)[..] else {
            panic!("the row and its text");
        };
        assert_eq!(labels_under(&bench, under), [text]);
        let _ = bench.harness.render();
        let role = |id: WidgetId| {
            let tree = bench.harness.access_tree().state();
            let node = tree.node_by_tree_local_id(NodeId::from(id), TreeId::ROOT);
            node.map(|node| node.role())
        };
        assert_eq!(role(row), Some(Role::Row));
        assert_ne!(role(under), Some(Role::Row));

        let place = rect(&bench, under).center();
        press_at(&mut bench, place, PointerButton::Primary, false);
        pump(&mut bench);
        let row = controls(&bench)[0];
        assert_eq!(labels_under(&bench, row), ["Error", "1 of 2"]);
    }

    /// with every panel closed, a warning about the file and an object drawn with a repair:
    /// the yellow triangle and the yellow wrench, and the status line. While the window waits for
    /// its level, the veil dims the page round the triangle and not the triangle. Defect: a sign that
    /// needs a panel, a warning in red, a sign under the veil.
    #[test]
    fn a_warning_about_a_file_with_every_panel_closed() {
        use ifpdf_view_extension::Level;

        // A real has no exponent (ISO 32000-2, 7.3.3): the engine reads it another way.
        let content = b"0 0.8 0.6 0 k 10 80 80 12 re f 10 40 .2e2 20 re f".to_vec();
        let page = [("<< >>".to_string(), content)];
        let pdf = ifpdf_view_document::testing::pages_pdf(100.0, 100.0, &page);
        let remarks = vec![about(Level::Warning, "A warning")];
        let mut bench = told_of(Arc::new(EngineRender), ((900, 600), 1.0), pdf, remarks);
        run(&mut bench, "window.side", json!({ "shown": false }));
        run(&mut bench, "view.zoom.set", json!({ "scale": 4.0 }));
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "remarks_2_warning");

        let surface = bench.harness.get_widget(crate::view::SURFACE);
        let sign = (surface.children().iter())
            .find_map(|child| child.downcast::<crate::widgets::page_sign::PageSign>())
            .expect("the triangle")
            .id();
        let at = rect(&bench, sign);
        let clear = bench.harness.render();
        let mut shown = bench.shell.shown(bench.window);
        shown.preparing = Some(0.43);
        let texts = bench.shell.texts();
        view::refresh(&mut bench.harness, &shown, texts);
        let veiled = bench.harness.render();
        let spots = (at.y0 as u32..at.y1 as u32)
            .flat_map(|y| (at.x0 as u32..at.x1 as u32).map(move |x| (x, y)));
        let (filled, round): (Vec<_>, Vec<_>) =
            spots.partition(|(x, y)| clear.get_pixel(*x, *y).0[..3] == [255, 200, 0]);
        let same = |(x, y): &(u32, u32)| clear.get_pixel(*x, *y) == veiled.get_pixel(*x, *y);
        assert!(!filled.is_empty(), "the yellow triangle");
        assert!(!round.iter().all(same), "the veil is over the page");
        assert!(filled.iter().all(same), "the veil is not over the sign");
    }

    /// [`OwnPage`] with thirty fills left out and one repair, two repairs once the flag is on.
    ///
    struct Faulty(Arc<std::sync::atomic::AtomicBool>);

    impl Render for Faulty {
        fn plates_noted(
            &self,
            d: &ifpdf_view_document::Document,
            r: &ifpdf_view_drawing::PlatesRequest,
        ) -> Result<
            (Vec<ifpdf_view_drawing::Tile>, ifpdf_view_drawing::PageNotes),
            ifpdf_view_drawing::DrawError,
        > {
            use ifpdf_view_drawing::{Kind, Omission, PageNotes, Repair};

            let left = |n: usize| {
                Omission::new(Kind::Fill, "operands", "test.lost", "a fill is not drawn")
                    .with_bounds([0.0, 0.0, 600.0 + n as f64, 900.0])
            };
            let repairs = 1 + usize::from(self.0.load(Ordering::SeqCst));
            let mended = |n: usize| {
                Repair::new(Kind::Fill, "operands", "test.fixed", format!("repair {n}"))
                    .with_bounds([0.0, 0.0, 600.0, 900.0])
            };
            let notes = PageNotes::default()
                .with_omissions((0..30).map(left), [])
                .with_repairs((0..repairs).map(mended), []);
            Ok((self.plates(d, r)?, notes))
        }

        fn plates(
            &self,
            d: &ifpdf_view_document::Document,
            r: &ifpdf_view_drawing::PlatesRequest,
        ) -> Result<Vec<ifpdf_view_drawing::Tile>, ifpdf_view_drawing::DrawError> {
            OwnPage.plates(d, r)
        }

        fn composite(
            &self,
            d: &ifpdf_view_document::Document,
            t: &ifpdf_view_drawing::Tile,
            s: &ifpdf_view_drawing::ShownInks,
        ) -> Result<ifpdf_view_drawing::Composite, ifpdf_view_drawing::DrawError> {
            OwnPage.composite(d, t, s)
        }

        fn swatch(
            &self,
            d: &ifpdf_view_document::Document,
            e: [u16; 4],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            OwnPage.swatch(d, e)
        }

        fn from_lab(
            &self,
            d: &ifpdf_view_document::Document,
            lab: [f32; 3],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            OwnPage.from_lab(d, lab)
        }

        fn to_lab(
            &self,
            d: &ifpdf_view_document::Document,
            rgb: [u8; 3],
        ) -> Result<[f32; 3], ifpdf_view_drawing::DrawError> {
            OwnPage.to_lab(d, rgb)
        }

        fn size(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
        ) -> Result<[f64; 2], ifpdf_view_drawing::DrawError> {
            OwnPage.size(d, page)
        }

        fn raster(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
            ppi: u32,
        ) -> Result<(u32, u32), ifpdf_view_drawing::DrawError> {
            OwnPage.raster(d, page, ppi)
        }
    }

    /// a sign at the page opens Messages at its heading, or as near as the list's
    /// end lets: from closed, and again when Messages stands open and scrolled elsewhere; opened
    /// by the strip Messages starts at its top, and a new message moves nothing. Defects: the
    /// heading at the bottom edge, a second press that does nothing, a scroll at every refresh.
    #[test]
    fn a_sign_at_the_page_opens_messages_at_its_heading() {
        let more = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let file = File::new("faulty", &ifpdf_view_document::testing::info_pdf());
        let mut bench = bench(Arc::new(Faulty(Arc::clone(&more))), 1200, 420);
        open(&mut bench, &file);
        let scroll = bench.harness.get_widget(DRAWER_SCROLL).id();
        let offset = |bench: &Bench| {
            let drawer = bench.harness.get_widget(DRAWER).id();
            rect(bench, scroll).y0 - rect(bench, drawer).y0
        };
        // How far the heading stands under the drawer's top, and the drawer's end under its bottom.
        let stands = |bench: &Bench, heading: &str| {
            let Some(Content::List(items)) = data(bench).drawer.map(|drawer| drawer.content) else {
                panic!("Messages is open");
            };
            let named = ifpdf_view_commands::Text::Key(super::key(heading));
            let at = (items.iter())
                .position(|item| matches!(item, Content::Heading { text, .. } if *text == named));
            let drawer = bench.harness.get_widget(DRAWER);
            let item = drawer.children()[1].children()[0].children()[at.expect("the heading")].id();
            let (shown, column) = (rect(bench, scroll), rect(bench, drawer.id()));
            [rect(bench, item).y0 - shown.y0, column.y1 - shown.y1]
        };
        let sign = |bench: &mut Bench, which: usize| {
            let [left, top, right, bottom] = {
                let signs = bench.shell.session().signs(bench.window);
                signs[which].as_ref().expect("the sign").at
            };
            let surface = rect(bench, bench.harness.get_widget(crate::view::SURFACE).id());
            let middle = Vec2::new((left + right) / 2.0, (top + bottom) / 2.0);
            bench.harness.mouse_move(surface.origin() + middle);
            pump(bench);
            bench
                .harness
                .mouse_button_press(Some(PointerButton::Primary));
            bench
                .harness
                .mouse_button_release(Some(PointerButton::Primary));
            pump(bench);
        };
        let wheel = |bench: &mut Bench, by: f64| {
            bench.harness.mouse_move(rect(bench, scroll).center());
            bench.harness.mouse_wheel(Vec2::new(0.0, by));
            pump(bench);
        };
        let at_top = |[top, end]: [f64; 2]| top.abs() < 1.0 || (top > 0.0 && end.abs() < 1.0);

        sign(&mut bench, 1);
        assert!(offset(&bench) > 0.0, "scrolled");
        let first = stands(&bench, "repaired-title");
        assert!(at_top(first), "{first:?}");
        wheel(&mut bench, 200.0);
        assert!(!at_top(stands(&bench, "repaired-title")), "wheeled away");
        sign(&mut bench, 1);
        assert_eq!(stands(&bench, "repaired-title"), first);
        sign(&mut bench, 0);
        let triangle = stands(&bench, "omitted-title");
        assert!(at_top(triangle), "{triangle:?}");

        wheel(&mut bench, -100.0);
        let was = offset(&bench);
        let rows = |bench: &Bench| labels(bench, DRAWER).len();
        let before = rows(&bench);
        more.store(true, Ordering::SeqCst);
        run(&mut bench, "view.zoom.set", json!({ "scale": 3.0 }));
        pump(&mut bench);
        assert!(rows(&bench) > before, "a new message");
        assert_eq!(offset(&bench), was);

        let id = ifpdf_view_commands::MESSAGES;
        for open in [false, true] {
            let drawer = json!({ "id": id, "open": open });
            run(&mut bench, WINDOW_DRAWER.as_str(), drawer);
        }
        assert_eq!(offset(&bench), 0.0, "from the strip, at its top");
    }

    /// the row of what the engine only counted stands whole in Messages at the
    /// drawer's usual width, in English and in Russian. Defect: a text that grows past its row.
    #[test]
    fn the_row_of_what_is_only_counted_fits_messages() {
        let file = File::new("counted", &ifpdf_view_document::testing::info_pdf());
        let mut bench = bench(Arc::new(Omits(&[("operands", 3)])), 1200, 750);
        open(&mut bench, &file);
        let messages = json!({ "id": ifpdf_view_commands::MESSAGES, "open": true });
        run(&mut bench, "window.drawer", messages);
        pump(&mut bench);
        for language in ["en", "ru"] {
            run(&mut bench, "app.language", json!({ "language": language }));
            let says = ifpdf_view_commands::Text::Key(super::key("omitted-more"));
            let says = crate::content::text(bench.shell.texts(), &says);
            let row = label_id(&bench, DRAWER, &says);
            let widget = bench.harness.get_widget_with_id(row);
            let label = widget.downcast::<Elided>().expect("a label of one line");
            let (whole, has) = (label.whole_width(), rect(&bench, row).width());
            assert!(whole <= has, "{says}: {whole} in {has}");
        }
    }

    /// `test.listens`: a tool that keeps the kinds of the pointer's events it gets and gives the
    /// boxes set.
    #[derive(Clone, Default)]
    struct Listens {
        heard: Arc<std::sync::Mutex<Vec<PointerKind>>>,
        tags: Arc<std::sync::Mutex<Option<Arc<[ifpdf_view_commands::Tag]>>>>,
    }

    impl Tool for Listens {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                id: "test.listens",
                chord: None,
                icon: Icon("M5 5H19V19H5Z"),
                toolbar: None,
                shape: ifpdf_view_commands::PointerShape::default(),
            }
        }

        fn pointer(&mut self, _: &mut ToolContext<'_>, event: &PointerEvent) -> Reply {
            self.heard.lock().expect("the list").push(event.kind);
            Reply::Ignored
        }

        fn tags(&self, _: &ToolView<'_>) -> Option<Arc<[ifpdf_view_commands::Tag]>> {
            self.tags.lock().expect("the boxes").clone()
        }
    }

    struct Listening(Listens);

    impl Extension for Listening {
        fn name(&self) -> &'static str {
            "listening"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            let tool = self.0.clone();
            r.tool(Box::new(move || Box::new(tool.clone())))?;
            r.texts(Language::ENGLISH, "tool-test-listens = Listens\n")
        }
    }

    /// the triangle and the wrench at the page say what they are: a tooltip each,
    /// clear of both, and two buttons for a screen reader, whose press opens Messages. A tool gets
    /// no `Leave` while the pointer is over the page or a sign, and one as it goes from either to
    /// anything else, a box beside what the tool found too. Defects: no tooltip, or the other
    /// sign's; a gauge or a lens that loses its place at every pass over a sign.
    #[test]
    fn the_signs_at_the_page_say_what_they_are() {
        use masonry::accesskit::{Action, NodeId, Role, TreeId};

        let tool = Listens::default();
        let file = File::new("signs", &ifpdf_view_document::testing::repairs_pdf());
        let extension = Listening(tool.clone());
        let mut bench = bench_with(Arc::new(EngineRender), 1200, 750, &[&extension]);
        open(&mut bench, &file);
        run(&mut bench, "view.zoom.set", json!({ "scale": 4.0 }));
        let pick = json!({ "id": "test.listens" });
        run(&mut bench, TOOL_PICK.as_str(), pick);
        pump(&mut bench);
        let of_type = |bench: &Bench, name: &str| -> Vec<WidgetId> {
            let surface = bench.harness.get_widget(crate::view::SURFACE);
            (surface.children().iter())
                .filter(|child| child.short_type_name() == name)
                .map(|child| child.id())
                .collect()
        };
        let signs = of_type(&bench, "PageSign");
        let [triangle, wrench] = signs[..] else {
            panic!("two signs: {signs:?}");
        };
        let both = rect(&bench, triangle).union(rect(&bench, wrench));

        let names = [
            (triangle, "Drawn with omissions", "objects"),
            (wrench, "Drawn with repairs", "defects"),
        ];
        for (sign, name, what) in names {
            rest_on(&mut bench, sign);
            let (text, at) = tooltip(&mut bench, sign).expect("the sign's tooltip");
            assert_eq!(text, format!("{name}: the {what} are in Messages."));
            assert_eq!(at.intersect(both).area(), 0.0, "{at:?} clear of {both:?}");
            bench.harness.redraw();
            let node = bench.harness.access_tree();
            let node = (node.state()).node_by_tree_local_id(NodeId::from(sign), TreeId::ROOT);
            let node = node.expect("the sign's node");
            assert_eq!(
                (node.role(), node.label()),
                (Role::Button, Some(name.into()))
            );
            let drawer = |bench: &Bench| {
                let arrangement = bench.shell.session().arrangement(bench.window);
                arrangement.and_then(|arrangement| arrangement.drawer.clone())
            };
            assert_eq!(drawer(&bench), None);
            testing::acme::ask(&mut bench.harness, sign, Action::Click);
            pump(&mut bench);
            let messages = ifpdf_view_commands::MESSAGES;
            assert_eq!(drawer(&bench).as_deref(), Some(messages));
            let closed = json!({ "id": messages, "open": false });
            run(&mut bench, "window.drawer", closed);
        }

        // A box beside a thing at the view's middle.
        let surface = rect(&bench, bench.harness.get_widget(crate::view::SURFACE).id());
        let tag = {
            let view = bench.shell.session().view(bench.window).expect("a view");
            let area = view.area();
            let [x, y] = [area.width / 2.0, area.height / 2.0];
            let corners = [[-9.0, -9.0], [9.0, -9.0], [9.0, 9.0], [-9.0, 9.0]].map(|[dx, dy]| {
                let shown = view.page_point([x + dx, y + dy]).expect("on the page");
                let at = view.from_shown(shown).expect("in user space");
                [at.x, at.y]
            });
            ifpdf_view_commands::Tag {
                corners,
                page: view.page(),
                rows: Content::List(vec![Content::Label(plain("A thing"))]),
                color: [0, 0, 220],
                wrong: false,
                first: false,
                series: false,
            }
        };
        *tool.tags.lock().expect("the boxes") = Some(Arc::from([tag]));
        bench
            .harness
            .mouse_move(both.center() + Vec2::new(-40.0, 60.0));
        pump(&mut bench);
        let boxes = of_type(&bench, "TagBox");
        let [tagged] = boxes[..] else {
            panic!("the thing's box");
        };
        let page = both.center() + Vec2::new(0.0, 60.0);
        let side = Point::new(surface.x1 + 30.0, surface.center().y);
        let [triangle, wrench, tagged] = [triangle, wrench, tagged].map(|id| rect(&bench, id));
        let mut leaves = |to: Point| {
            tool.heard.lock().expect("the list").clear();
            bench.harness.mouse_move(to);
            pump(&mut bench);
            let heard = tool.heard.lock().expect("the list");
            (heard.iter())
                .filter(|kind| **kind == PointerKind::Leave)
                .count()
        };
        let went = [
            page,
            triangle.center(),
            wrench.center(),
            page,
            wrench.center(),
            side,
            page,
            tagged.center(),
        ]
        .map(&mut leaves);
        assert_eq!(went, [0, 0, 0, 0, 0, 1, 0, 1]);
    }

    /// of a series a box whose rows grow keeps its corner, a press begun on it before
    /// runs its command, and the hover of a mark stays; ordinary tags are built anew, and another
    /// language places the boxes anew.
    #[test]
    fn the_boxes_of_a_series_keep_their_places() {
        let tool = Listens::default();
        let file = File::new("series", &ifpdf_view_document::testing::repairs_pdf());
        let extension = Listening(tool.clone());
        let mut bench = bench_with(Arc::new(EngineRender), 1200, 750, &[&extension]);
        open(&mut bench, &file);
        run(&mut bench, "view.zoom.set", json!({ "scale": 4.0 }));
        let pick = json!({ "id": "test.listens" });
        run(&mut bench, TOOL_PICK.as_str(), pick);
        pump(&mut bench);
        let area = {
            let view = bench.shell.session().view(bench.window).expect("a view");
            [view.area().width, view.area().height]
        };
        let surface = rect(&bench, bench.harness.get_widget(crate::view::SURFACE).id());
        // A thing at `[x0, y0, x1, y1]` of the surface, its box's first line a command.
        let thing = |bench: &Bench, [x0, y0, x1, y1]: [f64; 4], more: usize, series| {
            let view = bench.shell.session().view(bench.window).expect("a view");
            let corners = [[x0, y0], [x0, y1], [x1, y1], [x1, y0]].map(|[x, y]| {
                let shown = view.page_point([x, y]).expect("on the page");
                let at = view.from_shown(shown).expect("in user space");
                [at.x, at.y]
            });
            let row = Content::Row {
                items: vec![Content::Label(plain("Zoom out"))],
                selected: false,
                dimmed: false,
                tooltip: None,
                run: Some(Invocation {
                    id: "view.zoom.set".to_string(),
                    settings: json!({ "scale": 2.0 }),
                }),
                context: None,
                tree: None,
                hover: None,
            };
            let mut rows = vec![row];
            rows.extend((0..more).map(|_| Content::Label(plain("More of it"))));
            ifpdf_view_commands::Tag {
                corners,
                page: view.page(),
                rows: Content::List(rows),
                color: [0, 0, 220],
                wrong: false,
                first: false,
                series,
            }
        };
        // Given to the tool, taken by one move of the pointer, by `at`: what it is over is told
        // by the boxes before, as when a piece arrives under a resting hand.
        let give = |bench: &mut Bench, tags: Vec<ifpdf_view_commands::Tag>, at: Point| {
            *tool.tags.lock().expect("the boxes") = Some(Arc::from(tags));
            bench.harness.mouse_move(at + Vec2::new(1.0, 0.0));
            pump(bench);
        };
        let boxes = |bench: &Bench| -> Vec<WidgetId> {
            let surface = bench.harness.get_widget(crate::view::SURFACE);
            (surface.children().iter())
                .filter(|child| child.short_type_name() == "TagBox")
                .map(|child| child.id())
                .collect()
        };
        let [x, y] = [area[0] / 2.0, area[1] / 3.0];
        let middle = [x - 9.0, y - 9.0, x + 9.0, y + 9.0];
        let aside = surface.origin() + Vec2::new(30.0, area[1] - 30.0);
        let tags = vec![thing(&bench, middle, 0, true)];
        give(&mut bench, tags, aside);
        let [first] = boxes(&bench)[..] else {
            panic!("the thing's box");
        };
        let was = rect(&bench, first);
        // On the box's first line, the button down while a piece arrives.
        let on = Point::new(was.center().x, was.y0 + 12.0);
        bench.harness.mouse_move(on);
        bench
            .harness
            .mouse_button_press(Some(PointerButton::Primary));
        let other = [x + 250.0, y - 9.0, x + 268.0, y + 9.0];
        let tags = vec![
            thing(&bench, other, 0, true),
            thing(&bench, middle, 2, true),
        ];
        give(&mut bench, tags, on);
        let now = boxes(&bench);
        assert!(now.contains(&first), "the same box: {now:?}");
        let grown = rect(&bench, first);
        assert_eq!(grown.origin(), was.origin(), "its corner stays");
        assert!(grown.height() > was.height(), "{grown:?}");
        bench
            .harness
            .mouse_button_release(Some(PointerButton::Primary));
        pump(&mut bench);
        let scale = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window).expect("a view");
            view.scale()
        };
        assert!((scale(&bench) - 2.0).abs() < 1e-9, "the click is not lost");

        // On a Mac a press with Control is a right click, which goes to the tool.
        let mac = cfg!(target_os = "macos");
        run(&mut bench, "view.zoom.set", json!({ "scale": 4.0 }));
        let tags = vec![thing(&bench, middle, 0, true)];
        give(&mut bench, tags, aside);
        let own = rect(&bench, boxes(&bench)[0]);
        tool.heard.lock().expect("the list").clear();
        let on = Point::new(own.center().x, own.y0 + 12.0);
        press_at(&mut bench, on, PointerButton::Primary, true);
        let heard = std::mem::take(&mut *tool.heard.lock().expect("the list"));
        assert_eq!(heard.contains(&PointerKind::Down), mac, "{heard:?}");
        let ran = (scale(&bench) - 2.0).abs() < 1e-9;
        assert_eq!(ran, !mac, "the box's command");

        // A button in a box: its rows stay while it is held, and it runs at its release.
        run(&mut bench, "view.zoom.set", json!({ "scale": 4.0 }));
        give(&mut bench, Vec::new(), aside);
        let buttoned = |bench: &Bench, more: usize| {
            let mut tag = thing(bench, middle, 0, true);
            let mut rows: Vec<_> = (0..=more)
                .map(|_| Content::Label(plain("More of it")))
                .collect();
            rows.push(Content::Button {
                label: plain("Zoom out"),
                run: Invocation {
                    id: "view.zoom.set".to_string(),
                    settings: json!({ "scale": 2.0 }),
                },
                enabled: true,
            });
            tag.rows = Content::List(rows);
            tag
        };
        let tags = vec![buttoned(&bench, 0)];
        give(&mut bench, tags, aside);
        let [held] = boxes(&bench)[..] else {
            panic!("the thing's box");
        };
        let was = rect(&bench, held);
        let on = Point::new(was.center().x, was.y1 - 14.0);
        bench.harness.mouse_move(on);
        bench
            .harness
            .mouse_button_press(Some(PointerButton::Primary));
        let tags = vec![buttoned(&bench, 2)];
        give(&mut bench, tags, on);
        assert_eq!(rect(&bench, held), was, "the old rows while it is held");
        bench
            .harness
            .mouse_button_release(Some(PointerButton::Primary));
        pump(&mut bench);
        assert!(
            (scale(&bench) - 2.0).abs() < 1e-9,
            "the button's click is not lost"
        );
        assert!(rect(&bench, held).height() > was.height(), "the new rows");

        // A box that stands above its thing, another thing under it, stays there when that one
        // goes and its rows grow, though one placed anew would stand under it.
        run(&mut bench, "view.zoom.set", json!({ "scale": 4.0 }));
        give(&mut bench, Vec::new(), aside);
        let under = [x - 9.0, y + 12.0, x + 9.0, y + 30.0];
        let tags = vec![
            thing(&bench, middle, 0, true),
            thing(&bench, under, 0, true),
        ];
        give(&mut bench, tags, aside);
        let [above, _] = boxes(&bench)[..] else {
            panic!("two boxes");
        };
        let was = rect(&bench, above);
        assert!(was.y1 < surface.y0 + middle[1], "{was:?} above its thing");
        let tags = vec![thing(&bench, middle, 2, true)];
        give(&mut bench, tags, aside);
        let grown = rect(&bench, above);
        assert_eq!((grown.x0, grown.y1), (was.x0, was.y1), "{grown:?}");
        assert!(grown.height() > was.height(), "{grown:?}");
        // Another language builds its words again and places it anew: where a box alone stands.
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        pump(&mut bench);
        let anew = rect(&bench, above);
        assert!(anew.y0 > surface.y0 + middle[3], "{anew:?} under its thing");
        give(&mut bench, Vec::new(), aside);
        let tags = vec![thing(&bench, middle, 2, true)];
        give(&mut bench, tags, aside);
        let [alone] = boxes(&bench)[..] else {
            panic!("the thing's box");
        };
        assert_eq!(rect(&bench, alone), anew);
        run(&mut bench, "app.language", json!({ "language": "en" }));

        // A thing that leaves its box no place, by its mark; one more, out of sight, before it.
        // The page fills the view, so that the thing is as large as asked.
        run(&mut bench, "view.zoom.set", json!({ "scale": 16.0 }));
        let whole = [30.0, 30.0, area[0] - 30.0, area[1] - 30.0];
        let mark = surface.origin() + Vec2::new(whole[2], whole[1]);
        let tags = vec![thing(&bench, whole, 0, true)];
        give(&mut bench, tags, mark);
        bench.harness.mouse_move(mark);
        pump(&mut bench);
        let hovered = |bench: &Bench| {
            let surface = bench.harness.get_widget(crate::view::SURFACE);
            surface.inner().hovered()
        };
        assert!(hovered(&bench).is_some(), "on the mark");
        let tags = vec![
            thing(&bench, [-300.0, -300.0, -280.0, -280.0], 0, true),
            thing(&bench, whole, 0, true),
        ];
        give(&mut bench, tags, mark);
        assert!(hovered(&bench).is_some(), "the hover stays");

        // Ordinary tags: the boxes built anew.
        let tags = vec![thing(&bench, middle, 0, false)];
        give(&mut bench, tags, aside);
        let [ordinary] = boxes(&bench)[..] else {
            panic!("the thing's box");
        };
        let tags = vec![thing(&bench, middle, 2, false)];
        give(&mut bench, tags, aside);
        assert!(!boxes(&bench).contains(&ordinary));
    }

    /// The window stub's picture on the file's own page: its size and raster are the engine's,
    /// so the engine's boxes stand on the picture.
    struct OwnPage;

    impl Render for OwnPage {
        fn plates(
            &self,
            d: &ifpdf_view_document::Document,
            r: &ifpdf_view_drawing::PlatesRequest,
        ) -> Result<Vec<ifpdf_view_drawing::Tile>, ifpdf_view_drawing::DrawError> {
            ifpdf_view_drawing::testing::plates(d.hash(), self.raster(d, r.page, r.ppi)?, r)
        }

        fn composite(
            &self,
            d: &ifpdf_view_document::Document,
            t: &ifpdf_view_drawing::Tile,
            s: &ifpdf_view_drawing::ShownInks,
        ) -> Result<ifpdf_view_drawing::Composite, ifpdf_view_drawing::DrawError> {
            Stub.composite(d, t, s)
        }

        fn swatch(
            &self,
            d: &ifpdf_view_document::Document,
            e: [u16; 4],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            Stub.swatch(d, e)
        }

        fn from_lab(
            &self,
            d: &ifpdf_view_document::Document,
            lab: [f32; 3],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            Stub.from_lab(d, lab)
        }

        fn to_lab(
            &self,
            d: &ifpdf_view_document::Document,
            rgb: [u8; 3],
        ) -> Result<[f32; 3], ifpdf_view_drawing::DrawError> {
            Stub.to_lab(d, rgb)
        }

        fn size(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
        ) -> Result<[f64; 2], ifpdf_view_drawing::DrawError> {
            EngineRender.size(d, page)
        }

        fn raster(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
            ppi: u32,
        ) -> Result<(u32, u32), ifpdf_view_drawing::DrawError> {
            EngineRender.raster(d, page, ppi)
        }
    }



    fn probe(bench: &Bench, p: [f64; 2]) -> Option<(u32, u32)> {
        let view = bench.shell.session().view(bench.window).expect("a view");
        let at = view.area_point(p)?;
        let area = view.area();
        if !(0.0..area.width).contains(&at[0]) || !(0.0..area.height).contains(&at[1]) {
            return None;
        }
        let [x0, y0] = view.origin();
        let place = bench
            .harness
            .get_widget(crate::view::SURFACE)
            .ctx()
            .to_window(masonry::kurbo::Point::ZERO);
        let x = (place.x + x0).round() + at[0] - x0;
        let y = (place.y + y0).round() + at[1] - y0;
        Some((x.floor() as u32, y.floor() as u32))
    }

    /// The trim's top left corner in page points and the view's logical pixels per point.
    fn trim_corner(bench: &Bench) -> ([f64; 2], f64) {
        let view = bench.shell.session().view(bench.window).expect("a view");
        let boxes = view
            .page_boxes()
            .and_then(|boxes| boxes.as_ref().ok())
            .expect("page 1's boxes");
        ([boxes.trim.rect.left, boxes.trim.rect.top], view.scale())
    }

    /// Pans so that the page point `p` stands at the area's center.
    fn bring(bench: &mut Bench, p: [f64; 2]) {
        let view = bench.shell.session().view(bench.window).expect("a view");
        let at = view.area_point(p).expect("a page");
        let area = view.area();
        let (dx, dy) = (area.width / 2.0 - at[0], area.height / 2.0 - at[1]);
        run(bench, "view.pan", json!({ "dx": dx, "dy": dy }));
    }

    fn blue(bench: &mut Bench, (x, y): (u32, u32)) -> u8 {
        bench.harness.render().get_pixel(x, y).0[2]
    }

    /// the sizes of the page boxes at their frames, in the whole window.
    mod sizes_at_frames {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use ifpdf_view_document::Document;
        use ifpdf_view_document::testing::boxed_pages_pdf;
        use ifpdf_view_drawing::{
            Composite, DrawError, PageBoxes, PlatesRequest, ShownBox, ShownInks, Tile,
        };

        use super::*;

        /// [`OwnPage`], counting the tiles asked for.
        struct Counting(Arc<AtomicUsize>);

        impl Render for Counting {
            fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
                self.0.fetch_add(1, Ordering::SeqCst);
                OwnPage.plates(d, r)
            }

            fn composite(
                &self,
                d: &Document,
                t: &Tile,
                s: &ShownInks,
            ) -> Result<Composite, DrawError> {
                OwnPage.composite(d, t, s)
            }

            fn swatch(&self, d: &Document, e: [u16; 4]) -> Result<[u8; 3], DrawError> {
                OwnPage.swatch(d, e)
            }

            fn from_lab(&self, d: &Document, lab: [f32; 3]) -> Result<[u8; 3], DrawError> {
                OwnPage.from_lab(d, lab)
            }

            fn to_lab(&self, d: &Document, rgb: [u8; 3]) -> Result<[f32; 3], DrawError> {
                OwnPage.to_lab(d, rgb)
            }

            fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
                OwnPage.size(d, page)
            }

            fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
                OwnPage.raster(d, page, ppi)
            }

            fn boxes(&self, d: &Document, page: usize) -> Result<PageBoxes, DrawError> {
                OwnPage.boxes(d, page)
            }
        }

        const THREE: &str = "/MediaBox [0 0 400 600] /BleedBox [20 20 380 580] \
             /TrimBox [30 30 370 570]";
        const FIVE: &str = "/MediaBox [0 0 400 600] /CropBox [10 10 390 590] \
             /BleedBox [20 20 380 580] /TrimBox [30 30 370 570] /ArtBox [50 50 350 550]";

        /// A window of `size` showing a page of `boxes`, its frames shown.
        fn framed(name: &str, boxes: &str, size: (u32, u32)) -> (Bench, File, Arc<AtomicUsize>) {
            let page = (boxes.to_string(), "<< >>".to_string(), Vec::new());
            let file = File::new(name, &boxed_pages_pdf(&[page]));
            let asked = Arc::new(AtomicUsize::new(0));
            let mut bench = bench(Arc::new(Counting(asked.clone())), size.0, size.1);
            open(&mut bench, &file);
            run(&mut bench, "view.boxes", json!({}));
            let _ = bench.harness.render();
            (bench, file, asked)
        }

        /// The surface's top left corner in the window.
        fn place(bench: &Bench) -> Point {
            let surface = bench.harness.get_widget(crate::view::SURFACE);
            surface.ctx().to_window(Point::ZERO)
        }

        /// The window's point on the left line of the box `pick` takes, `down` of its height.
        fn on_line(bench: &Bench, pick: fn(&PageBoxes) -> ShownBox, down: f64) -> Point {
            let view = bench.shell.session().view(bench.window).expect("a view");
            let boxes = view.page_boxes().and_then(|boxes| boxes.as_ref().ok());
            let rect = pick(boxes.expect("the boxes")).rect;
            let p = [rect.left, rect.top + down * rect.height()];
            let [x, y] = view.area_point(p).expect("a page");
            place(bench) + Vec2::new(x, y)
        }

        /// The labels painted once the pointer came to `at`: each plate in the window, its name
        /// and size.
        fn labels_at(bench: &mut Bench, at: Point) -> Vec<(Rect, String, String)> {
            bench.harness.mouse_move(at);
            pump(bench);
            let _ = bench.harness.render();
            let by = place(bench).to_vec2();
            let surface = bench.harness.get_widget(crate::view::SURFACE);
            (surface.inner().sizes_shown().into_iter())
                .map(|(plate, name, size)| (plate + by, name.to_string(), size.to_string()))
                .collect()
        }

        /// the labels say what the Pages drawer's rows say, in millimeters and, after
        /// two switches of the unit, in points.
        #[test]
        fn the_labels_read_as_the_drawers_rows() {
            let (mut bench, _file, _) = framed("sizes-rows", FIVE, (1200, 750));
            let drawer = json!({ "id": "view.pages", "open": true });
            run(&mut bench, WINDOW_DRAWER.as_str(), drawer);
            let read = |bench: &mut Bench| {
                let at = on_line(bench, |boxes| boxes.trim, 0.3);
                let shown = labels_at(bench, at);
                let rows = labels(bench, DRAWER);
                assert_eq!(shown.len(), 5, "{shown:?}");
                for (_, name, size) in &shown {
                    let row = format!("{name} · {size}");
                    assert!(rows.contains(&row), "{row} of {rows:?}");
                }
                shown[0].2.clone()
            };
            let millimeters = read(&mut bench);
            run(&mut bench, "view.units", json!({}));
            run(&mut bench, "view.units", json!({}));
            let points = read(&mut bench);
            assert_ne!(millimeters, points);
        }

        /// a press on the row is the page's, and the sizes come and go with no
        /// tile asked for.
        #[test]
        fn the_row_is_in_nobodys_way() {
            let (mut bench, _file, asked) = framed("sizes-way", FIVE, (1200, 750));
            let before = asked.load(Ordering::SeqCst);
            assert!(before > 0, "the page was drawn");
            let at = on_line(&bench, |boxes| boxes.trim, 0.3);
            let shown = labels_at(&mut bench, at);
            assert_eq!(shown.len(), 5);
            let away = at + Vec2::new(100.0, 0.0);
            assert_eq!(labels_at(&mut bench, away), [], "gone");
            assert_eq!(asked.load(Ordering::SeqCst), before, "no tile");

            // The page larger than the area, so that the hand can take it, its crop's left line 40
            // from the area's left: the media's stands 10 from there, and the crop's runs through
            // the first label.
            run(&mut bench, "view.zoom.set", json!({ "scale": 3.0 }));
            let view = bench.shell.session().view(bench.window).expect("a view");
            let boxes = view.page_boxes().and_then(|boxes| boxes.as_ref().ok());
            let crop = boxes.expect("the boxes").crop.rect;
            let middle = [crop.left, crop.top + 0.5 * crop.height()];
            let [x, y] = view.area_point(middle).expect("a page");
            let dy = view.area().height / 2.0 - y;
            run(&mut bench, "view.pan", json!({ "dx": 40.0 - x, "dy": dy }));
            let _ = bench.harness.render();
            let at = on_line(&bench, |boxes| boxes.crop, 0.5);
            let first = labels_at(&mut bench, at)[0].0;
            let line = on_line(&bench, |boxes| boxes.crop, 0.5);
            let on_row = Point::new(line.x, first.center().y);
            assert!(first.contains(on_row), "{on_row:?} on {first:?}");
            assert_eq!(labels_at(&mut bench, on_row).len(), 5);
            let origin = |bench: &Bench| {
                let view = bench.shell.session().view(bench.window).expect("a view");
                view.origin()
            };
            let [x, y] = origin(&bench);
            bench
                .harness
                .mouse_button_press(Some(PointerButton::Primary));
            pump(&mut bench);
            bench.harness.mouse_move(on_row + Vec2::new(30.0, -20.0));
            pump(&mut bench);
            bench
                .harness
                .mouse_button_release(Some(PointerButton::Primary));
            pump(&mut bench);
            assert_eq!(
                origin(&bench),
                [x + 30.0, y - 20.0],
                "the hand took the page"
            );
        }

        /// The row's pictures: three boxes; all five, Crop's black and Art's green among them; two
        /// lines in a narrow window; Russian.
        #[test]
        fn pictures_of_the_row() {
            let shown = |bench: &mut Bench| {
                let at = on_line(bench, |boxes| boxes.trim, 0.3);
                let plates = labels_at(bench, at);
                let mut lines: Vec<_> = plates.iter().map(|(plate, ..)| plate.y0).collect();
                lines.dedup();
                (plates.len(), lines.len())
            };
            let (mut bench, _file, _) = framed("sizes-three", THREE, (1200, 750));
            assert_eq!(shown(&mut bench), (3, 1));
            assert_render_snapshot!(bench.harness, "sizes_1_three");

            let (mut bench, _file, _) = framed("sizes-five", FIVE, (2200, 750));
            assert_eq!(shown(&mut bench), (5, 1));
            assert_render_snapshot!(bench.harness, "sizes_2_five");
            run(&mut bench, "app.language", json!({ "language": "ru" }));
            assert_eq!(shown(&mut bench), (5, 1));
            assert_render_snapshot!(bench.harness, "sizes_4_russian");

            let (mut bench, _file, _) = framed("sizes-narrow", FIVE, (600, 750));
            let (count, lines) = shown(&mut bench);
            assert!(count == 5 && lines > 1, "{count} labels on {lines} lines");
            assert_render_snapshot!(bench.harness, "sizes_3_narrow");
        }
    }

    /// the boxes over the page at 200 %, by the probe 2 logical
    /// pixels along the trim's top edge from its corner: the stub picture's blue (page 1: 40)
    /// while hidden, at least 60 over it while shown, upright and turned; a pixel 4 inside the
    /// trim unchanged.
    #[test]
    fn boxes_over_the_page() {
        let file = File::new("boxes", &ifpdf_view_document::testing::info_pdf());
        let mut bench = bench(Arc::new(OwnPage), 1200, 750);
        open(&mut bench, &file);
        run(&mut bench, "view.zoom.set", json!({ "scale": 2.0 }));
        let (corner, _) = trim_corner(&bench);
        bring(&mut bench, corner);
        let (corner, scale) = trim_corner(&bench);
        let along = [corner[0] + 2.0 / scale, corner[1]];
        let inside = [corner[0] + 4.0 / scale, corner[1] + 4.0 / scale];
        let at = probe(&bench, along).expect("the probe is in the area");
        let deep = probe(&bench, inside).expect("inside the area");
        let page_blue = 40;
        assert_eq!(blue(&mut bench, at), page_blue, "hidden");
        let hidden_deep = bench.harness.render().get_pixel(deep.0, deep.1).0;
        run(&mut bench, "view.boxes", json!({}));
        assert_render_snapshot!(bench.harness, "info_4_boxes");
        assert!(blue(&mut bench, at) >= page_blue + 60, "shown");
        assert_eq!(
            bench.harness.render().get_pixel(deep.0, deep.1).0,
            hidden_deep
        );
        run(&mut bench, "view.boxes", json!({}));
        assert_eq!(blue(&mut bench, at), page_blue, "hidden again");

        run(&mut bench, "view.boxes", json!({}));
        run(&mut bench, "view.turn.clockwise", json!({}));
        let (corner, scale) = trim_corner(&bench);
        let along = [corner[0] + 2.0 / scale, corner[1]];
        if probe(&bench, along).is_none() {
            bring(&mut bench, along);
        }
        let at = probe(&bench, along).expect("the probe is in the area");
        assert!(blue(&mut bench, at) >= page_blue + 60, "shown, turned");
    }

    /// `test.record`: a tool that keeps the page point of every pointer event it gets.
    struct Recorder(Arc<std::sync::Mutex<Vec<Option<ifpdf_view_commands::PagePoint>>>>);

    impl Tool for Recorder {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                id: "test.record",
                chord: None,
                icon: Icon("M5 5H19V19H5Z"),
                toolbar: None,
                shape: ifpdf_view_commands::PointerShape::default(),
            }
        }

        fn pointer(&mut self, _: &mut ToolContext<'_>, e: &PointerEvent) -> Reply {
            self.0.lock().expect("the record").push(e.page);
            Reply::Ignored
        }
    }

    struct Recording(Arc<std::sync::Mutex<Vec<Option<ifpdf_view_commands::PagePoint>>>>);

    impl Extension for Recording {
        fn name(&self) -> &'static str {
            "recording"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            let seen = self.0.clone();
            r.tool(Box::new(move || Box::new(Recorder(seen.clone()))))?;
            r.texts(Language::ENGLISH, "tool-test-record = Record\n")
        }
    }






    #[test]
    fn pointer_events_carry_the_page_point() {
        let file = File::new(
            "user-point",
            &ifpdf_view_document::testing::crop_rotated_pdf(),
        );
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recording = Recording(seen.clone());
        let mut bench = bench_with(Arc::new(OwnPage), 1200, 750, &[&recording]);
        open(&mut bench, &file);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "test.record" }),
        );
        let send = |bench: &mut Bench, at: [f64; 2]| {
            let event = PointerEvent {
                kind: ifpdf_view_commands::PointerKind::Move,
                button: None,
                mods: Mods::default(),
                surface: ifpdf_view_commands::SurfacePoint { x: at[0], y: at[1] },
                page: None,
            };
            bench.shell.input(bench.window, Input::Pointer(event));
            let session = bench
                .shell
                .session()
                .view(bench.window)
                .expect("a view")
                .pointer();
            let tool = *seen
                .lock()
                .expect("the record")
                .last()
                .expect("the tool got it");
            assert_eq!(session, tool, "the session and the tool");
            tool
        };
        for step in ["upright", "view.turn.clockwise", "view.mirror"] {
            if step != "upright" {
                run(&mut bench, step, json!({}));
            }
            let view = bench.shell.session().view(bench.window).expect("a view");
            let device = view
                .page_boxes()
                .and_then(|boxes| boxes.as_ref().ok())
                .expect("the page's boxes")
                .device;
            let [a, b, c, d, e, f] = device;
            let points = [[150.0, 100.0], [25.0, 35.0], [270.0, 170.0], [40.0, 160.0]];
            let ats: Vec<[f64; 2]> = points
                .iter()
                .map(|[x, y]| {
                    let shown = [a * x + c * y + e, b * x + d * y + f];
                    view.area_point(shown).expect("a page")
                })
                .collect();
            let [_, h] = view.page_size().expect("a page");
            let off = view.area_point([-2.0, h / 2.0]).expect("a page");
            for (p, at) in points.iter().zip(ats) {
                let got =
                    send(&mut bench, at).unwrap_or_else(|| panic!("{step}: {p:?} off the page"));
                assert_eq!(got.page, 1, "{step}");
                assert!(
                    (got.x - p[0]).abs() <= 1e-6 && (got.y - p[1]).abs() <= 1e-6,
                    "{step}: {p:?} reads as ({}, {})",
                    got.x,
                    got.y
                );
            }
            assert_eq!(send(&mut bench, off), None, "{step}: off the shown box");
        }
    }





    #[test]
    fn escape_clears_the_mark_before_stopping() {
        let file = File::new("escape", &ifpdf_view_document::testing::crop_rotated_pdf());
        let mut bench = bench(Arc::new(OwnPage), 1200, 750);
        open(&mut bench, &file);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.meter" }),
        );
        run(
            &mut bench,
            "meter.area",
            json!({ "page": 1, "left": 50, "bottom": 60, "right": 150, "top": 120 }),
        );
        let held = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window).expect("a view");
            (view.meter().mark.is_some(), view.meter().carried.is_some())
        };
        let at = lent::surface_of(&bench, [100.0, 100.0]);
        mouse(&mut bench, PointerKind::Move, false, at, false);
        mouse(&mut bench, PointerKind::Down, true, at, false);
        assert_eq!(held(&bench), (true, true), "a press carries a point");
        let escape = |bench: &mut Bench| {
            let event = ifpdf_view_commands::KeyEvent {
                key: Key::Escape,
                mods: Mods::NONE,
                text: String::new(),
            };
            let chord = Chord::new(Mods::NONE, Key::Escape);
            assert!(
                bench.shell.key(bench.window, chord, &event),
                "Escape is taken"
            );
            let view = bench.shell.session().view(bench.window).expect("a view");
            view.state().clone()
        };
        for left in [(true, false), (false, false)] {
            let state = escape(&mut bench);
            assert_eq!(held(&bench), left, "the carried point, then the area");
            assert_ne!(
                state,
                ifpdf_view_commands::DrawState::Stopped,
                "drawing goes on"
            );
        }
        assert_eq!(
            escape(&mut bench),
            ifpdf_view_commands::DrawState::Stopped,
            "nothing held: stopped"
        );
    }


    fn percent_of(sum: u64, n: u64) -> String {
        let tenths = (2000 * sum + 255 * n) / (510 * n);
        format!("{}.{}", tenths / 10, tenths % 10)
    }

    /// An event of the pointer at `at` of the surface (logical pixels) as the system sends it:
    /// `held`, the left button is down; then the driver's round.
    fn mouse(bench: &mut Bench, kind: PointerKind, held: bool, at: [f64; 2], shift: bool) {
        let surface = bench.harness.get_widget(crate::view::SURFACE).id();
        let at = rect(bench, surface).origin() + (at[0], at[1]);
        let mut state = PointerState {
            position: PhysicalPosition::new(at.x, at.y),
            scale_factor: 1.0,
            count: 1,
            ..PointerState::default()
        };
        if shift {
            state.modifiers = Modifiers::SHIFT;
        }
        if held {
            state.buttons.insert(PointerButton::Primary);
        }
        let button = |state| PointerButtonEvent {
            pointer: PRIMARY_MOUSE,
            button: Some(PointerButton::Primary),
            state,
        };
        bench.harness.process_pointer_event(match kind {
            PointerKind::Down => Pointer::Down(button(state)),
            PointerKind::Up => Pointer::Up(button(state)),
            _ => Pointer::Move(PointerUpdate {
                pointer: PRIMARY_MOUSE,
                current: state,
                coalesced: Vec::new(),
                predicted: Vec::new(),
            }),
        });
        pump(bench);
    }

    /// the Ink Meter as the user works with it, on the stub: a click, a
    /// Shift-click and a Shift-drag released over a third place; the box shows the stub's plates
    /// (`testing::value`): the view's ppi under a held button, 300 after the release. A moving
    /// point keeps the box's widgets; a mere move changes nothing.
    ///
    ///
    #[test]
    fn the_ink_meter_in_the_frame() {
        use ifpdf_view_drawing::testing::{page_inks, value};
        fn cells(bench: &Bench) -> Vec<WidgetId> {
            fn walk(widget: masonry::core::WidgetRef<'_, dyn Widget>, out: &mut Vec<WidgetId>) {
                if widget.downcast::<super::Cells>().is_some() {
                    out.push(widget.id());
                }
                for child in widget.children() {
                    walk(child, out);
                }
            }
            let mut out = Vec::new();
            let id = bench.harness.get_widget(crate::view::SURFACE).id();
            walk(bench.harness.get_widget_with_id(id), &mut out);
            out
        }
        let (mut bench, _file) = inks_bench(1200, 750);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.meter" }),
        );
        let view = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window);
            view.expect("a view").clone()
        };
        let ppi = view(&bench).ppi();
        // A shown point on the surface, and each ink's value of the pixel under it at a ppi.
        let on = |bench: &Bench, at: [f64; 2]| view(bench).area_point(at).expect("a page");
        let read = |ppi: u32, at: [f64; 2]| {
            let [x, y] = at.map(|s| (s * f64::from(ppi) / 72.0) as u32);
            let values = (0..page_inks(1).len()).map(|ink| u64::from(value(1, ink, x, y)));
            values.collect::<Vec<u64>>()
        };
        // The box: the numbers, a row for each ink with a column for each point, the total.
        let check = |bench: &Bench, points: &[Vec<u64>]| {
            let mut rows = vec![String::new()];
            rows.extend((1..=points.len()).map(|n| n.to_string()));
            for (ink, (name, _)) in page_inks(1).into_iter().enumerate() {
                rows.push(name.to_string());
                rows.extend(points.iter().map(|point| percent_of(point[ink], 1)));
            }
            rows.push("Total, %".to_string());
            rows.extend(points.iter().map(|point| percent_of(point.iter().sum(), 1)));
            assert_eq!(labels(bench, crate::view::SURFACE), rows, "the box");
        };
        let whole = |bench: &Bench, text: &str| {
            let shown = rect(bench, label_id(bench, crate::view::SURFACE, text)).width();
            let whole = whole_width(text);
            assert!(shown >= whole, "{text}: {shown} of {whole}");
        };

        // Off the edges of the pixels at 300 ppi.
        let points = [[60.1, 60.1], [200.1, 90.1], [100.1, 150.1]];
        for (n, at) in points.iter().take(2).enumerate() {
            let at = on(&bench, *at);
            mouse(&mut bench, PointerKind::Move, false, at, n == 1);
            mouse(&mut bench, PointerKind::Down, true, at, n == 1);
            mouse(&mut bench, PointerKind::Up, false, at, n == 1);
        }
        let mut held: Vec<Vec<u64>> = points.iter().take(2).map(|at| read(300, *at)).collect();
        check(&bench, &held);

        // Two places of the drag inside Black's square (16..40 of the view's raster each way).
        let inside = [18.5, 33.5].map(|pixel| [pixel * 72.0 / f64::from(ppi); 2]);
        // It starts under the box: the press is the page's, and so is the pointer's look.
        let look = bench.harness.cursor_icon();
        assert_ne!(look, masonry::core::CursorIcon::Default);
        let start = on(&bench, [230.0, 130.0]);
        let popup = bench.shell.shown(bench.window).popup.expect("a box");
        let [_, _, right, bottom] = popup.target;
        assert!(start[0] > right && start[0] < right + popup.width && start[1] > bottom);
        mouse(&mut bench, PointerKind::Move, false, start, true);
        assert_eq!(bench.harness.cursor_icon(), look, "over the box");
        mouse(&mut bench, PointerKind::Down, true, start, true);
        let mut kept = Vec::new();
        for at in inside {
            let place = on(&bench, at);
            mouse(&mut bench, PointerKind::Move, true, place, true);
            let live = read(ppi, at);
            assert_eq!(live[3], 255, "Black's square");
            check(&bench, &[held.clone(), vec![live]].concat());
            kept.push(cells(&bench));
            // The box's values cover none of the points.
            let surface = bench.harness.get_widget(crate::view::SURFACE).id();
            let origin = rect(&bench, surface).origin().to_vec2();
            let clear = bench.shell.shown(bench.window).popup.expect("a box").clear;
            assert_eq!(clear.len(), 3, "the held points and the carried one");
            for [l, t, r, b] in clear {
                let point = Rect::new(l, t, r, b) + origin;
                for id in cells(&bench) {
                    let covers = rect(&bench, id).intersect(point).area() > 0.0;
                    assert!(!covers, "the box covers a point");
                }
            }
        }
        assert_eq!(kept[0].len(), 1 + page_inks(1).len() + 1, "the box's rows");
        assert_eq!(kept[0], kept[1], "the box keeps its widgets");
        let end = on(&bench, points[2]);
        mouse(&mut bench, PointerKind::Move, true, end, true);
        mouse(&mut bench, PointerKind::Up, false, end, true);
        held.push(read(300, points[2]));
        check(&bench, &held);
        whole(&bench, "PANTONE 485 C");
        assert_render_snapshot!(bench.harness, "meter_2_points");

        // A move with no button: the same frame, marks and box.
        let shown = |bench: &Bench| {
            let shown = bench.shell.shown(bench.window);
            (data(bench), shown.overlay, shown.popup)
        };
        let before = shown(&bench);
        let place = on(&bench, inside[0]);
        mouse(&mut bench, PointerKind::Move, false, place, false);
        assert!(before.2.is_some() && shown(&bench) == before, "a mere move");

        // Area, by the bar's switch. The square: raster pixels 16..40 × 48..72 at any ppi; the
        // area 2 points around it.
        let area = bound(
            &bench,
            Part::Options,
            "meter.mode",
            json!({ "mode": "area" }),
        );
        click(&mut bench, area);
        let at300 = |px: f64| px * 72.0 / 300.0;
        let [l, t, r, b] = [
            at300(16.0) - 2.0,
            at300(48.0) - 2.0,
            at300(40.0) + 2.0,
            at300(72.0) + 2.0,
        ];
        let (from, to) = (on(&bench, [l, t]), on(&bench, [r, b]));
        mouse(&mut bench, PointerKind::Move, false, from, false);
        mouse(&mut bench, PointerKind::Down, true, from, false);
        mouse(&mut bench, PointerKind::Move, true, to, false);
        mouse(&mut bench, PointerKind::Up, false, to, false);
        let centers = |from: f64, to: f64| {
            (0..2000u32).filter(move |&i| {
                let c = at300(f64::from(i) + 0.5);
                c >= from && c < to
            })
        };
        let n = (centers(l, r).count() * centers(t, b).count()) as u64;
        let sum: u64 = centers(l, r)
            .flat_map(|x| centers(t, b).map(move |y| u64::from(value(1, 4, x, y))))
            .sum();
        let mean = format!("{} %", percent_of(sum, n));
        let shown = labels(&bench, crate::view::SURFACE);
        assert!(shown.contains(&mean), "the box holds {mean}: {shown:?}");
        assert_render_snapshot!(bench.harness, "meter_1_area");



        let ink = "PANTONE 485 C";
        let totals = [
            (
                "en",
                [
                    ink,
                    "Ink area",
                    "Total ink coverage, average",
                    "Total ink coverage, max",
                ],
            ),
            (
                "ru",
                [
                    ink,
                    "Площадь запечатки",
                    "Сумма красок, средняя",
                    "Сумма красок, максимум",
                ],
            ),
        ];
        for (language, names) in totals {
            run(&mut bench, "app.language", json!({ "language": language }));
            // The box's labels are made when it opens.
            run(&mut bench, "meter.clear", json!({}));
            mouse(&mut bench, PointerKind::Down, true, from, false);
            mouse(&mut bench, PointerKind::Move, true, to, false);
            mouse(&mut bench, PointerKind::Up, false, to, false);
            for name in names {
                whole(&bench, name);
            }
        }
    }

    /// The width a label of `text` takes where nothing cuts it.
    fn whole_width(text: &str) -> f64 {
        use masonry::core::NewWidget;
        use masonry::widgets::Flex;

        let label = NewWidget::new(Elided::new(text));
        let id = label.id();
        let row = NewWidget::new(Flex::row().with_fixed(label));
        let harness = TestHarness::create(default_property_set(), row);
        let label = harness.get_widget_with_id(id);
        label.ctx().border_box().width()
    }

    /// The widget of the section that sets the quality control tool `id` `on`: its icon.
    fn tool_icon(bench: &Bench, id: &str, on: bool) -> WidgetId {
        let settings = json!({ "id": id, "on": on });
        bound(bench, Part::Sections, CHECK_PICK.as_str(), settings)
    }

    /// The Quality Control section as the frame shows it, if it shows.
    fn quality(bench: &Bench) -> Option<Content> {
        let mut sections = data(bench).sections.into_iter();
        sections.find(|s| s.id == QUALITY).map(|s| s.content)
    }

    /// The text and the place of the box of a widget's tooltip, if it shows: in the one subwindow
    /// over the main one.
    pub(crate) fn tooltip(bench: &mut Bench, widget: WidgetId) -> Option<(String, Rect)> {
        type Found<'a> = masonry::core::WidgetRef<'a, dyn Widget>;
        fn text(widget: Found<'_>) -> Option<String> {
            label_text(&widget).or_else(|| widget.children().into_iter().find_map(text))
        }
        fn boxed(widget: Found<'_>) -> Option<(WidgetId, String)> {
            if widget.short_type_name() == "SizedBox" {
                return Some((widget.id(), text(widget)?));
            }
            widget.children().into_iter().find_map(boxed)
        }
        use masonry::subwindows::Tooltip;
        let shown = |widget: WidgetMut<'_, dyn Widget>| {
            widget.ctx.get_attached_subwindow::<Tooltip>().is_some()
        };
        if !bench.harness.edit_widget_with_id(widget, shown) {
            return None;
        }
        let (id, text) = boxed(bench.harness.render_root().get_subwindow_root(1))?;
        Some((text, rect(bench, id)))
    }

    /// The pointer brought onto a widget and left there until its tooltip is due.
    pub(crate) fn rest_on(bench: &mut Bench, widget: WidgetId) {
        let center = rect(bench, widget).center();
        rest_at(bench, widget, center);
    }

    /// [`rest_on`] a point of the widget.
    fn rest_at(bench: &mut Bench, widget: WidgetId, at: Point) {
        // The toolkit counts the rest from a move inside the widget, not from the one onto it.
        for left in [4.0, 0.0] {
            bench.harness.mouse_move(at - Vec2::new(left, 0.0));
        }
        assert_eq!(tooltip(bench, widget), None, "before the pointer rests");
        (bench.harness).advance_time(std::time::Duration::from_millis(600));
    }

    /// The whole rows of 24 from the first ink's to the status line.
    fn ink_rows(bench: &Bench) -> f64 {
        let view = bench.shell.session().view(bench.window).expect("a view");
        let first = view.inks().list()[0].name.clone();
        let top = rect(bench, row_of(bench, &first)).y0;
        let status = rect(bench, bench.harness.get_widget(STATUS_LINE).id()).y0;
        ((status - top) / crate::widgets::ink_row::ROW).floor()
    }





    fn fits_the_section(bench: &mut Bench, colors: &str) {
        fits_the_panel(bench);
        let opens = json!({ "id": colors, "settings": {} });
        let swatch = rect(bench, bound(bench, Part::Sections, MARK_PICKER, opens));
        let lines = amounts(bench);
        let left = rect(bench, lines[0]).x0;
        let fading = rect(bench, *lines.last().expect("a number field"));
        assert!(
            (swatch.x0 - left).abs() <= 1.0,
            "{swatch:?} at the line's left, {left}"
        );
        let beside = fading.x0 >= swatch.x1 && fading.y0 < swatch.y1 && fading.y1 > swatch.y0;
        let under = (fading.y0 - swatch.y1 - 4.0).abs() <= 1.0 && (fading.x0 - left).abs() <= 1.0;
        assert!(
            beside || under,
            "Fading {fading:?} beside or under {swatch:?}"
        );
    }

    /// At the side panel's least width no widget of the Quality Control section is outside it, or
    /// over the next section.
    fn fits_the_panel(bench: &mut Bench) {
        let place = json!({ "place": "side", "width": 200.0 });
        run(bench, WINDOW_WIDTH.as_str(), place);
        inside_the_panel(bench);
    }

    /// The Quality Control section's widget and the top of the next section.
    fn quality_section(bench: &Bench) -> (WidgetId, f64) {
        let at = data(bench).sections.iter().position(|s| s.id == QUALITY);
        let side = bench.harness.get_widget(SIDE);
        let at = at.expect("the section shows");
        let section = side.children()[at].id();
        let next = side.children().get(at + 1).map(|next| next.id());
        let next = rect(bench, next.expect("a section under it"));
        (section, next.y0)
    }

    /// No widget of the Quality Control section is outside the side panel as wide as it is, or over
    /// the next section.
    fn inside_the_panel(bench: &Bench) {
        fn walk(widget: masonry::core::WidgetRef<'_, dyn Widget>, out: &mut Vec<WidgetId>) {
            for child in widget.children() {
                out.push(child.id());
                walk(child, out);
            }
        }
        let (section, next) = quality_section(bench);
        let mut widgets = Vec::new();
        walk(bench.harness.get_widget_with_id(section), &mut widgets);
        let panel = bench.state.side_rect.get();
        for widget in widgets {
            let name = bench.harness.get_widget_with_id(widget).short_type_name();
            let at = rect(bench, widget);
            let inside = at.x0 >= panel.x0 && at.x1 <= panel.x1;
            assert!(inside, "{name} at {at:?}: outside {panel:?}");
            let above = at.y1 <= next;
            assert!(
                above,
                "{name} at {at:?}: over the next section, from {next}"
            );
        }
    }

    /// the Quality Control section. None
    /// on: the icons and the repeat's line alone, ten rows of inks under them; the icon names
    /// itself under a resting pointer; a click turns Total ink coverage on: the page dimmed, the
    /// three squares red, two lines under the palette (the limit; the marks' color and Fading), the
    /// status part; a click on the marks' swatch and one on the ready blue in its picker
    /// turn the marks blue; at the panel's least width nothing is
    /// outside it. The section closed, the tool stays on; another file opened: the part is there
    /// from the poll that opens it, before any picture of it. A second click turns it off.
    #[test]
    fn the_quality_section() {
        let (mut bench, _file) = inks_bench(1200, 750);
        let check = |bench: &Bench| {
            bench
                .shell
                .session()
                .check(bench.window)
                .map(|c| c.spec().id)
        };
        assert_render_snapshot!(bench.harness, "quality_1_none");
        let none = quality(&bench);
        assert!(none.is_some(), "the section shows");
        assert!(ink_rows(&bench) >= 10.0, "{} rows", ink_rows(&bench));

        let icon = tool_icon(&bench, COVERAGE, true);
        rest_on(&mut bench, icon);
        let named = tooltip(&mut bench, icon).map(|(text, _)| text);
        assert_eq!(named.as_deref(), Some("Total ink coverage"));

        click(&mut bench, icon);
        bench.harness.mouse_move(DOCUMENT);
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "quality_2_coverage");
        let part = "Total ink coverage over 300 %";
        let status = data(&bench).status;
        assert!(status.contains(part), "status: {status}");

        // The marks' own color: the swatch, then the ready blue in its picker,
        // and the places over the limit take it.
        pick_blue(&mut bench, "coverage.color");
        bench.harness.mouse_move(DOCUMENT);
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "quality_3_coverage_blue");
        // Its Fading line runs its own command: not Highlight Break's.
        bound(
            &bench,
            Part::Sections,
            "coverage.fading",
            json!({ "percent": 50 }),
        );

        // Simulate Seamless Print, an icon that goes together with any check and
        // runs nothing of theirs.
        let repeats = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window);
            view.is_some_and(ifpdf_view_commands::View::repeats)
        };
        let seamless = |bench: &Bench, on: bool| {
            bound(bench, Part::Sections, "repeat.on", json!({ "on": !on }))
        };
        let icon = seamless(&bench, false);
        rest_on(&mut bench, icon);
        let note = "A gap narrower than one or two screen pixels shows only when you zoom in on \
                    the seam.";
        let named = tooltip(&mut bench, icon).map(|(text, _)| text);
        let tip = format!("Simulate Seamless Print\n{note}");
        assert_eq!(named, Some(tip));
        let described = {
            use masonry::accesskit::{NodeId, TreeId};
            let tree = bench.harness.access_tree();
            let node = (tree.state()).node_by_tree_local_id(NodeId::from(icon), TreeId::ROOT);
            let node = node.expect("an accessibility node");
            (node.label(), node.description())
        };
        let description = format!("Simulate. {note}");
        let name = Some("Simulate Seamless Print".to_string());
        assert_eq!(described, (name, Some(description)));
        click(&mut bench, icon);
        assert_eq!((check(&bench), repeats(&bench)), (Some(COVERAGE), true));
        let other = tool_icon(&bench, BREAK, true);
        click(&mut bench, other);
        assert_eq!((check(&bench), repeats(&bench)), (Some(BREAK), true));
        let icon = seamless(&bench, true);
        // A callout of the help points at the switch by its command.
        let root = bench.harness.render_root();
        let pointed = super::spot_rect(root, &bench.state, super::Spot::Check("repeat.on"));
        assert_eq!(pointed, Some(rect(&bench, icon)));
        click(&mut bench, icon);
        assert_eq!((check(&bench), repeats(&bench)), (Some(BREAK), false));
        let first = tool_icon(&bench, COVERAGE, true);
        click(&mut bench, first);
        assert_eq!(check(&bench), Some(COVERAGE));

        for language in ["ru", "en"] {
            run(&mut bench, "app.language", json!({ "language": language }));
            fits_the_section(&mut bench, "coverage.color");
            // The repeat's lines too, the sizes of the boxes in its list.
            run(&mut bench, "repeat.on", json!({ "on": true }));
            fits_the_panel(&mut bench);


            run(&mut bench, "repeat.trim", json!({ "on": true }));
            run(&mut bench, "repeat.overhang", json!({ "on": true }));
            fits_the_panel(&mut bench);
            run(&mut bench, "repeat.trim", json!({ "on": false }));
            run(&mut bench, "repeat.overhang", json!({ "on": false }));
            run(&mut bench, "repeat.on", json!({ "on": false }));
        }

        let open = |open: bool| json!({ "id": QUALITY, "open": open });
        run(&mut bench, WINDOW_SECTION.as_str(), open(false));
        assert_eq!(quality(&bench), None, "the section is closed");
        assert_eq!(check(&bench), Some(COVERAGE), "the tool stays on");

        let next = File::new("over-next", &three_pages());
        let path = next.path().to_str().expect("a Unicode path");
        (bench.shell).run(bench.window, Invocation::open_path(path));
        let opening = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window);
            view.expect("a view").opening()
        };
        // A quick opening may end within `run` already; `shown` below, none, tells the new file.
        let mut start = crate::hang_tests::start();
        while opening(&bench) {
            let began = std::time::Instant::now();
            bench.shell.poll();
            if !opening(&bench) {
                break;
            }
            start.check("the opening ends");
            let stalled = start.stalled(&mut bench.shell, began, false);
            assert!(
                !stalled,
                "the opening ends: nothing runs and no wake is armed"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let view = bench.shell.session().view(bench.window).expect("a view");
        assert!(view.document().is_some() && view.shown().is_none());
        // Over a picture not drawn yet the tool says it is not checked, as Highlight Break does;
        // its part once the picture is drawn.
        let status = data(&bench).status;
        let wait = "Total ink coverage: not checked yet";
        assert!(status.contains(wait), "status: {status}");

        pump(&mut bench);
        let status = data(&bench).status;
        assert!(status.contains(part), "status: {status}");
        run(&mut bench, WINDOW_SECTION.as_str(), open(true));
        let icon = tool_icon(&bench, COVERAGE, false);
        click(&mut bench, icon);
        assert_eq!(check(&bench), None, "a second click turns it off");
        assert_eq!(quality(&bench), none);
    }

    /// a button's name in its tooltip, 6 clear of every button of its group and 8 inside
    /// the window: the first, a middle and the last icon of the palette at the panel's default
    /// and least width, and a middle and the last eye of the inks; the toolbar's first and last
    /// button, Zoom In, with its hot key, and the units; the strip's first; a fold of the layers' tree. The fold
    /// and the "×" of every section cover no button of the panel.
    #[test]
    fn a_tooltip_covers_no_button() {
        let (mut bench, _file) = inks_bench(1200, 750);
        let shows = |bench: &mut Bench, group: &[(WidgetId, String)], index: usize| {
            let (button, name) = &group[index];
            rest_on(bench, *button);
            let (text, at) = tooltip(bench, *button).expect("the name shows");
            assert_eq!(text, *name);
            let window = Rect::new(8.0, 8.0, 1192.0, 742.0);
            assert!(window.contains_rect(at), "{name} at {at:?}: in the window");
            for (other, _) in group {
                let other = rect(bench, *other).inset(6.0);
                assert!(
                    at.intersect(other).is_zero_area(),
                    "{name} at {at:?}: over {other:?}"
                );
            }
        };
        // The eyes of the rows, named by the `key` of what they hide.
        let eyes = |bench: &Bench, id: &str, key: &str| -> Vec<(WidgetId, String)> {
            (bench.state.bound.iter())
                .filter_map(|(_, widget, bound)| match bound {
                    Bound::Run(run) if run.id == id => {
                        let name = run.settings[key].as_str()?;
                        Some((*widget, format!("Hide {name}")))
                    }
                    _ => None,
                })
                .collect()
        };

        for width in [280.0, 200.0] {
            let place = json!({ "place": "side", "width": width });
            run(&mut bench, WINDOW_WIDTH.as_str(), place);
            let eyes = eyes(&bench, "ink.visible", "ink");
            for index in [eyes.len() / 2, eyes.len() - 1] {
                shows(&mut bench, &eyes, index);
            }
            let Some(Content::List(items)) = quality(&bench) else {
                panic!("the section's lines");
            };
            let Some(Content::Palette(groups)) = items.first() else {
                panic!("the icons: {items:?}");
            };
            let icons: Vec<_> = (groups.iter().flat_map(|group| &group.items))
                .map(|tool| {
                    let (id, settings) = (&tool.run.id, tool.run.settings.clone());
                    let text = |text| crate::content::text(bench.shell.texts(), text);
                    let mut name = text(&tool.label);
                    // Simulate Seamless Print's note under its name.
                    if let Some(note) = &tool.note {
                        name = format!("{name}\n{}", text(note));
                    }
                    (bound(&bench, Part::Sections, id, settings), name)
                })
                .collect();
            let rows = rect(&bench, icons[0].0).y1 < rect(&bench, icons[icons.len() - 1].0).y0;
            assert!(rows || width > 200.0, "further rows at the least width");
            // The fold and the "×" of each section, over no button of any section.
            let heads: Vec<_> = (bench.state.bound.iter())
                .filter_map(|(_, widget, bound)| match bound {
                    Bound::Run(run) if run.id == ifpdf_view_commands::SECTION_FOLD.as_str() => {
                        Some((*widget, "Fold"))
                    }
                    Bound::Run(run)
                        if run.id == WINDOW_SECTION.as_str() && run.settings["open"] == false =>
                    {
                        Some((*widget, "Close"))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(heads.len(), 8, "four sections");
            for (head, name) in &heads {
                rest_on(&mut bench, *head);
                let (text, at) = tooltip(&mut bench, *head).expect("the name shows");
                assert_eq!(text, *name);
                let heads = heads.iter().map(|(head, _)| head);
                let others = icons.iter().chain(&eyes).map(|(button, _)| button);
                for other in heads.chain(others) {
                    let other = rect(&bench, *other);
                    assert!(
                        at.intersect(other).is_zero_area(),
                        "{name} at {at:?}: over {other:?}"
                    );
                }
            }
            for index in [0, icons.len() / 2, icons.len() - 1] {
                shows(&mut bench, &icons, index);
            }
        }
        assert_render_snapshot!(bench.harness, "tips_1_palette");

        let data = data(&bench);
        let buttons: Vec<_> = (data.toolbar.iter())
            .filter_map(|(_, entry)| match entry {
                ToolbarEntry::Button(item) => Some(item),
                _ => None,
            })
            .map(|item| {
                let (id, settings) = (&item.run.id, item.run.settings.clone());
                let button = bound(&bench, Part::Toolbar, id, settings);
                (button, item.tooltip.clone())
            })
            .collect();
        for index in [0, buttons.len() - 1] {
            shows(&mut bench, &buttons, index);
        }
        let chord = chord_text(Chord::new(Mods::PRIMARY, Key::Equal), Platform::Linux);
        let zoom_in = format!("Zoom In ({chord})");
        let zoom_in = buttons.iter().position(|(_, name)| *name == zoom_in);
        shows(&mut bench, &buttons, zoom_in.expect("Zoom In"));
        assert_render_snapshot!(bench.harness, "tips_2_toolbar");

        // The units' button over its face and over its chevron; none while its list is open.
        // The pointer goes off it before each rest: the toolkit asks once a stay.
        let units = units_button(&bench);
        let chord = chord_text(Chord::new(Mods::PRIMARY, Key::U), Platform::Linux);
        let mut beside = buttons.clone();
        beside.push((units, format!("Units ({chord})")));
        shows(&mut bench, &beside, beside.len() - 1);
        let over_face = tooltip(&mut bench, units);
        let (away, chevron) = (Point::new(600.0, 400.0), units_chevron(&bench));
        bench.harness.mouse_move(away);
        rest_at(&mut bench, units, chevron);
        assert_eq!(tooltip(&mut bench, units), over_face, "over the chevron");
        click_at(&mut bench, (chevron.x, chevron.y));
        bench.harness.mouse_move(away);
        let face = rect(&bench, units).origin() + Vec2::new(12.0, 20.0);
        rest_at(&mut bench, units, face);
        let attached = |units: WidgetMut<'_, dyn Widget>| {
            use crate::widgets::zoom_field::ZoomList;
            use masonry::subwindows::Tooltip;
            let list = units.ctx.get_attached_subwindow::<ZoomList>();
            let tip = units.ctx.get_attached_subwindow::<Tooltip>();
            (list.is_some(), tip.is_some())
        };
        let attached = bench.harness.edit_widget_with_id(units, attached);
        assert_eq!(
            attached,
            (true, false),
            "the open list, and no tooltip over it"
        );
        click_at(&mut bench, (away.x, away.y));

        let strip: Vec<_> = (data.strip.iter())
            .map(|item| {
                let (id, settings) = (&item.run.id, item.run.settings.clone());
                (bound(&bench, Part::Strip, id, settings), item.title.clone())
            })
            .collect();
        shows(&mut bench, &strip, 0);

        // A fold of the layers' tree and the eyes, at the least width, where its name has no
        // room right of it.
        let (mut bench, _file) = layers_bench();
        let place = json!({ "place": "side", "width": 200.0 });
        run(&mut bench, WINDOW_WIDTH.as_str(), place);
        let mut rows = eyes(&bench, "layer.visible", "layer");
        let fold = json!({ "node": "1", "folded": true });
        let fold = bound(&bench, Part::Sections, "layer.fold", fold);
        rows.push((fold, "Fold Languages".to_string()));
        shows(&mut bench, &rows, rows.len() - 1);
    }

    /// while the side panel's bar is shown the content stops before it: no widget lies
    /// under the bar's strip, a click on a section's "×" closes the section, and a drag at the
    /// bar scrolls the panel.
    #[test]
    fn the_bar_leaves_the_close_button_free() {
        let (mut bench, _file) = inks_bench(1200, 750);
        // Total ink coverage on makes the panel longer than the window, as in its picture.
        let icon = tool_icon(&bench, COVERAGE, true);
        click(&mut bench, icon);
        let scroll = bench.harness.get_widget(SIDE_SCROLL);
        let thumb = scroll.inner().thumb().expect("the bar shows");
        let panel = rect(&bench, scroll.id());
        let strip = thumb + panel.origin().to_vec2();
        fn walk(widget: masonry::core::WidgetRef<'_, dyn Widget>, out: &mut Vec<WidgetId>) {
            for child in widget.children() {
                out.push(child.id());
                walk(child, out);
            }
        }
        let mut widgets = Vec::new();
        let side = bench.harness.get_widget(SIDE).id();
        walk(bench.harness.get_widget_with_id(side), &mut widgets);
        for widget in widgets {
            let at = rect(&bench, widget);
            assert!(at.x1 <= strip.x0, "{at:?} reaches the bar at {strip:?}");
        }

        // A drag at the thumb moves the content up.
        let top = |bench: &Bench| rect(bench, bench.harness.get_widget(SIDE).id()).y0;
        let before = top(&bench);
        let held = strip.center();
        bench.harness.mouse_move(held);
        let primary = Some(PointerButton::Primary);
        bench.harness.mouse_button_press(primary);
        bench.harness.mouse_move(held + Vec2::new(0.0, 30.0));
        bench.harness.mouse_button_release(primary);
        pump(&mut bench);
        assert!(top(&bench) < before, "the panel scrolled");

        // The bar still shown, a click on a section's "×" closes the section.
        assert!(
            bench
                .harness
                .get_widget(SIDE_SCROLL)
                .inner()
                .thumb()
                .is_some(),
            "the bar shows"
        );
        let close = json!({ "id": QUALITY, "open": false });
        let close = bound(&bench, Part::Sections, WINDOW_SECTION.as_str(), close);
        click(&mut bench, close);
        assert_eq!(quality(&bench), None, "the section is closed");
    }

    /// A frame of Barcodes over the whole of the first page.
    fn frame_of_the_page() -> Value {
        let far = 1.0e5;
        json!({ "page": 1, "left": -far, "top": far, "right": far, "bottom": -far })
    }

    /// the list of barcodes in the section, its rows, its button and its frames.
    #[test]
    fn barcodes_in_the_frame() {
        use ifpdf_view_commands::{BARCODES, BARCODES_COPY, BARCODES_SHOW, Shape};
        let file = File::new("codes", &ifpdf_view_document::testing::codes_pdf());
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        open(&mut bench, &file);
        run(&mut bench, "view.smoothing.set", json!({ "mode": "off" }));
        let icon = tool_icon(&bench, BARCODES, true);
        click(&mut bench, icon);
        // A frame over the page reads them; let go, the codes it read keep their frames and rows.
        run(&mut bench, "barcodes.frame", frame_of_the_page());
        run(&mut bench, "barcodes.clear", json!({}));
        bench.harness.mouse_move(DOCUMENT);
        pump(&mut bench);
        let window = bench.window;
        let marks = |bench: &Bench| bench.shell.shown(window).overlay;
        let strong = |bench: &Bench| {
            let strong = |mark: &ifpdf_view_commands::Mark| {
                matches!(mark.shape, Shape::Frame { strong: true, .. })
            };
            marks(bench).iter().position(strong)
        };
        assert_eq!(marks(&bench).len(), 7, "a frame a code");
        assert_eq!(strong(&bench), None);

        // The row with the wrong digit is the first: a click opens it and frames its code, the
        // next one, on Next, the other. The widget in sight: the open row's details may put
        // Next and Copy past the panel's end, so the panel is scrolled to them.
        let row = |bench: &Bench, row: usize| {
            let settings = json!({ "row": row, "page": 1 });
            let side = bench.state.side_rect.get();
            let shown = (bench.state.bound.iter()).find_map(|(part, widget, bound)| match bound {
                Bound::Run(run)
                    if *part == Part::Sections
                        && run.id == BARCODES_SHOW.as_str()
                        && run.settings == settings
                        && side.contains(rect(bench, *widget).center()) =>
                {
                    Some(*widget)
                }
                _ => None,
            });
            shown.unwrap_or_else(|| panic!("row {row} in sight"))
        };
        let place = |bench: &Bench| {
            let view = bench.shell.session().view(window).unwrap();
            (view.scale(), view.area_point([0.0, 0.0]).unwrap())
        };
        let mut seen = vec![place(&bench)];
        let mut frames = Vec::new();
        let scroll = |bench: &mut Bench, by: f64| {
            bench
                .harness
                .mouse_move(bench.state.side_rect.get().center());
            bench.harness.mouse_wheel(Vec2::new(0.0, by));
            pump(bench);
        };
        for time in 0..2 {
            if time == 1 {
                scroll(&mut bench, -250.0);
            }
            let first = row(&bench, 1);
            click(&mut bench, first);
            frames.push(strong(&bench).expect("the open code's frame"));
            seen.push(place(&bench));
        }
        assert_ne!(frames[0], frames[1]);
        // Both are whole in the window: the page stays.
        assert!(seen.iter().all(|place| *place == seen[0]), "{seen:?}");
        bench.harness.mouse_move(DOCUMENT);
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "barcodes_1_list");
        let copy = json!({ "row": 1, "page": 1 });
        let copy = bound(&bench, Part::Sections, BARCODES_COPY.as_str(), copy);
        click(&mut bench, copy);
        assert_eq!(bench.harness.clipboard_contents(), "4006381333937");

        for language in ["ru", "en"] {
            run(&mut bench, "app.language", json!({ "language": language }));
            fits_the_panel(&mut bench);
        }
    }

    /// The picture `mode_1_faded`: a window over `edges_pdf()` through the engine in
    /// a module's mode that keeps 25 of the artwork under the outlines, turned on by its toolbar
    /// button, which shows current; the options bar's group of the mode: its name, then its lines.
    #[test]
    fn a_faded_mode_in_the_frame() {
        use ifpdf_view_extension as wire;

        struct Shop;

        impl wire::Guest for Shop {
            fn declare(&self) -> wire::Declaration {
                let command = |id: &str| wire::CommandDecl {
                    id: id.to_string(),
                    settings: json!({ "type": "object" }),
                    output: json!({ "type": "object" }),
                    ..Default::default()
                };
                wire::Declaration {
                    about: wire::About {
                        id: "shop".to_string(),
                        name: "command-shop-faded".to_string(),
                        ..Default::default()
                    },
                    commands: vec![command("shop.fading"), command("shop.images")],
                    modes: vec![wire::ModeDecl {
                        id: "shop.faded".to_string(),
                        icon: wire::Icon("M5 5H19V19H5ZM5 19L19 5".to_string()),
                        ..Default::default()
                    }],
                    treats: vec![wire::Field::Outlines],
                    texts: vec![wire::TextTable {
                        language: "en".to_string(),
                        ftl:
                            "command-shop-faded = Faded\n    .description = Show the page faded.\n"
                                .to_string(),
                    }],
                    ..Default::default()
                }
            }

            fn handle(
                &mut self,
                reach: &mut dyn wire::Reach,
                request: wire::Request,
            ) -> Result<wire::Response, wire::Failure> {
                let runs = |id: &str| wire::Invocation {
                    id: id.to_string(),
                    settings: json!({}),
                };
                Ok(match request {
                    wire::Request::Treatment { window, .. } => {
                        let mode = reach.ask(wire::Query::Mode { window })?;
                        let on = matches!(mode, wire::Answer::Mode(Some(id)) if id == "shop.faded");
                        let outlines = wire::Outlines {
                            artwork: 25,
                            images: true,
                        };
                        let asked = on.then_some(wire::Treatment::Outlines(outlines));
                        wire::Response::Treatment(asked)
                    }
                    wire::Request::ModeOptions { .. } => wire::Response::Contents(vec![
                        wire::Content::Amount {
                            label: wire::Text::Key("look-fading".to_string()),
                            value: 75.0,
                            decimals: 0,
                            unit: wire::Text::Plain("%".to_string()),
                            tip: None,
                            run: runs("shop.fading"),
                            key: "percent".to_string(),
                            enabled: true,
                            length: None,
                            range: None,
                            check: None,
                        },
                        wire::Content::Toggle {
                            label: wire::Text::Key("mode-images".to_string()),
                            on: true,
                            run: runs("shop.images"),
                            enabled: true,
                        },
                    ]),
                    _ => wire::Response::Done,
                })
            }
        }

        let file = File::new("edges", &ifpdf_view_document::testing::edges_pdf());
        let mut registrar = Registrar::new();
        (registrar.add(&ViewExtension)).expect("View's extension registers");
        (registrar.guest_module(Arc::new(|| Box::new(Shop)))).expect("the module registers");
        let render = Arc::new(EngineRender);
        let mut bench = testing::bench_at("ifPDF View", registrar, render, (1200, 750), 1.0, None);
        open(&mut bench, &file);
        let faded = |bench: &Bench| {
            let mut toolbar = data(bench).toolbar.into_iter();
            let item = toolbar.find_map(|(_, entry)| match entry {
                ToolbarEntry::Button(item) if item.run.id == "shop.faded" => Some(item),
                _ => None,
            });
            item.expect("the mode's button on the toolbar")
        };
        let item = faded(&bench);
        assert!(!item.current);
        let button = bound(&bench, Part::Toolbar, &item.run.id, item.run.settings);
        click(&mut bench, button);
        bench.harness.mouse_move(DOCUMENT);
        pump(&mut bench);
        assert!(faded(&bench).current, "the button current");
        assert_render_snapshot!(bench.harness, "mode_1_faded");
    }

    /// Highlight Break in the window over `breaks_pdf()` through the engine: the
    /// weak places in the blue chosen in the swatch's picker on the pale page, the
    /// tool's icon, the swatch of the color; eight rows of inks under them; the note, whole and wrapped, in
    /// the tooltip of the mark after the first line's label; at the panel's least width nothing is
    /// outside it.
    #[test]
    fn highlight_break_in_the_frame() {
        let file = File::new("breaks", &ifpdf_view_document::testing::breaks_pdf());
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        open(&mut bench, &file);
        let technical = json!({ "ink": "Die cut", "kind": "technical" });
        run(&mut bench, "ink.kind", technical);
        let icon = tool_icon(&bench, BREAK, true);
        click(&mut bench, icon);
        pick_blue(&mut bench, BREAK_COLOR.as_str());
        bench.harness.mouse_move(DOCUMENT);
        pump(&mut bench);
        assert!(ink_rows(&bench) >= 8.0, "{} rows", ink_rows(&bench));
        assert_render_snapshot!(bench.harness, "break_1_marked");
        // Its Fading line runs its own command: not Total ink coverage's.
        bound(
            &bench,
            Part::Sections,
            "break.fading",
            json!({ "percent": 75 }),
        );

        let mark = (bench.state.bound.iter()).find(|(_, _, bound)| *bound == Bound::Tip);
        let mark = mark.expect("the note's mark").1;
        rest_on(&mut bench, mark);
        let (note, at) = tooltip(&mut bench, mark).expect("the note shows");
        let ends = ["Checked at view resolution, ", "may not be marked."];
        assert!(
            note.starts_with(ends[0]) && note.ends_with(ends[1]),
            "{note}"
        );
        assert!(at.width() <= 300.0, "the note's width: {at:?}");
        assert!(
            at.x0 >= 0.0 && at.x1 <= 1200.0 && at.y0 >= 0.0 && at.y1 <= 750.0,
            "the note in the window: {at:?}"
        );
        let over = rect(&bench, mark).y0 - at.y1;
        assert!(
            (0.0..30.0).contains(&over),
            "{over} from the note to its mark"
        );
        // On a box of its own: over the picture bare text cannot be read.
        let drawn = bench.harness.render();
        let [r, g, b, _] = drawn.get_pixel(at.x0 as u32 + 4, at.y0 as u32 + 4).0;
        assert_eq!(
            Color::from_rgb8(r, g, b),
            crate::widgets::picker::BACK,
            "the note's box"
        );

        for language in ["ru", "en"] {
            run(&mut bench, "app.language", json!({ "language": language }));
            fits_the_section(&mut bench, BREAK_COLOR.as_str());
        }
    }

    /// Highlight Overprints over the corner of `overlaps_pdf()`'s overprinting
    /// square at 1600 %, through the engine: the strip of the overlap red on the pale page, the
    /// tool's icon and lines, the Tape Measure's line across the strip and its label beside it. At
    /// the panel's least width, in Russian, nothing is outside it.
    #[test]
    fn ink_overlap_in_the_frame() {
        use ifpdf_view_document::testing::{
            OVERLAPS_HOLE, OVERLAPS_PAGE, OVERLAPS_SQUARE, mm, overlaps_pdf,
        };
        let file = File::new("overlaps", &overlaps_pdf());
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        open(&mut bench, &file);
        let icon = tool_icon(&bench, OVERLAP, true);
        click(&mut bench, icon);
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.tape" }));
        let [left, top, ..] = OVERLAPS_SQUARE;
        let [from, to] = [left, OVERLAPS_HOLE[0]].map(mm);
        // 3 mm under the corner; the page's own points go up.
        let y = mm(OVERLAPS_PAGE[1] - top - 3.0);
        let line = json!({ "page": 1, "from_x": from, "from_y": y, "to_x": to, "to_y": y });
        run(&mut bench, "tape.set", line);
        run(&mut bench, ZOOM_SET.as_str(), json!({ "scale": 16.0 }));
        let view = bench.shell.session().view(bench.window).expect("a view");
        let area = view.area();
        let corner = [left, top].map(|at| f64::from(mm(at)));
        let [x, y] = view.area_point(corner).expect("a page");
        let pan = json!({ "dx": area.width / 2.0 - x, "dy": area.height / 2.0 - y });
        run(&mut bench, "view.pan", pan);
        assert_render_snapshot!(bench.harness, "overlap_1_tape");
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        fits_the_panel(&mut bench);
    }

    /// The numbers of Highlight Overprints' list, in its order: the line and what it shows.
    fn counts(bench: &Bench) -> Vec<(WidgetId, String)> {
        (bench.state.bound.iter())
            .filter(|(_, _, bound)| matches!(bound, Bound::Count { .. }))
            .map(|(_, line, _)| (*line, area_text(bench, count_area(bench, *line))))
            .collect()
    }

    /// The text area of a number of the list.
    fn count_area(bench: &Bench, line: WidgetId) -> WidgetId {
        let widget = bench.harness.get_widget_with_id(line);
        let widget = widget.downcast::<Amount>().expect("a number's field");
        widget.inner().area()
    }

    /// the rows of the numbers in the section. One is added by the words and by
    /// the plus; a number typed goes out once, as words, and the field shows the number in effect
    /// after a good, a refused, an emptied and an escaped one; the cross takes its row away. The
    /// list moves nothing above it: the palette stands as with another tool; each cross stands at
    /// the right edge; in Russian at the panel's least width nothing is outside it.
    #[test]
    fn the_rows_of_the_numbers() {
        let (mut bench, _file) = zoom_bench("numbers");
        let pick = |id: &str| json!({ "id": id, "on": true });
        run(&mut bench, CHECK_PICK.as_str(), pick(COVERAGE));
        let palette = rect(&bench, tool_icon(&bench, BREAK, true));
        run(&mut bench, CHECK_PICK.as_str(), pick(OVERLAP));
        assert_eq!(rect(&bench, tool_icon(&bench, BREAK, true)), palette);
        ran(&mut bench);

        let shown = |bench: &Bench| -> Vec<String> {
            counts(bench).into_iter().map(|(_, text)| text).collect()
        };
        let add = vec![invocation("overlap.add", json!({}))];
        let words = bench.state.bound.iter().find_map(|(_, row, bound)| {
            let adds = |run: &Invocation| run.id == "overlap.add";
            matches!(bound, Bound::Row { run: Some(run), .. } if adds(run)).then_some(*row)
        });
        let words = rect(&bench, words.expect("the line that adds"));
        click_at(&mut bench, (words.x0 + 60.0, words.center().y));
        assert_eq!(
            (ran(&mut bench), shown(&bench)),
            (add.clone(), vec!["2".into()])
        );
        let plus = bound(&bench, Part::Sections, "overlap.add", json!({}));
        click(&mut bench, plus);
        assert_eq!((ran(&mut bench), shown(&bench).len()), (add, 2));

        // What is typed into the number at a place, what ran, what the numbers are then.
        let number = |from: &str, to: &str| {
            let settings = json!({ "inks": from, "to": to });
            vec![invocation("overlap.number", settings)]
        };
        for (at, typed, last, want, then) in [
            (0, "44", NamedKey::Enter, number("2", "44"), ["44", "3"]),
            (1, " 4+ ", NamedKey::Enter, number("3", "4+"), ["44", "4+"]),
            (1, "1", NamedKey::Enter, number("4+", "1"), ["44", "4+"]),
            (1, "44", NamedKey::Enter, number("4+", "44"), ["44", "4+"]),
            (1, "4+", NamedKey::Enter, vec![], ["44", "4+"]),
            (0, "", NamedKey::Enter, vec![], ["44", "4+"]),
            (0, "7", NamedKey::Escape, vec![], ["44", "4+"]),
        ] {
            let area = count_area(&bench, counts(&bench)[at].0);
            click(&mut bench, area);
            if typed.is_empty() {
                named(&mut bench, NamedKey::Backspace);
            } else {
                type_text(&mut bench, typed);
            }
            assert_eq!(shown(&bench)[at], typed, "typed over the former");
            named(&mut bench, last);
            assert_eq!(
                (ran(&mut bench), shown(&bench)),
                (want, then.map(String::from).into())
            );
            assert_eq!(
                bench.state.field.get(),
                None,
                "{typed}: the keys are the document's"
            );
        }

        let cross = |bench: &Bench, inks: &str| {
            let settings = json!({ "inks": inks });
            bound(bench, Part::Sections, "overlap.remove", settings)
        };
        let right = |bench: &Bench| {
            let fading = rect(bench, amounts(bench)[0]);
            let side = bench.state.side_rect.get();
            for inks in ["44", "4+"] {
                let at = rect(bench, cross(bench, inks));
                assert!((at.width() - 24.0).abs() < 0.01, "{inks}: {at:?} is whole");
                assert!(
                    (at.x1 - fading.x1).abs() < 0.01,
                    "{inks}: {at:?} in {side:?}"
                );
            }
        };
        right(&bench);
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        fits_the_panel(&mut bench);
        right(&bench);
        ran(&mut bench);
        let first = cross(&bench, "44");
        click(&mut bench, first);
        let gone = vec![invocation("overlap.remove", json!({ "inks": "44" }))];
        assert_eq!((ran(&mut bench), shown(&bench)), (gone, vec!["4+".into()]));
    }

    /// The swatch of the marks' color that `colors` sets clicked, then the ready blue in its picker,
    /// as the user picks one: the picker closed.
    fn pick_blue(bench: &mut Bench, colors: &str) {
        let opens = json!({ "id": colors, "settings": {} });
        let swatch = bound(bench, Part::Sections, MARK_PICKER, opens);
        click(bench, swatch);
        in_picker(bench, 158.0 + 2.5 * 22.0, 288.0);
        // A guest's color command takes the picked color as `r`, `g` and `b`.
        let set = invocation(colors, json!({ "r": 0, "g": 70, "b": 255 }));
        assert_eq!(ran(bench).last(), Some(&set), "the ready blue");
        assert_eq!(data(bench).picker, None, "the picker closed");
    }

    /// The square of the color of a row of Highlight Overprints' list, "" for "Any"'s.
    fn mark_square(bench: &Bench, inks: &str) -> WidgetId {
        let row = match inks {
            "" => json!({}),
            _ => json!({ "inks": inks }),
        };
        let opens = json!({ "id": "overlap.color", "settings": row });
        bound(bench, Part::Sections, MARK_PICKER, opens)
    }

    /// the picker of a mark's color, opened by its row's square: the title, the
    /// row's color, no Reset. Any color by Enter or OK, a ready one by one click, each the row's own
    /// command; Escape runs nothing; Tab goes round the three fields; of "Any" it names no row. It
    /// closes once its row is removed or asks another number, from another window too, and at an
    /// opening, and no color changes by that. With no document it stays in RGB. It stands by the
    /// section's rule, not under the square.
    #[test]
    fn the_picker_of_a_mark() {
        let on = json!({ "id": OVERLAP, "on": true });
        const LAB: (f64, f64) = (70.0, 220.0);
        const OK: (f64, f64) = (276.0, 334.0);
        let mut empty = bench(Arc::new(Stub), 1200, 750);
        run(&mut empty, CHECK_PICK.as_str(), on.clone());
        let square = mark_square(&empty, "");
        click(&mut empty, square);
        let before = data(&empty).picker.expect("open with no document");
        assert_eq!(before.corner, None, "by the section's rule");
        in_picker(&mut empty, LAB.0, LAB.1);
        assert_eq!(data(&empty).picker, Some(before), "in RGB as it was");

        let (mut bench, _file) = zoom_bench("marks");
        run(&mut bench, CHECK_PICK.as_str(), on);
        run(&mut bench, "overlap.add", json!({ "inks": "3" }));
        // A guest's color command takes the picked color as `r`, `g` and `b`.
        let set = |inks: &str, color: &str| {
            let [r, g, b] = ifpdf_view_commands::MarkColor::of(color).rgb();
            let settings = match inks {
                "" => json!({ "r": r, "g": g, "b": b }),
                _ => json!({ "inks": inks, "r": r, "g": g, "b": b }),
            };
            vec![invocation("overlap.color", settings)]
        };
        let opened = |bench: &mut Bench, inks: &str| {
            let square = mark_square(bench, inks);
            click(bench, square);
            ran(bench);
            data(bench).picker.expect("the picker is open")
        };
        // The colors of "Any" and of the rows, as the section's squares have them.
        let colors = |bench: &Bench| -> Vec<[u8; 3]> {
            let Some(Content::List(items)) = quality(bench) else {
                panic!("a list");
            };
            let list = items.iter().find_map(|item| match item {
                Content::List(rows) => Some(rows),
                _ => None,
            });
            let squares = list.expect("the rows").iter().filter_map(|row| match row {
                Content::Row { items, .. } => match items.get(1) {
                    Some(Content::Colors { options, .. }) => Some(options[0].1),
                    _ => None,
                },
                _ => None,
            });
            squares.collect()
        };
        let (red, blue) = ([220, 0, 0], [0, 70, 255]);
        assert_eq!(colors(&bench), [red, blue]);

        let shown = opened(&mut bench, "3");
        let Form::Mark(pick) = &shown.form else {
            panic!("a mark's: {:?}", shown.form);
        };
        let title = crate::content::text(bench.shell.texts(), &pick.title);
        assert_eq!(title, "Highlight Overprints: 3 inks");
        assert_eq!((shown.current, shown.new), (Some(blue), blue));
        assert_eq!(shown.fields, ["0", "70", "255"]);
        let reset = picker_box(&bench).origin() + (16.0, 334.0);
        let drawn = bench.harness.render();
        let [r, g, b, _] = drawn.get_pixel(reset.x as u32, reset.y as u32).0;
        let back = crate::widgets::picker::BACK;
        assert_eq!(Color::from_rgb8(r, g, b), back, "no Reset");
        type_text(&mut bench, "116");
        named(&mut bench, NamedKey::Enter);
        assert_eq!(ran(&mut bench), set("3", "#7446ff"), "Enter in a field");
        assert_eq!(data(&bench).picker, None);
        let free = [116, 70, 255];
        assert_eq!(colors(&bench), [red, free]);

        opened(&mut bench, "3");
        in_picker(&mut bench, 158.0 + 4.5 * 22.0, 288.0);
        assert_eq!(ran(&mut bench), set("3", "orange"), "a ready color");
        assert_eq!(data(&bench).picker, None, "one click closes");
        let orange = [255, 140, 0];
        assert_eq!(colors(&bench), [red, orange]);

        opened(&mut bench, "3");
        in_picker(&mut bench, LAB.0, LAB.1);
        let model = data(&bench).picker.map(|picker| picker.model);
        assert_eq!(model, Some(Model::Lab), "with a document");
        in_picker(&mut bench, 112.0, 116.0);
        assert_ne!(data(&bench).picker.expect("open").new, orange);
        named(&mut bench, NamedKey::Escape);
        assert_eq!((ran(&mut bench), data(&bench).picker), (vec![], None));
        assert_eq!(colors(&bench), [red, orange], "Escape");

        opened(&mut bench, "3");
        for _ in 0..3 {
            named(&mut bench, NamedKey::Tab);
        }
        type_text(&mut bench, "7");
        named(&mut bench, NamedKey::Enter);
        let typed = set("3", "#078c00");
        assert_eq!(ran(&mut bench), typed, "Tab round the fields, to R again");
        run(
            &mut bench,
            "overlap.color",
            json!({ "inks": "3", "color": "orange" }),
        );

        opened(&mut bench, "");
        in_picker(&mut bench, 112.0, 116.0);
        let new = data(&bench).picker.expect("open").new;
        in_picker(&mut bench, OK.0, OK.1);
        let [r, g, b] = new;
        let name = format!("#{r:02x}{g:02x}{b:02x}");
        assert_eq!(ran(&mut bench), set("", &name), "OK of \"Any\"");
        assert_eq!(colors(&bench), [new, orange]);

        let second = bench.shell.open_window();
        for (id, settings, left) in [
            ("overlap.remove", json!({ "inks": "3" }), vec![new]),
            (
                "overlap.number",
                json!({ "inks": "3", "to": "5" }),
                vec![new, blue],
            ),
        ] {
            opened(&mut bench, "3");
            bench.shell.run(second, invocation(id, settings));
            pump(&mut bench);
            assert_eq!(data(&bench).picker, None, "{id}: closed as by Cancel");
            assert_eq!(colors(&bench), left, "{id}: no color changed");
            if id == "overlap.remove" {
                run(&mut bench, "overlap.add", json!({ "inks": "3" }));
            }
        }

        opened(&mut bench, "5");
        let next = File::new("marks-next", &three_pages());
        open(&mut bench, &next);
        assert_eq!(data(&bench).picker, None, "an opening closes it");
        let path = next.path().to_str().expect("a Unicode path");
        assert_eq!(ran(&mut bench), [Invocation::open_path(path)]);
        assert_eq!(colors(&bench), [new, blue], "an opening: no color changed");
    }



    #[test]
    fn the_numbers_in_the_frame() {
        let file = File::new(
            "overprints",
            &ifpdf_view_document::testing::overprints_pdf(),
        );
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        open(&mut bench, &file);
        let icon = tool_icon(&bench, OVERLAP, true);
        click(&mut bench, icon);
        run(&mut bench, "overlap.show", json!({ "on": false }));
        for inks in ["2", "3"] {
            run(&mut bench, "overlap.add", json!({ "inks": inks }));
        }
        let four = json!({ "inks": "4+", "color": "#7426cf" });
        run(&mut bench, "overlap.add", four);
        let square = mark_square(&bench, "3");
        click(&mut bench, square);
        assert_render_snapshot!(bench.harness, "overlap_2_numbers");
    }

    /// The lines with a number field of the sections, in their order.
    fn amounts(bench: &Bench) -> Vec<WidgetId> {
        (bench.state.bound.iter())
            .filter(|(part, _, bound)| {
                *part == Part::Sections && matches!(bound, Bound::Amount { .. })
            })
            .map(|(_, widget, _)| *widget)
            .collect()
    }

    /// The first number field of a tool's settings: its line and its text area.
    fn amount(bench: &Bench) -> (WidgetId, WidgetId) {
        let line = amounts(bench)[0];
        let widget = bench.harness.get_widget_with_id(line);
        let widget = widget.downcast::<Amount>().expect("the amount's line");
        (line, widget.inner().area())
    }






    #[test]
    fn simulate_flexo_in_the_frame() {
        let file = File::new("flexo", &ifpdf_view_document::testing::flexo_pdf());
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        open(&mut bench, &file);
        let icon = tool_icon(&bench, FLEXO, true);
        click(&mut bench, icon);
        bench.harness.mouse_move(DOCUMENT);
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "flexo_1_numbers");
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        fits_the_panel(&mut bench);
        let part = json!({ "whole": true });
        let part = bound(&bench, Part::Sections, "flexo.graph", part);
        let (graph, _) = graph(&bench, 20.0);
        let under = rect(&bench, graph).y0 >= rect(&bench, part).y1;
        assert!(under, "the graph under the choice of its part");
    }






    #[test]
    fn simulate_flexo_by_a_curve() {
        use ifpdf_view_document::testing::{flexo_pdf, made_curve};
        let file = File::new("flexo-curve", &flexo_pdf());
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        open(&mut bench, &file);
        let icon = tool_icon(&bench, FLEXO, true);
        click(&mut bench, icon);
        // 36 letters and the extension.
        let path = file
            .path()
            .with_file_name("made_curve_of_nobodys_press_number_4.dgc");
        std::fs::write(&path, made_curve(4)).expect("written");
        let path = path.to_str().expect("a Unicode path");
        run(&mut bench, "flexo.curve", json!({ "path": path }));
        run(&mut bench, "flexo.plates", json!({ "compensated": false }));
        run(&mut bench, "flexo.prints", json!({ "on": true }));
        // The graph and its dots in the window.
        fold_navigator(&mut bench);
        bench.harness.mouse_move(DOCUMENT);
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "flexo_2_curve");
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        fits_the_panel(&mut bench);
    }

    /// The choice of the curve `ink` prints by, in Simulate Flexo's settings.
    fn curve_choice(bench: &Bench, ink: &str) -> WidgetId {
        let own = json!({ "ink": ink, "curve": "common" });
        let mut bound = (bench.state.bound.iter()).filter(|(_, _, bound)| *bound == Bound::Pick);
        let found = bound.find(|(_, id, _)| {
            let field = bench.harness.get_widget_with_id(*id);
            let field = field.downcast::<ZoomField>().expect("a choice");
            let mut rows = field.inner().listed().into_iter();
            rows.any(|(_, run)| run == invocation("flexo.ink", own.clone()))
        });
        found.expect("the ink's choice").1
    }






    #[test]
    fn simulate_flexo_by_a_curve_per_ink() {
        use ifpdf_view_document::testing::made_acv;
        let (mut bench, file) = inks_bench(1200, 900);
        let icon = tool_icon(&bench, FLEXO, true);
        click(&mut bench, icon);
        let path = file.path().with_file_name("press.acv");
        std::fs::write(&path, made_acv(4)).expect("written");
        let path = path.to_str().expect("a Unicode path");
        run(&mut bench, "flexo.curve", json!({ "path": path }));
        run(&mut bench, "flexo.graph", json!({ "whole": true }));
        let none = json!({ "ink": "PANTONE 485 C", "curve": "none" });
        run(&mut bench, "flexo.ink", none);
        fold_navigator(&mut bench);
        bench.harness.mouse_move(DOCUMENT);
        pump(&mut bench);
        ran(&mut bench);
        let before = bench.harness.render();
        let magenta = label_id(&bench, SIDE, "Magenta");
        let magenta = rect(&bench, magenta).center();
        bench.harness.mouse_move(magenta);
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "flexo_3_inks");
        bench.harness.mouse_move(DOCUMENT);
        pump(&mut bench);
        assert!(bench.harness.render() == before, "off the names, as before");
        assert_eq!(ran(&mut bench), [], "the pointing runs nothing");

        let own = |curve: &str| {
            let settings = json!({ "ink": "PANTONE 485 C", "curve": curve });
            vec![invocation("flexo.ink", settings)]
        };
        let id = curve_choice(&bench, "PANTONE 485 C");
        assert_eq!(heard(&mut bench, id), ("None".to_string(), false));
        click(&mut bench, id);
        let field = bench.harness.get_widget_with_id(id);
        let field = field.downcast::<ZoomField>().expect("a choice");
        let list = list_box(&bench, field.inner().list().expect("the list"));
        // The list's inset of 4, then rows of 24: Cyan is the third.
        let row = Point::new(list.center().x, list.y0 + 4.0 + 24.0 * 2.5);
        press_at(&mut bench, row, PointerButton::Primary, false);
        assert_eq!(ran(&mut bench), own("cyan"));
        assert_eq!(curve_choice(&bench, "PANTONE 485 C"), id, "the same field");
        assert_eq!(heard(&mut bench, id), ("Cyan".to_string(), false));
        testing::acme::ask(&mut bench.harness, id, masonry::accesskit::Action::Expand);
        pump(&mut bench);
        named(&mut bench, NamedKey::ArrowDown);
        named(&mut bench, NamedKey::Enter);
        assert_eq!(ran(&mut bench), own("magenta"));
        assert_eq!(heard(&mut bench, id), ("Magenta".to_string(), false));
        assert_eq!(bench.harness.focused_widget_id(), Some(id), "the focus");

        run(&mut bench, "app.language", json!({ "language": "ru" }));
        fits_the_panel(&mut bench);
    }





    #[test]
    fn simulate_misregistration_in_the_frame() {
        use ifpdf_view_document::testing::{REGISTER_CROSS, REGISTER_SIDE, mm, register_pdf};
        let file = File::new("register", &register_pdf());
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        open(&mut bench, &file);
        let icon = tool_icon(&bench, MISREGISTRATION, true);
        click(&mut bench, icon);
        let (_, area) = amount(&bench);
        assert_eq!(area_text(&bench, area), "0.20");
        click(&mut bench, area);
        type_text(&mut bench, "0.4");
        named(&mut bench, NamedKey::Enter);
        assert_eq!(area_text(&bench, amount(&bench).1), "0.40");
        for seed in [1, 2] {
            let again = "misregistration.again";
            let again = bound(&bench, Part::Sections, again, json!({}));
            click(&mut bench, again);
            let apart = bench.shell.session().apart(bench.window);
            let apart = apart.map(|apart| (apart.microns, apart.seed));
            assert_eq!(apart, Some((400, seed)));
        }
        run(&mut bench, ZOOM_SET.as_str(), json!({ "scale": 32.0 }));
        let view = bench.shell.session().view(bench.window).expect("a view");
        let area = view.area();
        let [x, y] = REGISTER_CROSS;
        let cross = [x, y].map(|at| f64::from(mm(at)));
        assert!(y < REGISTER_SIDE, "on the page");
        let [x, y] = view.area_point(cross).expect("a page");
        let pan = json!({ "dx": area.width / 2.0 - x, "dy": area.height / 2.0 - y });
        run(&mut bench, "view.pan", pan);
        bench.harness.mouse_move(DOCUMENT);
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "misregistration_1_crosses");
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        fits_the_panel(&mut bench);
        run(&mut bench, "view.units", json!({ "unit": "in" }));
        assert_eq!(area_text(&bench, amount(&bench).1), "0,0157");
        fits_the_panel(&mut bench);
    }

    /// Simulate Misregistration's distance is a length: with millimeters shown,
    /// `3/8 in` runs the command in inches, and the field shows the distance kept in millimeters; a
    /// fraction with no unit is no number there.
    #[test]
    fn a_length_in_misregistration() {
        let (mut bench, _file) = zoom_bench("length");
        let pick = json!({ "id": MISREGISTRATION, "on": true });
        run(&mut bench, CHECK_PICK.as_str(), pick);
        ran(&mut bench);
        let entered = |bench: &mut Bench, text: &str| {
            click(bench, amount(bench).1);
            type_text(bench, text);
            named(bench, NamedKey::Enter);
            ran(bench)
        };
        let apart = json!({ "apart": 0.375, "units": "in" });
        let apart = invocation("misregistration.apart", apart);
        assert_eq!(entered(&mut bench, "3/8 in"), [apart]);
        let kept = f64::from(bench.shell.session().misregistration()) / 1000.0;
        let shown = crate::widgets::amount::shown(kept, 2);
        assert_eq!(area_text(&bench, amount(&bench).1), shown);
        assert_eq!(entered(&mut bench, "1/4"), [], "a fraction in millimeters");
        assert_eq!(area_text(&bench, amount(&bench).1), shown);
    }

    /// in a Russian window no number has a point: four places, each another road of a
    /// number to the screen, of a message of the meter's pop-up, a number field, a tool's field of
    /// degrees and the picker's Lab. And no value there is read out with a space at its end.
    #[test]
    fn no_point_in_a_russian_window() {
        fn shows_commas(bench: &Bench, root: WidgetId, place: &str) {
            type Area = masonry::widgets::TextArea<true>;
            let fields = under::<Area>(bench, root);
            let mut texts = labels_under(bench, root);
            texts.extend(fields.into_iter().map(|area| area_text(bench, area)));
            let signed = |text: &String, sign: char| {
                let text: Vec<char> = text.chars().collect();
                (text.windows(3))
                    .any(|w| w[0].is_ascii_digit() && w[1] == sign && w[2].is_ascii_digit())
            };
            assert!(texts.iter().any(|t| signed(t, ',')), "{place}: {texts:?}");
            assert!(!texts.iter().any(|t| signed(t, '.')), "{place}: {texts:?}");
        }
        let (mut bench, _file) = inks_bench(1200, 750);
        run(&mut bench, "app.language", json!({ "language": "ru" }));

        let swatch = swatch_of(&bench, "PANTONE 485 C");
        click(&mut bench, swatch);
        in_picker(&mut bench, LAB.0, LAB.1);
        let picker = bench.state.picker.widget().expect("the picker is open");
        shows_commas(&bench, picker, "the picker");
        named(&mut bench, NamedKey::Escape);

        let meter = json!({ "id": "view.meter" });
        run(&mut bench, TOOL_PICK.as_str(), meter);
        let area = json!({ "page": 1, "left": 0, "bottom": 0, "right": 150, "top": 150 });
        run(&mut bench, "meter.area", area);
        let surface = bench.harness.get_widget(crate::view::SURFACE).id();
        shows_commas(&bench, surface, "the ink meter");
        bench.harness.redraw();
        let tree = bench.harness.access_tree().state();
        let (mut nodes, mut read) = (vec![tree.root()], 0);
        while let Some(node) = nodes.pop() {
            if let Some(label) = node.label() {
                assert!(!label.ends_with(' '), "{label:?}");
                read += usize::from(label.contains("мм²"));
            }
            nodes.extend(node.children());
        }
        assert!(read > 0, "the pop-up's areas are read");

        let pick = json!({ "id": MISREGISTRATION, "on": true });
        run(&mut bench, CHECK_PICK.as_str(), pick);
        let (line, _) = amount(&bench);
        shows_commas(&bench, line, "Simulate Misregistration");

        let gauge = json!({ "id": "view.gauge" });
        run(&mut bench, TOOL_PICK.as_str(), gauge);
        run(&mut bench, "gauge.show", json!({ "angle": 12.5 }));
        let degrees = gauge_field(&mut bench, "градусы");
        shows_commas(&bench, degrees, "the size gauge");
    }

    /// The graph of Simulate Flexo and the place in the window of a percent in the file and on
    /// the print, the graph showing 0 to `most`.
    ///
    fn graph(bench: &Bench, most: f64) -> (WidgetId, impl Fn(f64, f64) -> Point + use<>) {
        let mut bound = bench.state.bound.iter();
        let found = bound.find(|(_, _, bound)| matches!(bound, Bound::Graph(_)));
        let id = found.expect("the graph").1;
        let at = rect(bench, id);
        let place = move |file: f64, print: f64| {
            let across = file / most * (at.width() - 26.0);
            Point::new(at.x0 + 26.0 + across, at.y0 + 114.0 - print / most * 112.0)
        };
        (id, place)
    }

    /// the marks of the graph dragged in the window, a refresh after each move. The
    /// minimum dot follows the pointer from one press to its release, over Prints at and to 0,
    /// where a field is disabled and a mark gone; Prints at stops at its two neighbors; a press
    /// beside the marks, or where one stood, runs nothing. By a curve per ink the same.
    #[test]
    fn the_graph_sets_the_numbers() {
        let (mut bench, file) = inks_bench(1200, 750);
        run(
            &mut bench,
            CHECK_PICK.as_str(),
            json!({ "id": FLEXO, "on": true }),
        );
        // The graph's room in the window: Load Curve… and the curve's line above it.
        fold_navigator(&mut bench);
        let (id, at) = graph(&bench, 20.0);
        ran(&mut bench);
        // The fields' numbers, "-" before a disabled one.
        let numbers = |bench: &Bench| {
            let shown = amounts(bench).into_iter().map(|line| {
                let line = bench.harness.get_widget_with_id(line);
                let area = line.downcast::<Amount>().expect("a number").inner().area();
                let disabled = bench.harness.get_widget_with_id(area).ctx().is_disabled();
                format!(
                    "{}{}",
                    if disabled { "-" } else { "" },
                    area_text(bench, area)
                )
            });
            shown.collect::<Vec<_>>().join(" ")
        };
        let press = |bench: &mut Bench, at: Point| {
            bench.harness.mouse_move(at);
            (bench.harness).mouse_button_press(Some(PointerButton::Primary));
            pump(bench);
        };
        let release = |bench: &mut Bench| {
            (bench.harness).mouse_button_release(Some(PointerButton::Primary));
            pump(bench);
        };
        let moved = |bench: &mut Bench, at: Point| {
            bench.harness.mouse_move(at);
            pump(bench);
            let runs = ran(bench).into_iter();
            runs.map(|run| (run.id, run.settings["percent"].as_f64().expect("a percent")))
                .collect::<Vec<_>>()
        };
        let asked = |id: &str, percent: f64| vec![(id.to_string(), percent)];
        assert_eq!(numbers(&bench), "2 5 50");

        press(&mut bench, at(2.0, 0.0) + Vec2::new(4.0, 0.0));
        for (file, dot, shows) in [
            (3.0, 3.0, "3 5 50"),
            (4.5, 4.5, "4.5 5 50"),
            (7.0, 7.0, "7 7 50"),
            (-1.0, 0.0, "0 -5 -50"),
            (1.0, 1.0, "1 5 50"),
            (3.0, 3.0, "3 5 50"),
        ] {
            let runs = moved(&mut bench, at(file, 3.0));
            assert_eq!(runs, asked("check.dot", dot), "at {file}");
            assert_eq!(numbers(&bench), shows, "at {file}");
            assert_eq!(graph(&bench, 20.0).0, id, "the same widget");
        }
        release(&mut bench);
        assert_eq!(moved(&mut bench, at(9.0, 0.0)), [], "after the release");

        press(&mut bench, at(3.0, 5.0));
        assert_eq!(moved(&mut bench, at(3.0, 1.0)), asked("flexo.prints", 3.0));
        assert_eq!(numbers(&bench), "3 3 50", "it stops at the minimum dot");
        release(&mut bench);

        let nothing_taken = |bench: &mut Bench, at: Point, what: &str| {
            ran(bench);
            press(bench, at);
            assert_eq!(moved(bench, at - Vec2::new(0.0, 20.0)), [], "{what}");
            release(bench);
        };
        run(&mut bench, "check.dot", json!({ "percent": 0 }));
        nothing_taken(&mut bench, at(0.0, 3.0), "where a mark stood, at 0");
        run(&mut bench, "check.dot", json!({ "percent": 3 }));

        let whole = json!({ "whole": true });
        let part = bound(&bench, Part::Sections, "flexo.graph", whole);
        click(&mut bench, part);
        let (_, at) = graph(&bench, 100.0);
        ran(&mut bench);
        press(&mut bench, at(3.0, 3.0));
        assert_eq!(
            moved(&mut bench, at(3.0, 99.0)),
            asked("flexo.prints", 49.9)
        );
        assert_eq!(numbers(&bench), "3 49.9 50", "a tenth under Gain up to");
        release(&mut bench);

        run(&mut bench, "check.dot", json!({ "percent": 50 }));
        assert_eq!(numbers(&bench), "50 -50 50");
        nothing_taken(&mut bench, at(30.0, 60.0), "beside the marks");
        nothing_taken(&mut bench, at(50.0, 50.0), "where a mark stood, at 50");

        // With a curve per ink the graph of named lines keeps its widget through a drag, and the
        // minimum dot stops at the least of the file's first printing points.
        let path = file.path().with_file_name("press.acv");
        std::fs::write(&path, ifpdf_view_document::testing::made_acv(4)).expect("written");
        let path = path.to_str().expect("a Unicode path");
        run(&mut bench, "flexo.curve", json!({ "path": path }));
        run(&mut bench, "check.dot", json!({ "percent": 8 }));
        let stored = bench.shell.session().flexo_curve().expect("a curve");
        let least = f64::from(stored.curve.least_first(false)) / 10.0;
        let (id, at) = graph(&bench, 100.0);
        ran(&mut bench);
        press(&mut bench, at(8.0, 0.0));
        for (file, dot) in [(5.0, 5.0), (0.0, least)] {
            let runs = moved(&mut bench, at(file, 0.0));
            assert_eq!(runs, asked("check.dot", dot), "at {file}, by the curves");
            assert_eq!(graph(&bench, 100.0).0, id, "the same widget");
        }
        release(&mut bench);
    }

    /// a look after the curve's file ends while Prints at's mark
    /// is held. The window's focus alone starts the look; its note comes under the graph, and the
    /// same widget keeps the press: 12 gives 12, under the curve the curve's own value there,
    /// over the top what the part shows.
    #[test]
    fn a_drag_outlives_the_look() {
        use ifpdf_view_document::testing::{curve_file, made_curve};
        let (mut bench, file) = inks_bench(1200, 750);
        let path = file.path().with_file_name("press.dgc");
        std::fs::write(&path, made_curve(3)).expect("written");
        let path = path.to_str().expect("a Unicode path").to_string();
        run(
            &mut bench,
            CHECK_PICK.as_str(),
            json!({ "id": FLEXO, "on": true }),
        );
        run(&mut bench, "flexo.curve", json!({ "path": path }));
        // The print at the minimum dot, Prints at off: the curve's own value there.
        let flexo = bench.shell.session().flexo();
        let dot = f64::from(flexo.dot()) / 10.0;
        let own = flexo.on_print("Cyan", dot);
        run(&mut bench, "flexo.prints", json!({ "on": true }));
        let prints = bench.shell.session().flexo().on_print("Cyan", dot);
        let other = [[0.0, 0.0], [40.0, 55.0], [100.0, 100.0]];
        std::fs::write(&path, curve_file(&other, &[], 3)).expect("written");
        let (id, at) = graph(&bench, 20.0);
        ran(&mut bench);

        bench.harness.mouse_move(at(dot, prints));
        (bench.harness).mouse_button_press(Some(PointerButton::Primary));
        bench.shell.focus_gained();
        assert!(bench.shell.session().busy(), "the session is busy");
        pump(&mut bench);
        let again = json!({ "path": path });
        bound(&bench, Part::Sections, "flexo.curve", again);
        assert_eq!(graph(&bench, 20.0).0, id, "the note: the same widget");
        let moved = |bench: &mut Bench, print: f64| {
            bench.harness.mouse_move(at(dot, print));
            pump(bench);
            let runs = ran(bench).into_iter();
            let runs = runs.map(|run| (run.id, run.settings["percent"].as_f64()));
            (runs.collect::<Vec<_>>(), graph(bench, 20.0).0)
        };
        let asked = |percent: f64| (vec![("flexo.prints".to_string(), Some(percent))], id);
        assert_eq!(moved(&mut bench, 12.0), asked(12.0), "at 12");
        let own = (own * 10.0).round() / 10.0;
        assert_eq!(moved(&mut bench, 0.0), asked(own), "under the curve");
        assert_eq!(moved(&mut bench, 25.0), asked(20.0), "over the top");
        (bench.harness).mouse_button_release(Some(PointerButton::Primary));
        pump(&mut bench);
    }

    /// The widgets of the Quality Control section's items, in their order: the section's header,
    /// then its content's box, the drop area in it, the list.
    fn section_items(bench: &Bench) -> Vec<WidgetId> {
        let (section, _) = quality_section(bench);
        let section = bench.harness.get_widget_with_id(section);
        let boxed = section.children().into_iter().nth(1).expect("the content");
        let area = boxed.children().into_iter().next().expect("the drop area");
        let list = area.children().into_iter().next().expect("the list");
        list.children().iter().map(|item| item.id()).collect()
    }

    /// The checkboxes of `widget` and its descendants, in their order.
    fn checkboxes(bench: &Bench, widget: WidgetId, out: &mut Vec<WidgetId>) {
        let widget = bench.harness.get_widget_with_id(widget);
        if widget.short_type_name() == "Checkbox" {
            out.push(widget.id());
        }
        for child in widget.children() {
            checkboxes(bench, child.id(), out);
        }
    }

    /// nothing of Simulate Flexo's settings moves. The items above the
    /// notes' list, the number fields and the checkboxes stand within 0.5 px where they stood
    /// without a curve, with a compensated curve of a name of 40 letters, without compensation
    /// with Prints at on, and with a curve that weakens the ink and its note; the panel's bar
    /// there in each. The × at the right end of the curve's line, inside the panel. Without a
    /// curve the two checkboxes take no click. At the panel's usual width in English, where "no
    /// curve loaded" fits beside Load Curve… and the long name does not, and at its least
    /// width in Russian, where labels wrap. By a curve per ink all down to the
    /// graph's title.
    #[test]
    fn the_section_stands_still() {
        use ifpdf_view_document::testing::{made_acv, made_csv, made_curve};
        for (language, width) in [("en", None), ("ru", Some(200.0))] {
            let (mut bench, file) = inks_bench(1200, 750);
            run(&mut bench, "app.language", json!({ "language": language }));
            run(
                &mut bench,
                CHECK_PICK.as_str(),
                json!({ "id": FLEXO, "on": true }),
            );
            if let Some(width) = width {
                let place = json!({ "place": "side", "width": width });
                run(&mut bench, WINDOW_WIDTH.as_str(), place);
            }
            // 36 letters and the extension, each.
            let long = file
                .path()
                .with_file_name("made_curve_of_nobodys_press_number_3.dgc");
            std::fs::write(&long, made_curve(3)).expect("written");
            let exchanged = String::from_utf8(made_csv()).expect("text");
            let exchanged = exchanged.lines().skip(1).map(|line| {
                let (x, y) = line.split_once(';').expect("two columns");
                format!("{y};{x}\n")
            });
            let weak = file
                .path()
                .with_file_name("made_curve_of_nobodys_press_weakened.csv");
            std::fs::write(&weak, exchanged.collect::<String>()).expect("written");
            let places = |bench: &Bench, what: &str| -> Vec<Rect> {
                let scroll = bench.harness.get_widget(SIDE_SCROLL);
                assert!(scroll.inner().thumb().is_some(), "{what}: the bar shows");
                let mut items = section_items(bench);
                items.pop();
                let mut widgets = items.clone();
                for line in amounts(bench) {
                    let line = bench.harness.get_widget_with_id(line);
                    let line = line.downcast::<Amount>().expect("the amount's line");
                    widgets.push(line.inner().area());
                }
                for item in items {
                    checkboxes(bench, item, &mut widgets);
                }
                widgets.into_iter().map(|id| rect(bench, id)).collect()
            };
            let one = places(&bench, "1");
            // The graph's group, and under it the one item before the notes' list: where the graph
            // `grows`, its top alone stands, and what is under it does not.
            let group = section_items(&bench).len() - 3;
            let stands_or = |bench: &Bench, what: &str, grows: bool| {
                let now = places(bench, what);
                assert_eq!(now.len(), one.len(), "{language}, {what}: as many");
                for (at, (now, then)) in now.iter().zip(&one).enumerate() {
                    let [a, b] = [now, then].map(|r| [r.x0, r.x1, r.y0, r.y1]);
                    let edges = match at.checked_sub(group) {
                        Some(0) if grows => 3,
                        Some(1) if grows => 0,
                        _ => 4,
                    };
                    let mut both = a.iter().zip(b).take(edges);
                    let still = both.all(|(a, b)| (a - b).abs() <= 0.5);
                    assert!(still, "{language}, {what}, {at}: {now:?} for {then:?}");
                }
            };
            let stands = |bench: &Bench, what: &str| stands_or(bench, what, false);
            let mut boxes = Vec::new();
            for item in section_items(&bench) {
                checkboxes(&bench, item, &mut boxes);
            }
            assert_eq!(boxes.len(), 2, "the plates' and Prints at's");
            ran(&mut bench);
            for checkbox in boxes {
                click(&mut bench, checkbox);
            }
            assert_eq!(ran(&mut bench), [], "{language}: gray, they take no click");
            stands(&bench, "1, clicked");

            let path = long.to_str().expect("a Unicode path");
            run(&mut bench, "flexo.curve", json!({ "path": path }));
            assert!(bench.shell.session().flexo_file().is_some(), "a curve");
            stands(&bench, "3");
            let remove = json!({ "way": "numbers" });
            let remove = rect(&bench, bound(&bench, Part::Sections, "flexo.way", remove));
            let line = rect(&bench, section_items(&bench)[3]);
            let panel = bench.state.side_rect.get();
            assert!(
                (remove.x1 - line.x1).abs() <= 0.5,
                "{language}: × at the right end"
            );
            assert!(remove.x1 <= panel.x1, "{language}: × inside the panel");

            run(&mut bench, "flexo.plates", json!({ "compensated": false }));
            run(&mut bench, "flexo.prints", json!({ "on": true }));
            stands(&bench, "4, Prints at on");
            let path = weak.to_str().expect("a Unicode path");
            run(&mut bench, "flexo.curve", json!({ "path": path }));
            let weakens = bench.shell.session().flexo_curve();
            assert!(weakens.is_some_and(|stored| stored.curve.weakens()));
            stands(&bench, "6, weakens");

            // A curve per ink: the names under the graph and the spot inks' rows are under all
            // that stands above them.
            let acv = (file.path()).with_file_name("made_curves_of_nobodys_press_number_1.acv");
            std::fs::write(&acv, made_acv(4)).expect("written");
            let path = acv.to_str().expect("a Unicode path");
            run(&mut bench, "flexo.curve", json!({ "path": path }));
            let per_ink = bench.shell.session().flexo_curve();
            assert!(per_ink.is_some_and(|stored| stored.curve.per_ink()));
            stands_or(&bench, "a curve per ink", true);
        }
    }

    /// the number in the section.
    /// Typed and entered it goes out once, a whole one
    /// as an integer, and gives the keys back to the document; what the field shows is always the
    /// value in effect: after a clamped, a refused, an escaped number, a number left by a click on
    /// the page, which runs, after a chord, which runs and is not typed, the typed
    /// number first. The note changed by a zoom step leaves the edit, in a field on a line of two,
    /// Highlight Overprints' Fading, too; a field that is gone takes no chord and
    /// runs nothing.
    #[test]
    fn a_number_in_the_section() {
        let (mut bench, _file) = zoom_bench("amount");
        let pick = |id: &str, on: bool| json!({ "id": id, "on": on });
        run(&mut bench, CHECK_PICK.as_str(), pick(COVERAGE, true));
        ran(&mut bench);
        let typed = |bench: &mut Bench, text: &str| {
            let (_, area) = amount(bench);
            click(bench, area);
            type_text(bench, text);
            assert_eq!(area_text(bench, amount(bench).1), text);
        };
        let entered = |bench: &mut Bench, text: &str| {
            typed(bench, text);
            named(bench, NamedKey::Enter);
            let ran = ran(bench);
            (ran, area_text(bench, amount(bench).1))
        };
        let limit = |percent: i64| {
            let settings = json!({ "percent": percent });
            vec![invocation("meter.limit", settings)]
        };
        let is = |shown: &str| shown.to_string();
        assert_eq!(entered(&mut bench, "280"), (limit(280), is("280")));
        key(&mut bench, Code::PageDown);
        let status = data(&bench).status;
        assert!(status.starts_with("Page 2 of 3"), "status: {status}");
        ran(&mut bench);
        assert_eq!(entered(&mut bench, "0"), (limit(0), is("0")));
        for at in ["clamped", "clamped again, nothing changed"] {
            assert_eq!(entered(&mut bench, "900"), (limit(900), is("500")), "{at}");
        }
        for refused in ["abc", "280.5"] {
            assert_eq!(entered(&mut bench, refused), (vec![], is("500")));
        }

        let left = |bench: &mut Bench, ran_: &[Invocation], at: &str| {
            assert_eq!(ran(bench), ran_, "{at}");
            assert_eq!(area_text(bench, amount(bench).1), "500", "{at}");
        };
        typed(&mut bench, "12");
        named(&mut bench, NamedKey::Escape);
        left(&mut bench, &[], "Escape");
        // the focus leaving takes the typed number as Enter does.
        typed(&mut bench, "12");
        click_at(&mut bench, DOCUMENT);
        assert_eq!(ran(&mut bench), limit(12), "a click on the page");
        assert_eq!(area_text(&bench, amount(&bench).1), "12");
        // a chord takes it first, then runs; the focus stays in the field.
        typed(&mut bench, "13");
        chord(&mut bench, Code::Digit0, "0", primary());
        let fit = Invocation::bare(ZOOM_FIT.as_str());
        assert_eq!(ran(&mut bench), [limit(13), vec![fit]].concat(), "a chord");
        let (_, area) = amount(&bench);
        assert_eq!(area_text(&bench, area), "13");
        assert_eq!(
            bench.harness.focused_widget_id(),
            Some(area),
            "the focus stays"
        );
        // The chord leaves the focus in the field, where a click sets the caret.
        named(&mut bench, NamedKey::Escape);

        for id in [COVERAGE, OVERLAP] {
            run(&mut bench, CHECK_PICK.as_str(), pick(id, true));
            typed(&mut bench, "15");
            let before = quality(&bench);
            run(&mut bench, ZOOM_IN.as_str(), json!({}));
            assert!(quality(&bench) != before, "{id}: the note's resolution");
            let text = area_text(&bench, amount(&bench).1);
            assert_eq!(text, "15", "{id}: the edit stays");
            assert!(takes_open(&bench), "{id}: the field in use takes Primary+O");
            ran(&mut bench);
            run(&mut bench, CHECK_PICK.as_str(), pick(id, false));
            let closed = invocation(CHECK_PICK.as_str(), pick(id, false));
            assert_eq!(
                ran(&mut bench),
                [closed],
                "{id}: a removed field takes nothing"
            );
            assert!(!takes_open(&bench), "{id}: the field is gone");
        }
    }

    /// Tab, or Shift+Tab, then the application's round.
    fn tab(bench: &mut Bench, back: bool) {
        let modifiers = if back {
            Modifiers::SHIFT
        } else {
            Modifiers::empty()
        };
        for state in [KeyState::Down, KeyState::Up] {
            let event = KeyboardEvent {
                state,
                code: Code::Tab,
                key: Logical::Named(NamedKey::Tab),
                modifiers,
                ..KeyboardEvent::default()
            };
            bench.harness.process_text_event(TextEvent::Keyboard(event));
        }
        apply(bench);
    }

    /// Text typed into the focused widget, then the application's round.
    fn typed_in(bench: &mut Bench, text: &str) {
        bench.harness.keyboard_type_chars(text);
        apply(bench);
    }







    #[test]
    fn a_number_left_by_tab() {
        let (mut bench, _file) = zoom_bench("leaving");
        let pick = |id: &str| json!({ "id": id, "on": true });
        run(&mut bench, CHECK_PICK.as_str(), pick(COVERAGE));
        ran(&mut bench);
        let area = |bench: &Bench, at: usize| {
            let line = bench.harness.get_widget_with_id(amounts(bench)[at]);
            line.downcast::<Amount>().expect("an amount").inner().area()
        };
        let focused = |bench: &Bench| bench.harness.focused_widget_id();

        // (a)
        let limit = area(&bench, 0);
        click(&mut bench, limit);
        typed_in(&mut bench, "280,");
        tab(&mut bench, false);
        let limit = invocation("meter.limit", json!({ "percent": 280 }));
        assert_eq!(ran(&mut bench), [limit], "(a)");
        assert_eq!(area_text(&bench, area(&bench, 0)), "280");
        tab(&mut bench, false);
        assert_eq!(focused(&bench), Some(area(&bench, 1)), "(a): in Fading");
        typed_in(&mut bench, "35");
        assert_eq!(area_text(&bench, area(&bench, 1)), "35");
        named(&mut bench, NamedKey::Enter);
        let fading = invocation("coverage.fading", json!({ "percent": 35 }));
        assert_eq!(ran(&mut bench), [fading], "(a): Enter in Fading");

        // (b)
        for text in ["", "280", "abc"] {
            let limit = area(&bench, 0);
            click(&mut bench, limit);
            typed_in(&mut bench, text);
            tab(&mut bench, false);
            assert_eq!(ran(&mut bench), [], "(b) {text:?}");
            assert_eq!(area_text(&bench, area(&bench, 0)), "280", "(b) {text:?}");
        }

        // (c)
        run(&mut bench, CHECK_PICK.as_str(), pick(OVERLAP));
        run(&mut bench, "overlap.add", json!({}));
        run(&mut bench, "overlap.add", json!({}));
        ran(&mut bench);
        let row = |bench: &Bench, at: usize| count_area(bench, counts(bench)[at].0);
        let shown = |bench: &Bench| -> Vec<String> {
            counts(bench).into_iter().map(|(_, text)| text).collect()
        };
        assert_eq!(shown(&bench), ["2", "3"]);
        let number = |from: &str, to: &str| {
            let settings = json!({ "inks": from, "to": to });
            vec![invocation("overlap.number", settings)]
        };
        let first = row(&bench, 0);
        click(&mut bench, first);
        typed_in(&mut bench, "3");
        tab(&mut bench, false);
        assert_eq!(ran(&mut bench), number("2", "3"), "(c): refused");
        assert_eq!(shown(&bench), ["2", "3"]);
        assert_eq!(focused(&bench), Some(row(&bench, 1)), "(c): the second row");
        tab(&mut bench, true);
        assert_eq!(focused(&bench), Some(row(&bench, 0)), "(c): the first row");
        tab(&mut bench, false);
        assert_eq!(
            ran(&mut bench),
            [],
            "(c): the refused number is not said again"
        );
        tab(&mut bench, true);
        let second = row(&bench, 1);
        typed_in(&mut bench, "44");
        tab(&mut bench, false);
        assert_eq!(ran(&mut bench), number("2", "44"), "(c)");
        assert_ne!(row(&bench, 1), second, "(c): the rows made anew");
        assert_eq!(focused(&bench), Some(row(&bench, 1)), "(c): Tab goes on");
        typed_in(&mut bench, "5");
        assert_eq!(shown(&bench), ["44", "5"]);
        let first = row(&bench, 0);
        tab(&mut bench, true);
        assert_eq!(ran(&mut bench), number("3", "5"), "(c): back");
        assert_ne!(row(&bench, 0), first, "(c): the rows made anew");
        assert_eq!(
            focused(&bench),
            Some(row(&bench, 0)),
            "(c): Shift+Tab goes on"
        );

        // (d)
        typed_in(&mut bench, "7");
        let plus = bound(&bench, Part::Sections, "overlap.add", json!({}));
        bench.harness.mouse_move(rect(&bench, plus).center());
        let button = Some(PointerButton::Primary);
        bench.harness.mouse_button_press(button);
        apply(&mut bench);
        bench.harness.mouse_button_release(button);
        apply(&mut bench);
        let add = invocation("overlap.add", json!({}));
        assert_eq!(
            ran(&mut bench),
            [number("44", "7"), vec![add]].concat(),
            "(d)"
        );
        let shown = shown(&bench);
        assert_eq!((shown.len(), shown[0].as_str()), (3, "7"), "(d)");
    }

    /// a press on a control holds its part as shown, and the frame
    /// asks for a round while something waits for it, so that a release off the control, which runs
    /// nothing, leaves nothing stale: a number the press took from its field in the side panel; the
    /// group of the window's mode in the options bar. While nothing waits no round is asked.
    /// Defects: the old number until the next event; a mode's group that never comes.
    #[test]
    fn a_press_dragged_off_leaves_nothing_stale() {
        let (mut bench, _file) = zoom_bench("dragged-off");
        let pick = json!({ "id": OVERLAP, "on": true });
        run(&mut bench, CHECK_PICK.as_str(), pick);
        run(&mut bench, "overlap.add", json!({}));
        let press = |bench: &mut Bench, id: WidgetId| {
            bench.harness.mouse_move(rect(bench, id).center());
            bench
                .harness
                .mouse_button_press(Some(PointerButton::Primary));
            pump(bench);
        };
        // Dragged onto the status line and let go there, which is one round.
        let release = |bench: &mut Bench| {
            let status = bench.harness.get_widget(STATUS_LINE).id();
            bench.harness.mouse_move(rect(bench, status).center());
            bench
                .harness
                .mouse_button_release(Some(PointerButton::Primary));
            pump(bench);
        };
        let now = std::time::Instant::now();
        let wakes = |bench: &Bench| super::wake(&bench.state, now).map(|at| at - now);
        let waits = Some(ifpdf_view_commands::log_rows::EVERY);

        let field = count_area(&bench, counts(&bench)[0].0);
        click(&mut bench, field);
        typed_in(&mut bench, "7");
        let plus = bound(&bench, Part::Sections, "overlap.add", json!({}));
        press(&mut bench, plus);
        assert_eq!(wakes(&bench), waits, "the number waits");
        release(&mut bench);
        assert_eq!(counts(&bench)[0].1, "7");
        assert_eq!((counts(&bench).len(), wakes(&bench)), (1, None));

        let Bound::Run(help) = super::help_run(&data(&bench).help) else {
            panic!("the help's run");
        };
        let help = bound(&bench, Part::Options, &help.id, help.settings);
        press(&mut bench, help);
        assert_eq!(wakes(&bench), None, "nothing waits");
        run(&mut bench, "view.wireframe", json!({ "on": true }));
        let mode = "Wireframe".to_string();
        assert_eq!(wakes(&bench), waits, "the mode's group waits");
        assert!(!labels(&bench, OPTIONS_ROW).contains(&mode), "held");
        release(&mut bench);
        assert!(labels(&bench, OPTIONS_ROW).contains(&mode));
        assert_eq!(wakes(&bench), None);
    }

    /// `test.remove`: a section of one row, which removes the first number of Highlight Overprints.
    struct Remove;

    impl Panel for Remove {
        fn spec(&self) -> PanelSpec {
            PanelSpec::side("test.remove")
        }

        fn content(&self, view: &PanelView<'_>) -> Content {
            let arrangement = view.session().arrangement(view.window());
            let settings = &arrangement.expect("a window").extension_settings;
            let first = settings.get(OVERLAP).map(|kept| &kept["inks"][0]["inks"]);
            Content::List(vec![Content::Row {
                items: vec![Content::Label(plain("Remove the first"))],
                selected: false,
                dimmed: false,
                tooltip: None,
                run: Some(invocation("overlap.remove", json!({ "inks": first }))),
                context: None,
                tree: None,
                hover: None,
            }])
        }
    }

    impl Extension for Remove {
        fn name(&self) -> &'static str {
            "remove"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.panel(Box::new(Remove))?;
            r.texts(Language::ENGLISH, "panel-test-remove = Remove\n")
        }
    }

    /// A section of two buttons, which the first number of Highlight Overprints moves once it is 7:
    /// in `test.turned` Mirror and Next Page change places; in `test.fewer`, of two that go to a
    /// page, the first goes.
    struct Moved(&'static str);

    impl Moved {
        const TURNED: &'static str = "test.turned";
        const FEWER: &'static str = "test.fewer";
    }

    impl Panel for Moved {
        fn spec(&self) -> PanelSpec {
            PanelSpec::side(self.0)
        }

        fn content(&self, view: &PanelView<'_>) -> Content {
            let arrangement = view.session().arrangement(view.window());
            let settings = &arrangement.expect("a window").extension_settings;
            let first = settings.get(OVERLAP).map(|kept| &kept["inks"][0]["inks"]);
            let fewer = self.0 == Moved::FEWER;
            let mut lines = if fewer {
                [1, 2].map(|page| invocation(PAGE_GO.as_str(), json!({ "page": page })))
            } else {
                [MIRROR, PAGE_NEXT].map(|id| invocation(id.as_str(), json!({})))
            }
            .to_vec();
            if first == Some(&json!("7")) {
                lines.reverse();
                lines.truncate(if fewer { 1 } else { 2 });
            }
            let button = |run: Invocation| Content::Button {
                label: plain(&run.id),
                run,
                enabled: true,
            };
            Content::List(lines.into_iter().map(button).collect())
        }
    }

    impl Extension for Moved {
        fn name(&self) -> &'static str {
            "moved"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.panel(Box::new(Moved(Moved::TURNED)))?;
            r.panel(Box::new(Moved(Moved::FEWER)))?;
            let names = "panel-test-turned = Turned\npanel-test-fewer = Fewer\n";
            r.texts(Language::ENGLISH, names)
        }
    }







    #[test]
    fn a_number_left_by_a_row() {
        let file = File::new("rows", &ifpdf_view_document::testing::inks_pdf());
        let run_of = |id: &str, settings| Some(invocation(id, settings));
        let number =
            |from: &str, to: &str| invocation("overlap.number", json!({ "inks": from, "to": to }));
        let remove = |inks: &str| run_of("overlap.remove", json!({ "inks": inks }));
        for (at, pressed, then) in [
            (
                "add",
                run_of("overlap.add", json!({})),
                &["7", "3", "2"][..],
            ),
            ("the row of 3", None, &["7", "3"]),
            ("the number of 3", None, &["7", "3"]),
            ("inks", run_of(INK_ALL.as_str(), json!({})), &["7", "3"]),
            ("remove", remove("2"), &["3"]),
        ] {
            let mut bench = seven_typed(&file);
            let area = |bench: &Bench, at: usize| count_area(bench, counts(bench)[at].0);
            let row = bench.state.bound.iter().find_map(|(_, id, bound)| {
                matches!(bound, Bound::Row { run, .. } if run.is_some() && *run == pressed)
                    .then_some(*id)
            });
            // The words of the row: after its plus, its eye or its number's field.
            let row = rect(&bench, row.unwrap_or(counts(&bench)[1].0));
            let field = at == "the number of 3";
            let place = if field {
                rect(&bench, area(&bench, 1)).center()
            } else {
                Point::new(row.x0 + 60.0, row.center().y)
            };
            bench.harness.mouse_move(place);
            let button = Some(PointerButton::Primary);
            bench.harness.mouse_button_press(button);
            apply(&mut bench);
            bench.harness.mouse_button_release(button);
            apply(&mut bench);

            let runs = if at == "remove" { remove("7") } else { pressed };
            let want: Vec<_> = [number("2", "7")].into_iter().chain(runs).collect();
            assert_eq!(ran(&mut bench), want, "{at}");
            assert_eq!(numbers(&bench), then, "{at}");
            assert_eq!(message(&bench), None, "{at}");
            if field {
                let second = Some(area(&bench, 1));
                assert_eq!(bench.harness.focused_widget_id(), second, "{at}");
                typed_in(&mut bench, "5");
                named(&mut bench, NamedKey::Enter);
                assert_eq!(ran(&mut bench), [number("3", "5")], "{at}: the next");
                assert_eq!(numbers(&bench), ["7", "5"], "{at}: the next");
            }
        }
    }

    /// A window with the numbers 2 and 3 in the list of Highlight Overprints, 7 typed in the field of
    /// 2; nothing run yet.
    fn seven_typed(file: &File) -> Bench {
        let mut bench = bench_with(
            Arc::new(Stub),
            1200,
            1200,
            &[&Remove, &Moved(Moved::TURNED)],
        );
        open(&mut bench, file);
        let pick = json!({ "id": OVERLAP, "on": true });
        run(&mut bench, CHECK_PICK.as_str(), pick);
        run(&mut bench, "overlap.add", json!({}));
        run(&mut bench, "overlap.add", json!({}));
        ran(&mut bench);
        let first = count_area(&bench, counts(&bench)[0].0);
        click(&mut bench, first);
        typed_in(&mut bench, "7");
        bench
    }

    /// A click on a control by the application's round: what the press runs is run before the release.
    fn click_applied(bench: &mut Bench, widget: WidgetId) {
        bench.harness.mouse_move(rect(bench, widget).center());
        for act in [
            TestHarness::mouse_button_press,
            TestHarness::mouse_button_release,
        ] {
            act(&mut bench.harness, Some(PointerButton::Primary));
            apply(bench);
        }
    }

    /// The numbers the list shows.
    fn numbers(bench: &Bench) -> Vec<String> {
        counts(bench).into_iter().map(|(_, text)| text).collect()
    }

    /// The code of the window's message.
    fn message(bench: &Bench) -> Option<&'static str> {
        let view = bench.shell.session().view(bench.window).expect("a view");
        view.message().map(|error| error.code)
    }




    #[test]
    fn a_button_of_a_row_just_renamed() {
        let file = File::new("renamed", &ifpdf_view_document::testing::inks_pdf());
        let of = |inks: &str| json!({ "inks": inks });
        let hide = |inks: &str| json!({ "inks": inks, "on": false });
        let square = |inks: &str| json!({ "id": "overlap.color", "settings": of(inks) });
        let blue = json!({ "inks": "7", "r": 0, "g": 70, "b": 255 });
        for (button, made, acts, then) in [
            (
                "overlap.remove",
                of("2"),
                ("overlap.remove", of("7")),
                &["3"][..],
            ),
            (
                "overlap.show",
                hide("2"),
                ("overlap.show", hide("7")),
                &["7", "3"],
            ),
            (
                MARK_PICKER,
                square("2"),
                ("overlap.color", blue),
                &["7", "3"],
            ),
        ] {
            let mut bench = seven_typed(&file);
            let widget = bound(&bench, Part::Sections, button, made);
            click_applied(&mut bench, widget);
            if button == MARK_PICKER {
                // The ready blue of the picker it opened.
                in_picker(&mut bench, 158.0 + 2.5 * 22.0, 288.0);
                pump(&mut bench);
            }
            let number = invocation("overlap.number", json!({ "inks": "2", "to": "7" }));
            let acts = invocation(acts.0, acts.1);
            assert_eq!(ran(&mut bench), [number, acts], "{button}");
            assert_eq!(numbers(&bench), then, "{button}");
            assert_eq!(message(&bench), None, "{button}");
        }
    }




    #[test]
    fn a_button_whose_place_another_takes() {
        let file = File::new("moved", &ifpdf_view_document::testing::inks_pdf());
        for (id, settings) in [(MIRROR, json!({})), (PAGE_GO, json!({ "page": 1 }))] {
            let mut bench = seven_typed(&file);
            let button = bound(&bench, Part::Sections, id.as_str(), settings.clone());
            click_applied(&mut bench, button);
            let number = invocation("overlap.number", json!({ "inks": "2", "to": "7" }));
            let pressed = invocation(id.as_str(), settings);
            assert_eq!(ran(&mut bench), [number, pressed]);
        }
    }

    /// The navigator folded, its room given to the inks.
    fn fold_navigator(bench: &mut Bench) {
        let fold = json!({ "id": ifpdf_view_commands::NAVIGATOR, "folded": true });
        run(bench, ifpdf_view_commands::SECTION_FOLD.as_str(), fold);
    }

    /// The navigator's picture and its slider.
    fn navigator(bench: &Bench) -> [WidgetId; 2] {
        let bound = bench.state.bound.iter();
        let found = bound.filter(|(_, _, bound)| *bound == Bound::Navigate);
        let found: Vec<_> = found.map(|(_, widget, _)| *widget).collect();
        found.try_into().expect("the picture and the slider")
    }

    /// The middle of the window and the view's scale, shown points.
    fn middle(bench: &Bench) -> (Point, f64) {
        let view = bench.shell.session().view(bench.window).expect("a view");
        let (area, [x, y]) = (view.area(), view.origin());
        let at = Point::new(area.width / 2.0 - x, area.height / 2.0 - y);
        ((at.to_vec2() / view.scale()).to_point(), view.scale())
    }

    /// The navigator's pixels of a shown point: the page is as high as the box less 12.
    fn per_point(bench: &Bench) -> f64 {
        let sections = data(bench).sections;
        let drawn = sections.iter().find_map(|section| match &section.content {
            Content::List(items) => items.iter().find_map(|item| match item {
                Content::Navigator(drawn) => drawn.sides,
                _ => None,
            }),
            _ => None,
        });
        let [_, height] = drawn.expect("the page's sides");
        (rect(bench, navigator(bench)[0]).height() - 12.0) / height
    }

    /// The ids of the commands run since the last call.
    fn ids(bench: &mut Bench) -> Vec<String> {
        ran(bench).into_iter().map(|run| run.id).collect()
    }

    /// the frame dragged past the page's edge and back is under the pointer by the
    /// point it was taken at; a click and a drawn rectangle each run their one command, the
    /// rectangle with the whole page in the window too.
    #[test]
    fn the_navigator_moves_the_window() {
        let (mut bench, _file) = inks_bench(1200, 750);
        run(&mut bench, ZOOM_SET.as_str(), json!({ "scale": 64.0 }));
        let picture = navigator(&bench)[0];
        let box_ = rect(&bench, picture);
        let per = per_point(&bench);
        let (from, _) = middle(&bench);

        // The page's middle is the window's and the box's: the frame is there, drawn 8 × 8, for
        // the window's own part is less here, and taken within 16 × 16.
        let area = (bench.shell.session().view(bench.window).expect("a view")).area();
        assert!(area.width.max(area.height) / 64.0 * per < 8.0, "{area:?}");
        let taken = box_.center() + Vec2::new(6.0, 5.0);
        bench.harness.mouse_move(taken);
        (bench.harness).mouse_button_press(Some(PointerButton::Primary));
        let mut seen = Vec::new();
        for (x, y) in [
            (10.0, 10.0),
            (60.0, 30.0),
            (200.0, 90.0),
            (120.0, 90.0),
            (40.0, 30.0),
            (20.0, -15.0),
        ] {
            bench.harness.mouse_move(taken + Vec2::new(x, y));
            pump(&mut bench);
            seen.push(middle(&bench).0);
        }
        assert_eq!(seen[2], seen[3], "at the page's corner it stops");
        let off = (seen[5] - from) * per - Vec2::new(20.0, -15.0);
        assert!(off.hypot() < 1.0, "under the pointer again: {off:?} off");
        assert_eq!(navigator(&bench)[0], picture, "the same widget");
        ids(&mut bench);
        (bench.harness).mouse_button_release(Some(PointerButton::Primary));
        pump(&mut bench);
        assert_eq!(ids(&mut bench), [""; 0], "the release moves nothing");

        // A click, then a rectangle outside the frame.
        let at = box_.center() + Vec2::new(-30.0, -40.0);
        drag_to(&mut bench, at, at, true);
        assert_eq!(ids(&mut bench), ["view.pan"]);
        let off = (middle(&bench).0 - from) * per - Vec2::new(-30.0, -40.0);
        assert!(off.hypot() < 1.0, "the place clicked: {off:?} off");
        let corner = box_.center() + Vec2::new(-10.0, 10.0);
        for scale in ["64", "Fit"] {
            if scale == "Fit" {
                run(&mut bench, ZOOM_FIT.as_str(), json!({}));
            }
            ids(&mut bench);
            drag_to(&mut bench, corner, corner + Vec2::new(30.0, 20.0), true);
            assert_eq!(ids(&mut bench), ["view.zoom.rect"], "from {scale}");
            let (now, _) = middle(&bench);
            let off = (now - from) * per - Vec2::new(5.0, 20.0);
            assert!(off.hypot() < 1.0, "from {scale}: {off:?} off its middle");
        }
    }

    /// the slider dragged, the keys stay with the document.
    #[test]
    fn the_slider_takes_no_focus() {
        let (mut bench, _file) = zoom_bench("slider");
        let slider = navigator(&bench)[1];
        let at = rect(&bench, slider);
        let (y, middle_x) = (at.center().y, at.center().x);
        drag_to(
            &mut bench,
            Point::new(middle_x, y),
            Point::new(at.x1, y),
            true,
        );
        assert_eq!(field_text(&bench), "6400 %", "the right end is the limit");
        key(&mut bench, Code::PageDown);
        let view = bench.shell.session().view(bench.window).expect("a view");
        assert_eq!(view.page(), 2, "the next page");
        assert_eq!(navigator(&bench)[1], slider, "the same widget");
        drag_to(
            &mut bench,
            Point::new(middle_x, y),
            Point::new(at.x0, y),
            true,
        );
        let view = bench.shell.session().view(bench.window).expect("a view");
        assert_eq!(view.zoom(), Zoom::Fit, "the left end");
    }

    /// the wheel turned over the panel goes on scrolling it when it brings the
    /// navigator under the still pointer; once the pointer has moved in it, it zooms.
    #[test]
    fn the_wheel_zooms_once_the_pointer_moved() {
        let (mut bench, _file) = inks_bench(1200, 420);
        run(&mut bench, ZOOM_SET.as_str(), json!({ "scale": 8.0 }));
        let top = |bench: &Bench| rect(bench, navigator(bench)[0]);
        let first = top(&bench);
        bench.harness.mouse_move(first.center());
        let wheel = |bench: &mut Bench, y: f64| {
            bench.harness.mouse_wheel(Vec2::new(0.0, y));
            pump(bench);
        };
        wheel(&mut bench, -10_000.0);
        assert!(
            top(&bench).y1 < first.center().y,
            "another section under it"
        );
        for _ in 0..30 {
            wheel(&mut bench, 30.0);
        }
        assert_eq!(top(&bench), first, "the navigator under it");
        assert_eq!(middle(&bench).1, 8.0, "the zoom stays");

        bench
            .harness
            .mouse_move(first.center() + Vec2::new(4.0, 0.0));
        wheel(&mut bench, 40.0);
        let near = middle(&bench).1;
        assert!(near > 8.0, "up is in");
        wheel(&mut bench, -80.0);
        let used = middle(&bench).1;
        assert!(used < near, "down is out");
        assert_eq!(top(&bench), first, "the panel stands");

        // Used and left for the section under it: what comes under the pointer later has not
        // been moved in.
        let under = Point::new(first.center().x, first.y1 + 80.0);
        bench.harness.mouse_move(under);
        wheel(&mut bench, -10_000.0);
        bench.harness.mouse_move(first.center());
        for _ in 0..30 {
            wheel(&mut bench, 30.0);
        }
        assert_eq!(top(&bench), first, "the navigator under it again");
        assert_eq!(middle(&bench).1, used, "the zoom stays after a use");
    }

    /// no thin line of the page is lost in the navigator: twenty rules 3 pixels
    /// thick on a page of 861 × 1217, drawn 126 high.
    #[test]
    fn the_navigator_keeps_every_rule() {
        use crate::widgets::navigator::NavigatorView;
        use ifpdf_view_commands::Navigator;
        use ifpdf_view_drawing::{OVERVIEW, Region, ViewImage, overview};
        let (width, height) = (861, 1217);
        let region = Region {
            x: 0,
            y: 0,
            width,
            height,
        };
        let mut page = ViewImage::new(
            1,
            72,
            ifpdf_view_drawing::Field::page((width, height)),
            region,
        );
        let rules: Vec<usize> = (0..20).map(|rule| 17 + 59 * rule).collect();
        for first in &rules {
            let row = width as usize * 4;
            for pixel in page.rgba[first * row..(first + 3) * row]
                .as_chunks_mut::<4>()
                .0
            {
                *pixel = [0, 0, 0, 255];
            }
        }
        let drawn = Navigator {
            picture: Some(Arc::new(overview(&page, OVERVIEW))),
            sides: Some([f64::from(width), f64::from(height)]),
            paper: [255; 3],
            ..Navigator::default()
        };
        let mut params = TestHarnessParams::default();
        params.window_size = (260, 138).into();
        let view =
            masonry::core::NewWidget::new(NavigatorView::new(drawn, "Navigator".to_string()));
        let mut harness = TestHarness::create_with(default_property_set(), view, params);
        let shot = harness.render();
        for first in rules {
            let middle = 6.0 + (first as f64 + 1.5) / f64::from(height) * 126.0;
            let row = middle as u32;
            let darkest = (row - 1..=row + 1)
                .map(|y| shot.get_pixel(130, y).0[0])
                .min();
            assert!(
                darkest <= Some(255 - 30),
                "the rule at {first}: {darkest:?}"
            );
        }
    }



    #[test]
    fn the_navigator_deep() {
        let (mut bench, _file) = inks_bench(1200, 750);
        run(&mut bench, "view.turn.clockwise", json!({}));
        run(&mut bench, MIRROR.as_str(), json!({}));
        let pick = json!({ "id": COVERAGE, "on": true });
        run(&mut bench, CHECK_PICK.as_str(), pick);
        run(&mut bench, ZOOM_SET.as_str(), json!({ "scale": 60.0 }));
        let at = rect(&bench, navigator(&bench)[0]).center();
        let (from, to) = (at + Vec2::new(-60.0, -35.0), at + Vec2::new(-15.0, 10.0));
        drag_to(&mut bench, from, to, false);
        assert_render_snapshot!(bench.harness, "navigator_1_deep");
    }


    struct More;

    struct Stand(&'static str, CheckGroup);

    impl Check for Stand {
        fn spec(&self) -> CheckSpec {
            CheckSpec {
                id: self.0,
                group: self.1,
                icon: Icon("M4 4H20V20H4Z"),
            }
        }

        fn settings(&self, _: &PanelView<'_>) -> Vec<Content> {
            Vec::new()
        }

        fn status(&self, _: &PanelView<'_>) -> Text {
            plain(self.0)
        }
    }

    impl Extension for More {
        fn name(&self) -> &'static str {
            "more"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            use CheckGroup::{Find, Simulate};
            for (id, group) in [("test.a", Simulate), ("test.b", Find)] {
                r.check(Arc::new(Stand(id, group)))?;
            }
            Ok(())
        }
    }

    /// five tools that find, three that simulate and
    /// Simulate Seamless Print joined to them, 4 apart, 14 between the groups with a hairline in the
    /// middle: in one row at 420 wide; at 320 the joined groups start a row of their own, no
    /// hairline at a row's start; the settings under the last row. One group alone has no
    /// hairline; in a palette of its own 120 wide, the joined groups wider than it wrap button by
    /// button.
    #[test]
    fn the_palette_wraps() {
        let icons = |bench: &Bench| -> Vec<Rect> {
            (bench.state.bound.iter())
                .filter_map(|(part, widget, bound)| match bound {
                    Bound::Run(run)
                        if *part == Part::Sections
                            && (run.id == CHECK_PICK.as_str() || run.id == "repeat.on") =>
                    {
                        Some(rect(bench, *widget))
                    }
                    _ => None,
                })
                .collect()
        };
        // The places 7 after the icons' right edges where a hairline stands; none past the edge.
        fn lines<W: Widget>(harness: &mut TestHarness<W>, icons: &[Rect]) -> Vec<bool> {
            let drawn = harness.render();
            let at = |icon: &Rect| (icon.x1 as u32 + 7, icon.center().y as u32);
            let lined = |(x, y)| {
                drawn
                    .get_pixel_checked(x, y)
                    .map(|pixel| pixel.0[..3] == [0x4a; 3])
            };
            (icons.iter())
                .map(|icon| lined(at(icon)) == Some(true))
                .collect()
        }
        let mut bench = bench_with(Arc::new(Stub), 1200, 750, &[&More]);
        let pick = json!({ "id": COVERAGE, "on": true });
        run(&mut bench, CHECK_PICK.as_str(), pick);
        let find = [0.0, 36.0, 72.0, 108.0, 144.0].map(|x| (x, 0.0));
        let joined = |x: f64, y: f64| [(x, y), (x + 36.0, y), (x + 72.0, y), (x + 118.0, y)];
        for (width, simulate, expected) in [
            (420.0, joined(190.0, 0.0), [true, true]),
            (320.0, joined(0.0, 36.0), [false, true]),
        ] {
            let place = json!({ "place": "side", "width": width });
            run(&mut bench, WINDOW_WIDTH.as_str(), place);
            let icons = icons(&bench);
            let first = icons[0].origin();
            let places: Vec<Rect> = (find.iter().chain(&simulate))
                .map(|&(x, y)| Rect::from_origin_size(first + Vec2::new(x, y), (32.0, 32.0)))
                .collect();
            assert_eq!(icons, places, "the panel {width} wide");
            let lined = lines(&mut bench.harness, &[icons[4], icons[7]]);
            assert_eq!(lined, expected, "{width}: the hairlines");
            let limit = rect(&bench, amounts(&bench)[0]).y0;
            assert_eq!(limit, places[8].y1 + 10.0, "the settings under the icons");
        }


        let sections = data(&bench).sections;
        let quality = sections.iter().find(|section| section.id == QUALITY);
        let Some(Content::List(items)) = quality.map(|section| &section.content) else {
            panic!("the section's lines: {quality:?}");
        };
        let Some(Content::Palette(groups)) = items.first() else {
            panic!("the icons: {items:?}");
        };
        let alone = |shown: usize, width: u32| {
            let palette = Content::Palette(groups[..shown].to_vec());
            let palette =
                crate::content::build(bench.shell.texts(), &palette, false, &mut Vec::new());
            let palette = masonry::core::NewWidget::new(masonry::widgets::SizedBox::new(palette));
            let mut params = TestHarnessParams::default();
            params.window_size = (width, 120).into();
            TestHarness::create_with(default_property_set(), palette, params)
        };
        for (shown, lined) in [(2, true), (1, false)] {
            let mut harness = alone(shown, 320);
            // The five icons that find are 176 wide, the hairline in the middle of the next 14.
            let drawn = harness.render().get_pixel(183, 16).0;
            let hairline = drawn[..3] == [0x4a, 0x4a, 0x4a];
            assert_eq!(hairline, lined, "{shown} groups");
        }
        // Four; one, a line, two; one, a line, Seamless: the groups joined, 150 wide, are wider
        // than a row and wrap as the others.
        let mut harness = alone(3, 140);
        let palette = harness.root_widget().children()[0];
        let buttons: Vec<Rect> = (palette.children().iter())
            .map(|button| {
                let at = button.ctx().window_transform();
                at.transform_rect_bbox(button.ctx().border_box())
            })
            .collect();
        let rows = [(0.0, 0.0), (36.0, 0.0), (72.0, 0.0), (108.0, 0.0)]
            .into_iter()
            .chain([(0.0, 36.0), (46.0, 36.0), (82.0, 36.0)])
            .chain([(0.0, 72.0), (46.0, 72.0)]);
        let places: Vec<Rect> = rows
            .map(|(x, y)| {
                Rect::from_origin_size(buttons[0].origin() + Vec2::new(x, y), (32.0, 32.0))
            })
            .collect();
        assert_eq!(buttons, places, "140 wide");
        let lined = lines(&mut harness, &buttons);
        let expected = [false, false, false, false, true, false, false, true, false];
        assert_eq!(lined, expected, "140 wide: the hairlines");
    }

    /// `test.meters`: a section of `ROWS` rows in one `Content::Sortable`, each a name and a meter
    /// whose text follows the shared counter; then a Total row with a long name and a held area's
    /// covered area, and a note.
    struct Meters(Arc<AtomicUsize>);

    const ROWS: usize = 68;

    const TOTAL: [&str; 3] = ["Total ink coverage, mean", "130.97 mm²", "200.0 %"];

    fn moved(_: &str, _: usize) -> Invocation {
        count()
    }

    impl Panel for Meters {
        fn spec(&self) -> PanelSpec {
            PanelSpec::side("test.meters")
        }

        fn content(&self, _: &PanelView<'_>) -> Content {
            let g = self.0.load(Ordering::SeqCst);
            let inks: Vec<Content> = (0..ROWS)
                .map(|i| Content::Row {
                    items: vec![
                        Content::Label(plain(&format!("Spot {i}"))),
                        Content::Meter {
                            text: plain(&format!("{}.{}", (i + g) % 100, g % 10)),
                            area: None,
                        },
                    ],
                    selected: false,
                    dimmed: false,
                    tooltip: None,
                    run: Some(count()),
                    context: None,
                    tree: None,
                    hover: None,
                })
                .collect();
            let [name, area, text] = TOTAL;
            Content::List(vec![
                Content::Sortable {
                    rows: inks,
                    keys: (0..ROWS).map(|i| format!("Spot {i}")).collect(),
                    run: moved,
                },
                Content::Row {
                    items: vec![
                        Content::Label(plain(name)),
                        Content::Meter {
                            text: plain(text),
                            area: Some(plain(area)),
                        },
                    ],
                    selected: false,
                    dimmed: false,
                    tooltip: None,
                    run: None,
                    context: None,
                    tree: None,
                    hover: None,
                },
                Content::Note(plain(&format!("Pointer {g}, {g} mm"))),
            ])
        }
    }

    struct Metering(Arc<AtomicUsize>);

    impl Extension for Metering {
        fn name(&self) -> &'static str {
            "metering"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.panel(Box::new(Meters(self.0.clone())))?;
            r.texts(Language::ENGLISH, "panel-test-meters = Meters\n")
        }
    }

    /// What [`Choices`] shows: the option chosen in each of its three choices, whether a line stands
    /// between the two of the panel, how many rows with a long title each has besides.
    #[derive(Default)]
    struct Chosen {
        at: [usize; 3],
        line: bool,
        long: usize,
    }

    /// `test.choose` picks an option of a choice from a list; that of the second also brings a line
    /// above it. The first two stand in the section `test.choices`, the second far under the fold,
    /// the third in the options bar of the tool `test.choosing`.
    struct Choices(Arc<std::sync::Mutex<Chosen>>);

    impl Choices {
        const NAMES: [&'static str; 3] = ["Small", "Middle", "Large"];
        const LONG: &'static str = "The size of the sheet the press takes, its edges cut off";

        fn run(which: usize, at: usize) -> Invocation {
            let settings = json!({ "dx": which, "dy": at });
            invocation("test.choose", settings)
        }

        fn choice(&self, which: usize) -> Content {
            let option = |(at, name): (usize, &str)| PickOption {
                name: plain(name),
                note: plain(""),
                enabled: true,
                run: Self::run(which, at),
            };
            let kept = self.0.lock().expect("whole");
            let long = std::iter::repeat_n(Self::LONG, kept.long);
            Content::Pick {
                label: plain("Size"),
                options: (Self::NAMES.into_iter().chain(long).enumerate())
                    .map(option)
                    .collect(),
                chosen: kept.at[which],
            }
        }
    }

    impl Command for Choices {
        /// Two numbers: the choice and the option.
        type Settings = PanSettings;
        type Output = NoOutput;

        fn spec(&self) -> Spec {
            Spec::new(CommandId::new("test.choose"))
        }

        fn run(&self, _: &mut RunContext<'_>, run: Self::Settings) -> Result<NoOutput, Error> {
            let mut chosen = self.0.lock().expect("whole");
            let [which, at] = [run.dx, run.dy].map(|number| number as usize);
            chosen.at[which] = at;
            chosen.line |= which == 1;
            Ok(NoOutput {})
        }
    }

    impl Panel for Choices {
        fn spec(&self) -> PanelSpec {
            PanelSpec::side("test.choices")
        }

        fn content(&self, _: &PanelView<'_>) -> Content {
            let line = self.0.lock().expect("whole").line;
            let mut items = vec![self.choice(0)];
            items.extend(line.then(|| Content::Label(plain("Working"))));
            items.extend((0..30).map(|n| Content::Label(plain(&format!("Line {n}")))));
            items.push(self.choice(1));
            items.extend((0..30).map(|n| Content::Label(plain(&format!("Below {n}")))));
            Content::List(items)
        }
    }

    impl Tool for Choices {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                id: "test.choosing",
                chord: None,
                icon: Icon("M5 5H19V19H5Z"),
                toolbar: None,
                shape: ifpdf_view_commands::PointerShape::default(),
            }
        }

        fn pointer(&mut self, _: &mut ToolContext<'_>, _: &PointerEvent) -> Reply {
            Reply::Ignored
        }

        fn options(&self, _: &ToolView<'_>) -> Option<Content> {
            Some(Content::List(vec![self.choice(2)]))
        }
    }

    impl Extension for Choices {
        fn name(&self) -> &'static str {
            "choices"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            let kept = Arc::clone(&self.0);
            r.command(Choices(Arc::clone(&kept)))?;
            r.panel(Box::new(Choices(Arc::clone(&kept))))?;
            r.tool(Box::new(move || Box::new(Choices(Arc::clone(&kept)))))?;
            r.texts(
                Language::ENGLISH,
                "command-test-choose = Choose\npanel-test-choices = Choices\n\
                 tool-test-choosing = Choosing\n",
            )
        }
    }

    /// A window with [`Choices`], a file open and its tool in hand.
    fn choices_bench(name: &str) -> (Bench, File, Arc<std::sync::Mutex<Chosen>>) {
        let file = File::new(name, &three_pages());
        let kept = Arc::<std::sync::Mutex<Chosen>>::default();
        let choices = Choices(Arc::clone(&kept));
        let mut bench = bench_with(Arc::new(Stub), 1200, 750, &[&choices]);
        open(&mut bench, &file);
        let pick = json!({ "id": "test.choosing" });
        run(&mut bench, TOOL_PICK.as_str(), pick);
        ran(&mut bench);
        (bench, file, kept)
    }

    /// `test.marking`: a tool with a field that has a list without places, its mark of focus the
    /// flag's.
    struct Marking(Arc<std::sync::atomic::AtomicBool>);

    impl Marking {
        fn row(at: usize) -> Invocation {
            Choices::run(2, at)
        }
    }

    impl Tool for Marking {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                id: "test.marking",
                chord: None,
                icon: Icon("M5 5H19V19H5Z"),
                toolbar: None,
                shape: ifpdf_view_commands::PointerShape::default(),
            }
        }

        fn pointer(&mut self, _: &mut ToolContext<'_>, _: &PointerEvent) -> Reply {
            Reply::Ignored
        }

        fn options(&self, _: &ToolView<'_>) -> Option<Content> {
            let row = |at: usize| ifpdf_view_commands::EntryRow {
                label: plain(Choices::NAMES[at]),
                note: None,
                chosen: false,
                run: Self::row(at),
            };
            Some(Content::List(vec![Content::Entry {
                label: plain("Size"),
                list: plain("Sizes"),
                value: plain("Middle"),
                takes: ifpdf_view_commands::Takes::Words,
                rows: vec![(0..Choices::NAMES.len()).map(row).collect()],
                tabs: None,
                run: count(),
                key: "size".to_string(),
                wide: false,
                entered: None,
                focus: self.0.load(Ordering::SeqCst),
            }]))
        }
    }

    impl Extension for Marking {
        fn name(&self) -> &'static str {
            "marking"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            let mark = Arc::clone(&self.0);
            r.tool(Box::new(move || Box::new(Marking(Arc::clone(&mark)))))?;
            r.texts(Language::ENGLISH, "tool-test-marking = Marking\n")
        }
    }

    /// a tool that changes only the mark of focus of its field changes nothing in
    /// its bar: the open list stays with the row the keys marked, and a text half typed stays.
    /// Defects: the bar made anew; the list closed as one whose rows changed.
    #[test]
    fn a_mark_of_focus_leaves_the_bar_as_it_is() {
        let file = File::new("marking", &three_pages());
        let mark = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let choices = Choices(Arc::default());
        let marking = Marking(Arc::clone(&mark));
        let mut bench = bench_with(Arc::new(Stub), 1200, 750, &[&choices, &marking]);
        open(&mut bench, &file);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "test.marking" }),
        );
        ran(&mut bench);
        let field = |bench: &Bench| {
            let mut bound = bench.state.bound.iter();
            let entry = bound.find(|(part, _, bound)| {
                *part == Part::Options && matches!(bound, Bound::Entry { .. })
            });
            entry.expect("the field").1
        };
        let list = |bench: &Bench, id: WidgetId| {
            let field = bench.harness.get_widget_with_id(id);
            field
                .downcast::<ZoomField>()
                .expect("a field")
                .inner()
                .list()
        };
        let turn_over = |bench: &mut Bench| {
            mark.fetch_xor(true, Ordering::SeqCst);
            pump(bench);
        };
        let id = field(&bench);
        let place = rect(&bench, id);
        click_at(&mut bench, (place.x1 - 10.0, place.center().y));
        let open = list(&bench, id);
        assert!(open.is_some(), "the list opens");
        key(&mut bench, Code::ArrowDown);
        key(&mut bench, Code::ArrowDown);
        turn_over(&mut bench);
        assert_eq!(field(&bench), id, "the same field");
        assert_eq!(list(&bench, id), open, "the same list, open");
        key(&mut bench, Code::Enter);
        assert_eq!(ran(&mut bench), [Marking::row(1)]);

        let area = bench.harness.get_widget_with_id(id);
        let area = area
            .downcast::<ZoomField>()
            .expect("a field")
            .inner()
            .area();
        click_at(&mut bench, (place.x0 + 10.0, place.center().y));
        typed_in(&mut bench, "La");
        let typed = area_text(&bench, area);
        assert!(typed.contains("La"), "{typed}");
        turn_over(&mut bench);
        assert_eq!(field(&bench), id, "the same field");
        assert_eq!(area_text(&bench, area), typed);
    }

    /// The choice from a list whose rows pick for `which`.
    fn choice(bench: &Bench, which: usize) -> WidgetId {
        let picks = |id: WidgetId| {
            let field = bench.harness.get_widget_with_id(id);
            let field = field.downcast::<ZoomField>().expect("a choice");
            let mut rows = field.inner().listed().into_iter();
            rows.any(|(_, run)| run == Choices::run(which, 0))
        };
        let mut bound = (bench.state.bound.iter()).filter(|(_, _, bound)| *bound == Bound::Pick);
        let found = bound.find(|(_, id, _)| picks(*id));
        found.expect("the choice").1
    }

    /// What a screen reader hears of a choice: its value, and whether its list is open.
    fn heard(bench: &mut Bench, id: WidgetId) -> (String, bool) {
        testing::acme::heard(&mut bench.harness, id)
    }

    /// Tab until the choice has the focus.
    fn tab_to(bench: &mut Bench, id: WidgetId) {
        for _ in 0..200 {
            if bench.harness.focused_widget_id() == Some(id) {
                return;
            }
            tab(bench, false);
        }
        panic!("Tab never comes to the choice");
    }

    /// Space pressed; whether it went on to the document, past the widgets.
    fn space(bench: &mut Bench) -> bool {
        let mut went = false;
        for state in [KeyState::Down, KeyState::Up] {
            let event = KeyboardEvent {
                state,
                code: Code::Space,
                key: Logical::Character(" ".into()),
                ..KeyboardEvent::default()
            };
            bench.harness.process_text_event(TextEvent::Keyboard(event));
            while bench.harness.pop_root_text_event().is_some() {
                went = true;
            }
        }
        pump(bench);
        went
    }

    /// Whether the side panel shows the widget wholly.
    fn in_side(bench: &Bench, id: WidgetId) -> bool {
        let side = rect(bench, bench.harness.get_widget(SIDE_SCROLL).id());
        side.inflate(0.01, 0.01).contains_rect(rect(bench, id))
    }







    #[test]
    fn a_choice_of_a_panel_by_the_keys() {
        let (mut bench, _file, kept) = choices_bench("choice-keys");
        assert!(!in_side(&bench, choice(&bench, 1)), "under the fold");
        for which in [2, 0, 1] {
            let id = choice(&bench, which);
            tab_to(&mut bench, id);
            assert!(which == 2 || in_side(&bench, id), "{which}: in view");
            assert!(!space(&mut bench), "{which}: the choice takes Space");
            assert_eq!(heard(&mut bench, id), ("Small".to_string(), true));
            named(&mut bench, NamedKey::ArrowDown);
            assert_eq!(heard(&mut bench, id), ("Middle".to_string(), true));
            named(&mut bench, NamedKey::Enter);
            assert_eq!(ran(&mut bench), [Choices::run(which, 1)]);
            let now = choice(&bench, which);
            // The options bar is made anew at every change, the section as the line comes.
            assert_eq!(now == id, which == 0, "{which}: in place");
            assert_eq!(bench.harness.focused_widget_id(), Some(now), "{which}");
            assert_eq!(heard(&mut bench, now), ("Middle".to_string(), false));
        }

        let top = |bench: &Bench| rect(bench, bench.harness.get_widget(SIDE).id()).y0;
        let side = rect(&bench, bench.harness.get_widget(SIDE_SCROLL).id());
        bench.harness.mouse_move(side.center());
        let before = top(&bench);
        bench.harness.mouse_wheel(Vec2::new(0.0, 300.0));
        pump(&mut bench);
        let wheeled = top(&bench);
        assert!(wheeled > before + 200.0, "the wheel's: {before} {wheeled}");
        let with_line = choice(&bench, 1);
        assert!(!in_side(&bench, with_line), "wheeled away");
        kept.lock().expect("whole").line = false;
        pump(&mut bench);
        let now = choice(&bench, 1);
        assert_ne!(now, with_line, "made anew as the line went");
        assert_eq!(
            bench.harness.focused_widget_id(),
            Some(now),
            "the line went"
        );
        assert_eq!(top(&bench), wheeled, "nothing scrolls");

        named(&mut bench, NamedKey::Escape);
        assert_eq!(bench.harness.focused_widget_id(), None);
        assert!(space(&mut bench), "Space is the document's");
    }




    #[test]
    fn a_choice_opened_by_the_pointer_leaves_the_keys() {
        let (mut bench, _file, _) = choices_bench("choice-pointer");
        let side = rect(&bench, bench.harness.get_widget(SIDE_SCROLL).id()).center();
        bench.harness.mouse_move(side);
        let by = side.y - rect(&bench, choice(&bench, 0)).y0;
        bench.harness.mouse_wheel(Vec2::new(0.0, by));
        for way in ["a row", "Enter", "Escape", "the arrow"] {
            let id = choice(&bench, 0);
            click(&mut bench, id);
            assert!(heard(&mut bench, id).1, "{way}: open");
            let mut picks = Vec::new();
            match way {
                "a row" => {
                    let field = bench.harness.get_widget_with_id(id);
                    let field = field.downcast::<ZoomField>().expect("a choice");
                    let list = list_box(&bench, field.inner().list().expect("the list"));
                    // The list's inset of 4, then rows of 24.
                    let row = Point::new(list.center().x, list.y0 + 4.0 + 24.0 * 2.5);
                    press_at(&mut bench, row, PointerButton::Primary, false);
                    picks.push(Choices::run(0, 2));
                }
                "Enter" => {
                    named(&mut bench, NamedKey::ArrowUp);
                    named(&mut bench, NamedKey::Enter);
                    picks.push(Choices::run(0, 1));
                }
                "Escape" => named(&mut bench, NamedKey::Escape),
                _ => click(&mut bench, id),
            }
            assert_eq!(ran(&mut bench), picks, "{way}");
            let id = choice(&bench, 0);
            assert!(!heard(&mut bench, id).1, "{way}: closed");
            assert_eq!(bench.harness.focused_widget_id(), None, "{way}");
            assert!(space(&mut bench), "{way}: Space is the document's");
        }
    }




    #[test]
    fn a_screen_reader_opens_a_choice_under_the_fold() {
        let (mut bench, _file, _) = choices_bench("choice-reader");
        let id = choice(&bench, 1);
        let side = rect(&bench, bench.harness.get_widget(SIDE_SCROLL).id());
        bench.harness.mouse_move(side.center());
        let by = side.y1 - 12.0 - rect(&bench, id).y0;
        bench.harness.mouse_wheel(Vec2::new(0.0, by));
        pump(&mut bench);
        let field = rect(&bench, id);
        assert!(field.y0 < side.y1 && side.y1 < field.y1, "partly: {field}");
        testing::acme::ask(&mut bench.harness, id, masonry::accesskit::Action::Expand);
        pump(&mut bench);
        assert!(in_side(&bench, id), "in view");
        assert_eq!(heard(&mut bench, id), ("Small".to_string(), true));
        let field = bench.harness.get_widget_with_id(id);
        let field = field.downcast::<ZoomField>().expect("a choice");
        let list = list_box(&bench, field.inner().list().expect("the list"));
        // At the panel's lower edge the room is over the field.
        assert!((list.y1 - rect(&bench, id).y0).abs() <= 0.5, "over it");
        named(&mut bench, NamedKey::ArrowDown);
        assert_eq!(heard(&mut bench, id), ("Middle".to_string(), true));
    }

    /// the list of a choice in the side panel, wider than what is right of its
    /// field, stands whole 4 inside the window: under the field, over it by the lower edge; where
    /// neither side holds it, it takes the larger one and is scrolled to the marked row. Defect: a
    /// list cut at an edge, the keys walking through rows out of sight.
    #[test]
    fn a_list_stays_inside_the_window() {
        // The window's height, the long rows, the option chosen; how far down the field stands.
        let cases = [
            ("under", 750.0, 1, 0, 0.3),
            ("over", 750.0, 1, 0, 1.0),
            ("scrolled", 300.0, 9, 11, 1.0),
        ];
        for (way, height, long, chosen, down) in cases {
            let file = File::new(&format!("list-{way}"), &three_pages());
            let kept = Arc::<std::sync::Mutex<Chosen>>::default();
            {
                let mut kept = kept.lock().expect("whole");
                (kept.long, kept.at[1]) = (long, chosen);
            }
            let choices = Choices(kept);
            let mut bench = bench_with(Arc::new(Stub), 1200, height as u32, &[&choices]);
            open(&mut bench, &file);
            let id = choice(&bench, 1);
            let side = rect(&bench, bench.harness.get_widget(SIDE_SCROLL).id());
            bench.harness.mouse_move(side.center());
            let at = side.y0 + down * (side.height() - rect(&bench, id).height());
            let by = at - rect(&bench, id).y0;
            bench.harness.mouse_wheel(Vec2::new(0.0, by));
            pump(&mut bench);
            assert!(in_side(&bench, id), "{way}: the field in view");
            click(&mut bench, id);

            let field = bench.harness.get_widget_with_id(id);
            let field = field.downcast::<ZoomField>().expect("a choice");
            let list = field.inner().list().expect("the list");
            let (shown, field) = (list_box(&bench, list), rect(&bench, id));
            assert!(shown.width() > 300.0, "{way}: wider than the panel");
            let window = Rect::new(4.0, 4.0, 1200.0 - 4.0, height - 4.0);
            assert!(
                window.inflate(0.01, 0.01).contains_rect(shown),
                "{way}: {shown}"
            );
            let whole = 8.0 + 24.0 * (3 + long) as f64;
            let edge = |a: f64, b: f64| (a - b).abs() <= 0.5;
            match way {
                "under" => {
                    assert!(edge(shown.y0, field.y1), "{way}: {shown} {field}");
                    assert!(edge(shown.height(), whole), "{way}: whole");
                }
                "over" => {
                    assert!(edge(shown.y1, field.y0), "{way}: {shown} {field}");
                    assert!(edge(shown.height(), whole), "{way}: whole");
                }
                _ => {
                    assert!(edge(shown.y1, field.y0), "{way}: {shown} {field}");
                    assert!(edge(shown.y0, 4.0), "{way}: all the room there is");
                    assert!(shown.height() < whole, "{way}: does not fit");
                    let list = bench.harness.get_widget_with_id(list);
                    let list = list.downcast::<ZoomList>().expect("a list");
                    let row = list.inner().listed(Listed::Row(chosen)).expect("the row");
                    assert!(shown.contains_rect(row), "{way}: {row} in {shown}");
                }
            }
        }
    }

    /// The ids of the rows and meters of the sections, in order.
    fn row_ids(bench: &Bench) -> Vec<WidgetId> {
        bench
            .state
            .bound
            .iter()
            .filter(|(_, _, b)| matches!(b, Bound::Row { .. } | Bound::Meter | Bound::Note))
            .map(|(_, id, _)| *id)
            .collect()
    }

    /// with 68 rows in a `Sortable`, a move that changes
    /// every meter's text and the note replaces no row widget; the texts shown are the new ones.
    #[test]
    fn meter_texts_change_in_place() {
        let g = Arc::new(AtomicUsize::new(0));
        let metering = Metering(g.clone());
        let mut bench = bench_with(Arc::new(Stub), 1200, 750, &[&metering]);
        let before = row_ids(&bench);
        assert_eq!(before.len(), 2 * ROWS + 3);
        g.store(1, Ordering::SeqCst);
        pump(&mut bench);
        assert_eq!(row_ids(&bench), before, "no row widget replaced");
        let shown = labels(&bench, SIDE);
        assert!(
            shown.contains(&"1.1".to_string()) && shown.contains(&"Pointer 1, 1 mm".to_string())
        );
    }

    /// the meter's covered area and percent stand as wide as they need, the long name cut
    /// before them: name, area and percent do not run together.
    #[test]
    fn meter_texts_stand_apart() {
        let metering = Metering(Arc::new(AtomicUsize::new(0)));
        let bench = bench_with(Arc::new(Stub), 1200, 750, &[&metering]);
        let [name, area, text] = TOTAL.map(|t| rect(&bench, label_id(&bench, SIDE, t)));
        // The row's spacer of 4 before the meter, the meter's gap of 6 inside it.
        assert!(name.x1 + 4.0 <= area.x0, "{name:?} {area:?}");
        assert!(area.x1 + 6.0 <= text.x0, "{area:?} {text:?}");
    }



    #[test]
    fn page_marks_follow_the_boxes() {
        use crate::surface::{Placement, box_strokes, mark_strokes};
        use ifpdf_view_commands::{Mark, Shape, Space, Style};
        let file = File::new("marks", &ifpdf_view_document::testing::crop_rotated_pdf());
        let mut bench = bench(Arc::new(OwnPage), 1200, 750);
        open(&mut bench, &file);
        run(&mut bench, "view.turn.clockwise", json!({}));
        let view = bench.shell.session().view(bench.window).expect("a view");
        let boxes = *view
            .page_boxes()
            .and_then(|boxes| boxes.as_ref().ok())
            .expect("the boxes");
        let size = view.page_size().expect("a page");
        let map = Placement::new(
            view.origin(),
            view.scale(),
            view.orientation(),
            [0.0; 2],
            1.0,
        )
        .page(size);
        let area = masonry::kurbo::Rect::new(0.0, 0.0, 900.0, 700.0);
        let crop: Vec<masonry::kurbo::Point> = box_strokes(&boxes, map, area)
            .iter()
            .filter(|(_, _, color)| {
                *color == {
                    let [r, g, b] = ifpdf_view_commands::BOX_COLORS[1];
                    masonry::peniko::Color::from_rgb8(r, g, b)
                }
            })
            .flat_map(|(line, _, _)| [line.p0, line.p1])
            .collect();
        let mark = Mark {
            space: Space::Page(1),
            shape: Shape::Rectangle {
                left: 20.0,
                bottom: 30.0,
                right: 280.0,
                top: 180.0,
            },
            style: Style::Measure,
        };
        let lines = mark_strokes(&[mark], 1, Some(boxes.device), Some(map), area);
        assert_eq!(lines.len(), 4);
        for end in lines.iter().flat_map(|line| [line.p0, line.p1]) {
            assert!(
                crop.iter().any(|corner| corner.distance(end) <= 1.0),
                "{end:?} is a crop corner of {crop:?}"
            );
        }

        // a closed polygon and the labels' anchors and sides.
        use crate::surface::{beside_place, mark_labels};
        let corners = vec![[20.0, 30.0], [280.0, 30.0], [280.0, 180.0], [20.0, 180.0]];
        let polygon = Mark {
            space: Space::Page(1),
            shape: Shape::Polygon(corners),
            style: Style::Measure,
        };
        let lines = mark_strokes(&[polygon], 1, Some(boxes.device), Some(map), area);
        assert_eq!(lines.len(), 4, "the closing stroke included");
        for end in lines.iter().flat_map(|line| [line.p0, line.p1]) {
            assert!(crop.iter().any(|corner| corner.distance(end) <= 1.0));
        }
        let label = |space: Space, at: [f64; 2], from: [f64; 2]| Mark {
            space,
            shape: Shape::Label {
                at,
                from,
                lines: vec![ifpdf_view_commands::Text::Plain("a".to_string())],
            },
            style: Style::Measure,
        };
        let marks = [label(Space::Page(1), [20.0, 30.0], [280.0, 180.0])];
        let anchors = mark_labels(&marks, 1, Some(boxes.device), Some(map), area);
        assert_eq!(anchors.len(), 1);
        assert!(
            crop.iter()
                .any(|corner| corner.distance(anchors[0].0) <= 1.0),
            "{:?} is a crop corner",
            anchors[0].0
        );
        let far = [label(Space::Page(1), [1e5, 1e5], [0.0, 0.0])];
        assert!(mark_labels(&far, 1, Some(boxes.device), Some(map), area).is_empty());
        let (at, from) = ([400.0, 400.0], [600.0, 520.0]);
        let up_left = [label(Space::Surface, at, from)];
        let (anchor, side, _) = mark_labels(&up_left, 1, None, None, area)[0];
        let size = masonry::kurbo::Size::new(230.0, 100.0);
        let place = beside_place([anchor.x, anchor.y], side, size, area.size());
        let rect = masonry::kurbo::Rect::from_origin_size(place, size);
        let meets = (0..=1000).any(|i| {
            let t = f64::from(i) / 1000.0;
            rect.contains(Point::new(
                from[0] + t * (at[0] - from[0]),
                from[1] + t * (at[1] - from[1]),
            ))
        });
        assert!(!meets, "{rect:?} is off the line");
    }




    #[test]
    fn the_tape_measure_in_the_frame() {
        let (mut bench, _file) = inks_bench(1200, 750);
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.tape" }));
        run(
            &mut bench,
            "tape.show",
            json!({ "sizes": true, "ends": true }),
        );
        let (from, to) = ([10.0, 93.4], [156.52, 188.42]);
        run(
            &mut bench,
            "tape.set",
            json!({ "page": 1, "from_x": from[0], "from_y": from[1], "to_x": to[0], "to_y": to[1] }),
        );
        let view = bench.shell.session().view(bench.window).expect("a view");
        let device = view
            .page_boxes()
            .and_then(|boxes| boxes.as_ref().ok())
            .expect("the boxes")
            .device;
        let shown = |[x, y]: [f64; 2]| {
            let p = masonry::kurbo::Affine::new(device) * Point::new(x, y);
            [p.x, p.y]
        };
        let (a, b) = (shown(from), shown(to));
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let mm = |v: f64| format!("{:.2}", v * 25.4 / 72.0);
        let expected = [
            format!("Distance {} mm", mm(dx.hypot(dy))),
            format!("Angle {:.2}°", (-dy).atan2(dx).to_degrees()),
            format!("Width {} mm · Height {} mm", mm(dx.abs()), mm(dy.abs())),
            format!("From {}, {} mm", mm(a[0]), mm(a[1])),
            format!("To {}, {} mm", mm(b[0]), mm(b[1])),
        ];
        let event = PointerEvent {
            kind: ifpdf_view_commands::PointerKind::Move,
            button: None,
            mods: Mods::default(),
            surface: ifpdf_view_commands::SurfacePoint { x: 5.0, y: 5.0 },
            page: None,
        };
        bench.shell.input(bench.window, Input::Pointer(event));
        pump(&mut bench);
        let shown_labels = labels(&bench, crate::view::SURFACE);
        for line in &expected {
            assert!(shown_labels.contains(line), "{line}: {shown_labels:?}");
        }
        assert_render_snapshot!(bench.harness, "tape_1_line");
    }

    /// A tool whose overlay is one label in the page's space, with no mark on the surface.
    struct Pinned;

    impl Tool for Pinned {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                id: "test.pinned",
                chord: None,
                icon: Icon("M5 5H19V19H5Z"),
                toolbar: None,
                shape: ifpdf_view_commands::PointerShape::default(),
            }
        }

        fn pointer(&mut self, _: &mut ToolContext<'_>, _: &PointerEvent) -> Reply {
            Reply::Ignored
        }

        fn overlay(&self, cx: &ToolView<'_>, out: &mut ifpdf_view_commands::Overlay) {
            let Some(at) = cx.session().view(cx.window()).and_then(pinned_point) else {
                return;
            };
            out.push(ifpdf_view_commands::Mark {
                space: ifpdf_view_commands::Space::Page(1),
                shape: ifpdf_view_commands::Shape::Label {
                    at: [at.x, at.y],
                    from: [at.x, at.y],
                    lines: vec![plain("Pinned label")],
                },
                style: ifpdf_view_commands::Style::Measure,
            });
        }
    }

    /// The pinned label's page point: right of and above the shown page's center.
    fn pinned_point(view: &ifpdf_view_commands::View) -> Option<ifpdf_view_commands::PagePoint> {
        let [w, h] = view.page_size()?;
        view.from_shown([w / 2.0 + 50.0, h / 2.0 - 50.0])
    }

    struct Pinning;

    impl Extension for Pinning {
        fn name(&self) -> &'static str {
            "pinning"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.tool(Box::new(|| Box::new(Pinned)))?;
            r.texts(Language::ENGLISH, "tool-test-pinned = Pinned\n")
        }
    }



    #[test]
    fn the_label_follows_the_view() {
        let mut bench = bench_with(Arc::new(Stub), 1200, 750, &[&Pinning]);
        let file = File::new("inks", &ifpdf_view_document::testing::inks_pdf());
        open(&mut bench, &file);
        // The step from 1 to 2 moves the anchor by whole pixels, as a label stands on them.
        run(&mut bench, "view.zoom.set", json!({ "scale": 1.0 }));
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "test.pinned" }),
        );
        let anchor = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window).unwrap();
            let at = pinned_point(view).unwrap();
            let s = view.shown_point(at.x, at.y).unwrap();
            view.area_point(s).unwrap()
        };
        let label =
            |bench: &Bench| rect(bench, label_id(bench, crate::view::SURFACE, "Pinned label"));
        let (a0, before) = (anchor(&bench), label(&bench));
        run(&mut bench, "view.zoom.in", json!({}));
        let (a1, after) = (anchor(&bench), label(&bench));
        let (dx, dy) = (a1[0] - a0[0], a1[1] - a0[1]);
        assert!(dx.hypot(dy) > 10.0, "the zoom moved the anchor: {dx}, {dy}");
        assert!(
            (after.x0 - before.x0 - dx).abs() < 0.5 && (after.y0 - before.y0 - dy).abs() < 0.5,
            "the label moved by {:?}, its anchor by {dx}, {dy}",
            (after.x0 - before.x0, after.y0 - before.y0)
        );
    }




    #[test]
    fn the_right_button_through_the_surface() {
        use ifpdf_view_commands::Shape;
        let (mut bench, _file) = inks_bench(1200, 750);
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.tape" }));
        // The moved end lies 2.5 pt over a square's bottom side; the pointer's own place is asked.
        run(&mut bench, "tape.snap", json!({ "on": false }));
        let surface = rect(&bench, bench.harness.get_widget(crate::view::SURFACE).id()).origin();
        let window = move |[x, y]: [f64; 2]| Point::new(surface.x + x, surface.y + y);
        let view = |bench: &Bench| bench.shell.session().view(bench.window).cloned().unwrap();
        let a = view(&bench).area_point([50.0, 50.0]).unwrap();
        let moved = [a[0] + 30.0, a[1]];
        let b = view(&bench).area_point([150.0, 120.0]).unwrap();
        let drag = |bench: &mut Bench, button: PointerButton, at: [f64; 2], to: [f64; 2]| {
            bench.harness.mouse_move(window(at));
            bench.harness.mouse_button_press(Some(button));
            bench.harness.mouse_move(window(to));
            bench.harness.mouse_button_release(Some(button));
            pump(bench);
        };
        drag(&mut bench, PointerButton::Primary, a, a);
        drag(&mut bench, PointerButton::Secondary, a, moved);
        bench.harness.mouse_move(window(b));
        pump(&mut bench);
        let first = view(&bench).user_point(moved).unwrap();
        let overlay = bench.shell.shown(bench.window).overlay;
        let start = overlay
            .iter()
            .find_map(|mark| match mark.shape {
                Shape::Line(from, _) => Some(from),
                _ => None,
            })
            .expect("a line in progress");
        assert!(
            (start[0] - first.x).abs() < 1e-6 && (start[1] - first.y).abs() < 1e-6,
            "A moved: {start:?}, expected {first:?}"
        );
        drag(&mut bench, PointerButton::Secondary, b, b);
        let overlay = bench.shell.shown(bench.window).overlay;
        assert!(overlay.is_empty(), "canceled: {overlay:?}");
    }

    /// The last `W` of the options bar ends before the side panel.
    fn fits<W: Widget>(bench: &Bench, what: &str) {
        fn walk<W: Widget>(
            widget: masonry::core::WidgetRef<'_, dyn Widget>,
            last: &mut Option<WidgetId>,
        ) {
            if widget.downcast::<W>().is_some() {
                *last = Some(widget.id());
            }
            for child in widget.children() {
                walk::<W>(child, last);
            }
        }
        let mut last = None;
        let id = bench.harness.get_widget(OPTIONS_ROW).id();
        walk::<W>(bench.harness.get_widget_with_id(id), &mut last);
        let end = rect(bench, last.expect("a widget in the options bar")).x1;
        let side = bench.state.side_rect.get().x0;
        assert!(side > 0.0, "the side panel is open");
        assert!(
            end <= side - 8.0,
            "{what}: the last widget ends at {end}, the side panel starts at {side}"
        );
    }






    #[test]
    fn the_tape_options_fit_the_bar() {
        let mut russian = ifpdf_view_commands::Texts::new();
        russian
            .add(
                "view",
                &Language::ENGLISH,
                ifpdf_view_commands::RUSSIAN_TEXTS,
            )
            .expect("the Russian table");
        let (mut bench, _file) = inks_bench(1200, 750);
        type Fits = fn(&Bench, &str);
        // the Barcode tool has no bar; its lines stand in Quality Control.
        let tape: Fits = |bench, what| {
            fits::<Checkbox>(bench, what);
            let laid = laid(bench);
            assert!(!laid.shorts.contains(&true), "{what}: {:?}", laid.shorts);
            let labels = labels(bench, OPTIONS_ROW);
            let names = labels.iter().collect::<std::collections::BTreeSet<_>>();
            let names = names.into_iter().filter(|label| {
                [
                    "Snap to edges",
                    "Width and height",
                    "Ends",
                    "Clockwise angle",
                    "Привязка к краям",
                    "Ширина и высота",
                    "Координаты концов",
                    "Угол по часовой стрелке",
                ]
                .contains(&label.as_str())
            });
            assert_eq!(names.count(), 4, "{what}: {labels:?}");
        };
        let tools: [(&str, Fits); 2] = [("view.tape", tape), ("view.meter", fits::<Elided>)];
        for (tool, on, fits) in tools
            .iter()
            .flat_map(|(tool, fits)| [false, true].map(|on| (*tool, on, *fits)))
        {
            run(&mut bench, TOOL_PICK.as_str(), json!({ "id": tool }));
            press_deeper(&mut bench, tool, on);
            fits(&bench, &format!("{tool}, English, deeper {on}"));
            let mut shown = data(&bench);
            shown.tool = russian
                .get(
                    &Language::ENGLISH,
                    &ifpdf_view_commands::TextKey::tool_title(tool),
                    &[],
                )
                .expect("the tool's Russian title");
            refresh(&mut bench.harness, &russian, &shown, &mut bench.state);
            let labels = labels(&bench, OPTIONS_ROW);
            assert!(labels.contains(&shown.tool), "{labels:?}");
            fits(&bench, &format!("{tool}, Russian, deeper {on}"));
        }
    }




    #[test]
    fn the_tapes_snapping_is_kept() {
        use ifpdf_view_document::testing::{SNAPS_CREASE, SNAPS_PAGE, SNAPS_UPRIGHT};
        let file = File::new("tape-snap", &ifpdf_view_document::testing::snaps_pdf());
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.tape" }));
        let off = bound(&bench, Part::Options, "tape.snap", json!({ "on": false }));
        click(&mut bench, off);
        bound(&bench, Part::Options, "tape.snap", json!({ "on": true }));

        let name = format!("ifpdf-view-tape-snap-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let store = crate::store::Store::at(&folder);
        let stored = bench.shell.session().start_arrangement();
        store.write(stored).expect("the arrangement is written");
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let render = Arc::new(EngineRender);
        let again = Shell::new("ifPDF View", registrar, render, None, Some(store));
        let mut again = again.expect("the shell starts");
        let window = again.open_window();
        let (width, height, scale) = (900.0, 700.0, 1.0);
        let area = Input::Area {
            width,
            height,
            scale,
        };
        again.input(window, area);
        again.open_path(window, file.path(), crate::shell::OpenFrom::CommandLine);
        let mut run = |id: &str, settings: Value| {
            let id = id.to_string();
            again.run(window, Invocation { id, settings });
            again.settle();
            let crossing = [SNAPS_UPRIGHT.0[0], SNAPS_PAGE[1] - SNAPS_CREASE.1];
            again.session().snap_place(window, crossing, None).is_some()
        };
        let read = run(TOOL_PICK.as_str(), json!({ "id": "view.tape" }));
        assert!(!read, "off: no line is read");
        assert!(run("tape.snap", json!({ "on": true })), "on: they are read");
        std::fs::remove_dir_all(&folder).ok();
    }

    /// the options of the Inkspector, a list, in a bar 640 wide and in the least window's, in English
    /// and in Russian: every item stands whole inside the bar, over no other,
    /// on the next row where the one before leaves no room, or as wide as a row. Defect: the list
    /// one item, its last switches past the bar's edge.
    #[test]
    fn a_lists_options_go_to_the_next_row() {
        for (window, width) in [(1200, 640.0), (least().0, LEAST_CENTER)] {
            let (mut bench, _file) = inks_bench(window, 750);
            let open = json!({ "id": "view.document", "open": true });
            run(&mut bench, WINDOW_DRAWER.as_str(), open);
            for (language, tool) in ["en", "ru"].map(|language| (language, "view.meter")) {
                run(&mut bench, "app.language", json!({ "language": language }));
                run(&mut bench, TOOL_PICK.as_str(), json!({ "id": tool }));
                let what = format!("{tool}, {language}, {width}");
                let bar = bench.harness.get_widget(OPTIONS_ROW);
                let (column, held) = (rect(&bench, bar.id()), bar.inner().held());
                assert_eq!(column.width(), width, "{what}");
                let mut placed: Vec<Rect> = Vec::new();
                for id in held.items.into_iter().chain(held.last) {
                    let shown = !bench.harness.get_widget_with_id(id).ctx().is_stashed();
                    let at = rect(&bench, id);
                    assert!(shown && at.area() > 0.0, "{what}: {at:?} shown");
                    let inside = at.x0 >= column.x0
                        && at.x1 <= column.x1 - 7.5
                        && at.y0 >= column.y0
                        && at.y1 <= column.y1;
                    assert!(inside, "{what}: {at:?} in {column:?}");
                    for other in &placed {
                        let both = at.intersect(*other);
                        let over = both.width() > 0.0 && both.height() > 0.0 && both.area() >= 0.5;
                        assert!(!over, "{what}: {at:?} over {other:?}");
                    }
                    placed.push(at);
                }
            }
        }
    }

    /// the tool in its section. Barcodes' lines whole in the side panel at its
    /// least width, in Russian and English: the tool's button with "Frame" and the check box. The
    /// tool's button is pressed while its tool is the window's: Tape picked unpresses it, a click on
    /// it runs `tool.pick` and presses it again.
    #[test]
    fn the_section_holds_its_tool() {
        use ifpdf_view_commands::{BARCODE, BARCODES};
        let (mut bench, _file) = inks_bench(1200, 750);
        let button = |bench: &Bench| {
            let pick = json!({ "id": BARCODE });
            bound(bench, Part::Sections, TOOL_PICK.as_str(), pick)
        };
        let pressed = |bench: &Bench| {
            let widget = bench.harness.get_widget_with_id(button(bench));
            let widget = widget.downcast::<IconButton>().expect("the tool's button");
            widget.inner().current()
        };
        let icon = tool_icon(&bench, BARCODES, true);
        click(&mut bench, icon);
        assert!(pressed(&bench), "the section opened");
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.tape" }));
        assert!(!pressed(&bench), "Tape picked");
        let own = button(&bench);
        click(&mut bench, own);
        assert_eq!(bench.shell.session().tool(bench.window), Some(BARCODE));
        assert!(pressed(&bench), "its button");
        for language in ["ru", "en"] {
            run(&mut bench, "app.language", json!({ "language": language }));
            fits_the_panel(&mut bench);
        }
    }

    /// The deeper zoom's switch in the bar of `tool`, pressed where it is not `on` already: then it
    /// is lit, and the hint names Alt only while it is off.
    fn press_deeper(bench: &mut Bench, tool: &str, on: bool) {
        let switch = |bench: &Bench, on: bool| {
            let settings = json!({ "tool": tool, "on": !on });
            bound(bench, Part::Options, "tool.deeper", settings)
        };
        if bench.shell.session().deeper_on(tool) != on {
            let at = switch(bench, !on);
            click(bench, at);
        }
        let at = rect(bench, switch(bench, on));
        assert_eq!(at.size(), (24.0, 24.0).into(), "{tool}: {on}");
        let shown = data(bench).deeper.expect("a tool with a point");
        assert_eq!(shown.current, on, "{tool}");
        let alt = |text: &String| text.contains("Alt: deeper");
        let named = labels(bench, OPTIONS_ROW).iter().any(alt);
        assert_eq!(named, !on, "{tool}: the key in the hint, the switch {on}");
    }

    /// a line in progress survives the Hand: its first end's
    /// handle stays drawn under it and follows a pan, and back on the Tape Measure a click sets
    /// the second end with the first end's page point unchanged.
    #[test]
    fn a_tape_line_survives_another_tool() {
        use ifpdf_view_commands::{PointerKind, Shape, Space};
        let (mut bench, _file) = inks_bench(1200, 750);
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.tape" }));
        // A corner of the Cyan square is 6 pixels from the first click: the pointer's own is meant.
        run(&mut bench, "tape.snap", json!({ "on": false }));
        let pointer = |bench: &mut Bench, kind: PointerKind, at: [f64; 2]| {
            let button = matches!(kind, PointerKind::Down | PointerKind::Up)
                .then_some(ifpdf_view_commands::Button::Primary);
            let event = PointerEvent {
                kind,
                button,
                mods: Mods::default(),
                surface: ifpdf_view_commands::SurfacePoint { x: at[0], y: at[1] },
                page: None,
            };
            bench.shell.input(bench.window, Input::Pointer(event));
        };
        let session = |bench: &Bench| bench.shell.session().view(bench.window).cloned();
        let a = session(&bench).unwrap().area_point([50.0, 50.0]).unwrap();
        let first = session(&bench).unwrap().user_point(a).unwrap();
        pointer(&mut bench, PointerKind::Down, a);
        pointer(&mut bench, PointerKind::Up, a);
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.hand" }));
        run(&mut bench, "view.pan", json!({ "dx": 30.0, "dy": 20.0 }));
        let now = session(&bench).unwrap();
        let place = now
            .shown_point(first.x, first.y)
            .and_then(|s| now.area_point(s))
            .unwrap();
        let marks = bench.shell.shown(bench.window).overlay;
        assert_eq!(marks.len(), 1, "only the first end's handle: {marks:?}");
        let Shape::Rectangle {
            left,
            bottom,
            right,
            top,
        } = marks[0].shape
        else {
            panic!("a handle")
        };
        assert_eq!(marks[0].space, Space::Surface);
        let center = [(left + right) / 2.0, (bottom + top) / 2.0];
        assert!((center[0] - place[0]).abs() < 1e-9 && (center[1] - place[1]).abs() < 1e-9);
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.tape" }));
        let b = now.area_point([150.0, 120.0]).unwrap();
        pointer(&mut bench, PointerKind::Move, b);
        pointer(&mut bench, PointerKind::Down, b);
        pointer(&mut bench, PointerKind::Up, b);
        // The held line as the Tape Measure draws it.
        let overlay = bench.shell.shown(bench.window).overlay;
        let from = (overlay.iter())
            .find_map(|mark| match (mark.space, &mark.shape) {
                (Space::Page(page), Shape::Line([x, y], _)) => {
                    Some(ifpdf_view_commands::PagePoint { page, x: *x, y: *y })
                }
                _ => None,
            })
            .expect("a held line");
        assert_eq!(from, first, "A's page point unchanged");
    }

    /// a band over the document at 400 %, ended where it was put. Inside it the
    /// bytes are the picture's, outside it on the page the picture faded as a marking tool fades it,
    /// to one level; the gray around the page is left alone. Under the Hand the first line of a band
    /// in progress is still drawn.
    #[test]
    fn the_gauges_band_in_the_frame() {
        use ifpdf_view_commands::{PointerKind, Shape};
        let (mut bench, _file) = inks_bench(1200, 750);
        run(&mut bench, "view.zoom.set", json!({ "scale": 1.5 }));
        let plain = bench.harness.render();
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.gauge" }),
        );
        // The label's last line, the type size, is asked for.
        run(&mut bench, "gauge.estimate", json!({ "on": true }));
        let view = |bench: &Bench| bench.shell.session().view(bench.window).cloned().unwrap();
        let shown = view(&bench);
        let user = |x: f64, y: f64| shown.user_point(shown.area_point([x, y]).unwrap()).unwrap();
        let [_, height] = shown.page_size().unwrap();
        let (from, to) = (user(30.0, 0.5 * height), user(60.0, 0.35 * height));
        run(
            &mut bench,
            "gauge.set",
            json!({ "page": 1, "from_x": from.x, "from_y": from.y, "to_x": to.x, "to_y": to.y, "from_near": 0.05, "to_near": 0.05 }),
        );
        let drawn = bench.harness.render();
        let surface = bench.harness.get_widget(crate::view::SURFACE);
        let place = rect(&bench, surface.id());
        let label = surface.inner().label_rect().expect("a label") + place.origin().to_vec2();
        let label = label.inflate(1.0, 1.0);
        let on = |x: f64, y: f64| {
            let [x, y] = shown.area_point([x, y]).unwrap();
            Point::new(x, y) + place.origin().to_vec2()
        };
        let [width, _] = shown.page_size().unwrap();
        let page = Rect::from_points(on(0.0, 0.0), on(width, height));
        let [low, high] = [on(0.0, 0.35 * height), on(0.0, 0.5 * height)].map(|p| p.y.round());
        // The handle: on the upper line, 48 from the area's left; 12
        // across and a pixel of smoothing on each side.
        let ring = Point::new(place.x0 + 48.0, on(0.0, 0.35 * height).y);
        let ring = Rect::from_center_size(ring, (14.0, 14.0));
        let mut seen = [0_usize; 3];
        for y in place.y0 as u32..place.y1 as u32 {
            for x in place.x0 as u32..place.x1 as u32 {
                let at = Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                // The two pixels of each line, the label and the page's own edge aside.
                let line = (low - 2.0..low).contains(&at.y) || (high..high + 2.0).contains(&at.y);
                if line
                    || label.contains(at)
                    || ring.contains(at)
                    || (page.inflate(1.0, 1.0).contains(at)
                        && !page.inflate(-1.0, -1.0).contains(at))
                {
                    continue;
                }
                let (was, now) = (plain.get_pixel(x, y).0, drawn.get_pixel(x, y).0);
                let inside = (low..high).contains(&at.y);
                if page.contains(at) && !inside {
                    seen[0] += 1;
                    for (was, now) in was.iter().zip(now).take(3) {
                        // `Look::pale` at Fading 50.
                        let pale = 255.0 - ((255.0 - f64::from(*was)) / 2.0).floor();
                        assert!((pale - f64::from(now)).abs() <= 1.0, "{at:?}: {was} {now}");
                    }
                } else {
                    seen[if inside && page.contains(at) { 1 } else { 2 }] += 1;
                    assert_eq!(was, now, "{at:?}");
                }
            }
        }
        assert!(
            seen.iter().all(|pixels| *pixels > 1000),
            "each part is there: {seen:?}"
        );
        assert_render_snapshot!(bench.harness, "gauge_1_band");

        // `gauge_4_angle`: a free band held at 24.00° by `gauge.set` with `next`,
        // the pointer resting beside it: the handle, the label, Angle chosen and Keep.
        let slanted = json!({ "page": 1, "from_x": from.x, "from_y": from.y, "to_x": to.x,
            "to_y": to.y, "angle": 24.0, "next": true, "from_near": 0.05, "to_near": 0.05 });
        run(&mut bench, "gauge.set", slanted);
        bench.harness.mouse_move((900.0, 600.0));
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "gauge_4_angle");
        run(&mut bench, "gauge.show", json!({ "angle": 0.0 }));

        // The first click, then the Hand.
        run(&mut bench, "gauge.clear", json!({}));
        let at = shown.area_point([30.0, 0.4 * height]).unwrap();
        for kind in [PointerKind::Down, PointerKind::Up] {
            let event = PointerEvent {
                kind,
                button: Some(ifpdf_view_commands::Button::Primary),
                mods: Mods::default(),
                surface: ifpdf_view_commands::SurfacePoint { x: at[0], y: at[1] },
                page: None,
            };
            bench.shell.input(bench.window, Input::Pointer(event));
        }
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.hand" }));
        let marks = bench.shell.shown(bench.window).overlay;
        assert!(
            matches!(
                marks[..],
                [ifpdf_view_commands::Mark {
                    shape: Shape::Band { to: None, .. },
                    ..
                }]
            ),
            "{marks:?}"
        );
    }

    /// The widgets `W` under `root`, in their order.
    fn under<W: Widget>(bench: &Bench, root: WidgetId) -> Vec<WidgetId> {
        fn walk<W: Widget>(
            widget: masonry::core::WidgetRef<'_, dyn Widget>,
            out: &mut Vec<WidgetId>,
        ) {
            if widget.downcast::<W>().is_some() {
                out.push(widget.id());
            }
            for child in widget.children() {
                walk::<W>(child, out);
            }
        }
        let mut out = Vec::new();
        walk::<W>(bench.harness.get_widget_with_id(root), &mut out);
        out
    }

    /// The gauge's fields in the options bar: the size, and the name where it stands.
    fn gauge_fields(bench: &Bench) -> Vec<WidgetId> {
        let all = under::<ZoomField>(bench, bench.harness.get_widget(OPTIONS_ROW).id());
        // Not the field of degrees, the one of its width.
        let degrees = |id: &WidgetId| rect(bench, *id).width() == crate::content::DEGREES;
        all.into_iter().filter(|id| !degrees(id)).collect()
    }

    /// A widget's name, as a screen reader reads it.
    fn field_name(bench: &Bench, id: WidgetId) -> String {
        use masonry::accesskit::{NodeId, TreeId};
        let tree = bench.harness.access_tree().state();
        let node = tree.node_by_tree_local_id(NodeId::from(id), TreeId::ROOT);
        node.and_then(|node| node.label()).unwrap_or_default()
    }

    /// The gauge's field of the bar named `name`, the accessibility tree brought up to date.
    fn gauge_field(bench: &mut Bench, name: &str) -> WidgetId {
        bench.harness.redraw();
        let bench = &*bench;
        let all = under::<ZoomField>(bench, bench.harness.get_widget(OPTIONS_ROW).id());
        let named = all.into_iter().find(|id| field_name(bench, *id) == name);
        named.unwrap_or_else(|| panic!("the field {name}"))
    }

    /// The text a tool's field shows.
    fn entry_text(bench: &Bench, field: WidgetId) -> String {
        let field = bench.harness.get_widget_with_id(field);
        let field = field.downcast::<ZoomField>().expect("a tool's field");
        area_text(bench, field.inner().area())
    }

    /// The gauge's bar as laid out: the center column, the rectangles of its items (the tool's name
    /// first) and of the plate's items, and the plate's first ground.
    struct Laid {
        column: Rect,
        items: Vec<(WidgetId, Rect)>,
        /// Which items are laid in their short form.
        shorts: Vec<bool>,
        plate: Vec<(WidgetId, Rect)>,
        ground: Option<Rect>,
    }

    fn laid(bench: &Bench) -> Laid {
        let bar = bench.harness.get_widget(OPTIONS_ROW);
        let held = bar.inner().held();
        let of = |ids: Vec<WidgetId>| -> Vec<(WidgetId, Rect)> {
            ids.into_iter().map(|id| (id, rect(bench, id))).collect()
        };
        Laid {
            column: rect(bench, bar.id()),
            items: of(held.items),
            shorts: held.shorts,
            plate: of(held.plate),
            ground: held.grounds.first().map(|id| rect(bench, *id)),
        }
    }

    /// What an item of the plate says: a link's name, else its labels.
    fn plate_text(bench: &Bench, item: WidgetId) -> String {
        let widget = bench.harness.get_widget_with_id(item);
        match widget.downcast::<Link>() {
            Some(link) => link.inner().text().to_string(),
            None => labels_under(bench, item).join(" "),
        }
    }



    const HELP_HIDDEN: [(&str, &str); 2] =
        [("en", "a size given"), ("en", "a size given, no document")];















    #[test]
    fn the_gauges_options_fit_the_bar() {
        let long = "The smallest text on the caps of bottles"; // 40 characters
        assert_eq!(long.chars().count(), 40);
        let note: String = "From the maker's sheet, page 12; "
            .chars()
            .cycle()
            .take(120)
            .collect();
        let band = json!({ "page": 1, "from_x": 50, "from_y": 50, "to_x": 50, "to_y": 170 });
        type State<'a> = (&'a str, Vec<(&'a str, Value)>, &'a [&'a str], &'a [&'a str]);
        let deeper = |on: bool| ("tool.deeper", json!({ "tool": "view.gauge", "on": on }));
        let units = |unit: &str| ("view.units", json!({ "unit": unit }));
        let kept: &[&str] = &["Where it is from", "Remove"];
        let states: [State<'_>; 12] = [
            (
                "the hint",
                vec![("gauge.show", json!({ "size": 0 })), deeper(true)],
                &[],
                &["Click twice, or drag · Shift: turns it"],
            ),
            (
                "the hint with the key",
                vec![deeper(false)],
                &[],
                &["Click twice, or drag · Shift: turn · Alt: deeper"],
            ),
            (
                "the angle from the artwork",
                vec![("gauge.show", json!({ "take": true }))],
                &[],
                &["Two clicks along the text, then its height · Alt: deeper"],
            ),
            (
                "Angle",
                vec![("gauge.show", json!({ "angle": 24.0 }))],
                &[],
                &["Click twice, or drag · Shift: turn · Alt: deeper"],
            ),
            (
                "Save",
                vec![("gauge.show", json!({ "size": 0 })), ("gauge.set", band)],
                &["Save 42.33 mm"], // 120 points
                &[],
            ),
            (
                "no name",
                vec![("gauge.keep", json!({ "size": 1.23 }))],
                &["Name"],
                kept,
            ),
            (
                "a name",
                vec![("gauge.name", json!({ "place": 1, "name": long }))],
                &["Name"],
                kept,
            ),
            (
                "a note",
                vec![("gauge.note", json!({ "place": 1, "note": note }))],
                &["Name"],
                kept,
            ),
            (
                "a size given",
                vec![("gauge.show", json!({ "rule": SMALL }))],
                &["Test: a small x"],
                &["Test document, page 1", "Made up for a test"],
            ),
            (
                "a size given, no document",
                vec![("gauge.show", json!({ "rule": INCH }))],
                &["Test: a figure"],
                &[],
            ),
            (
                "Save in inches",
                vec![
                    units("in"),
                    ("gauge.show", json!({ "size": 1.875, "unit": "in" })),
                ],
                &["Save 1.875 in"],
                &[],
            ),
            (
                "larger",
                vec![units("mm"), ("gauge.show", json!({ "size": 9000 }))],
                &["Exceeds the page"],
                &[],
            ),
        ];
        let mut asked = std::collections::HashMap::new();
        for (window, drawer, width) in [
            (1200, false, 880.0),
            (1200, true, 640.0),
            (least().0, true, LEAST_CENTER),
        ] {
            let (mut bench, _file) = sizes_bench(window, 750);
            run(
                &mut bench,
                TOOL_PICK.as_str(),
                json!({ "id": "view.gauge" }),
            );
            let open = json!({ "id": "view.document", "open": drawer });
            run(&mut bench, WINDOW_DRAWER.as_str(), open);
            let mut area = None;
            let mut hung = false;
            for language in ["en", "ru"] {
                run(&mut bench, "app.language", json!({ "language": language }));
                let (mut rows, mut wide, mut bare) = (0, false, false);
                for (state, commands, beside, plate) in &states {
                    for (id, settings) in commands {
                        run(&mut bench, id, settings.clone());
                    }
                    let what = format!("{state}, {language}, {width}");
                    let laid = laid(&bench);
                    let column = laid.column;
                    assert_eq!(column.width(), width, "{what}");
                    let now = bench.shell.session().view(bench.window).map(|v| v.area());
                    assert_eq!(*area.get_or_insert(now), now, "{what}: the view's area");
                    // The size's field, by its name; the plate hangs from it where it fits whole
                    // from there, else from the bar's left edge.
                    let size = gauge_field(
                        &mut bench,
                        if language == "en" {
                            "Size"
                        } else {
                            "Размер"
                        },
                    );
                    let size = rect(&bench, size);
                    if width == 880.0 && !laid.plate.is_empty() {
                        let widths = laid.plate.iter().map(|(_, at)| at.width());
                        let gaps = 16.0 * (laid.plate.len() - 1) as f64 + 16.0;
                        let fits = size.x0 - 8.0 + widths.sum::<f64>() + gaps <= column.x1;
                        let first = laid.plate[0].1.x0;
                        let from = if fits { size.x0 } else { column.x0 + 8.0 };
                        assert!((first - from).abs() < 0.5, "{what}: the plate at {first}");
                        hung |= fits;
                    }
                    // at 880 the snap's and the estimate's checkboxes with their
                    // names, the "?" at the first row's right end.
                    let n = laid.items.len();
                    if width == 880.0 {
                        let whole = !laid.shorts[n - 3] && !laid.shorts[n - 2];
                        assert!(whole, "{what}: both checkboxes whole");
                        let held = bench.harness.get_widget(OPTIONS_ROW).inner().held();
                        assert!(held.last.is_none(), "{what}: no `last`");
                    }
                    if width == 880.0 && !HELP_HIDDEN.contains(&(language, *state)) {
                        let help = if language == "en" {
                            "Help"
                        } else {
                            "Справка"
                        };
                        let bar = bench.harness.get_widget(OPTIONS_ROW).id();
                        let help = (under::<IconButton>(&bench, bar).into_iter())
                            .find(|id| field_name(&bench, *id) == help)
                            .expect("the \"?\"");
                        let stashed = bench.harness.get_widget_with_id(help).ctx().is_stashed();
                        assert!(!stashed, "{what}: the \"?\" shown");
                    }
                    if language == "en" && width == 880.0 {
                        let field = (laid.items.iter())
                            .position(|(id, _)| rect(&bench, *id) == size)
                            .expect("the size's field");
                        // A button has no label: its name for a screen reader (the star).
                        let said: Vec<String> = (laid.items[field + 1..].iter())
                            .map(|(id, _)| {
                                let said = labels_under(&bench, *id).join(" ");
                                if said.is_empty() {
                                    field_name(&bench, *id)
                                } else {
                                    said
                                }
                            })
                            .collect();



                        let look = if laid.shorts[n - 1] {
                            " %"
                        } else {
                            "Fading  %"
                        };
                        let after = ["Snap to edges", "Type size estimate", look];
                        let after = after.iter();
                        let meant: Vec<&str> = beside.iter().chain(after).copied().collect();
                        assert_eq!(said, meant, "{what}");
                        let said: Vec<String> = (laid.plate.iter())
                            .map(|(id, _)| plate_text(&bench, *id))
                            .collect();
                        let meant = said.len() == plate.len()
                            && said.iter().zip(*plate).all(|(s, p)| s.starts_with(p));
                        assert!(meant, "{what}: the plate {said:?}");
                    }
                    let placed: Vec<Rect> = (laid.items.iter().chain(&laid.plate))
                        .map(|(_, at)| *at)
                        .collect();
                    for (index, at) in placed.iter().enumerate() {
                        let inside = at.x0 >= column.x0
                            && at.x1 <= column.x1 - 7.5
                            && at.y0 >= column.y0
                            && at.y1 <= column.y1;
                        assert!(inside, "{what}: item {index} {at:?} in {column:?}");
                        // An item in its short form is as wide as that form at 880.
                        let short = laid.shorts.get(index).copied().unwrap_or(false);
                        let key = (language, *state, index, short);
                        let whole = *asked.entry(key).or_insert(at.width());
                        let as_row = (at.x0 - column.x0 - 8.0).abs() <= 1.0
                            && (column.x1 - 8.0 - at.x1).abs() <= 1.0
                            && whole > at.width();
                        assert!(
                            (at.width() - whole).abs() <= 1.0 || as_row,
                            "{what}: item {index} {} wide, asks {whole}",
                            at.width()
                        );
                        wide |= as_row;
                    }
                    let all: Vec<&Rect> = placed.iter().collect();
                    for (index, a) in all.iter().enumerate() {
                        for b in &all[index + 1..] {
                            let x = (a.x1.min(b.x1) - a.x0.max(b.x0)).max(0.0);
                            let y = (a.y1.min(b.y1) - a.y0.max(b.y0)).max(0.0);
                            assert!(x * y < 0.5, "{what}: {a:?} over {b:?}");
                        }
                    }
                    let row = |at: &Rect| ((at.y0 - column.y0) / OPTIONS).floor() as usize;
                    let needed = (laid.items.iter()).map(|(_, at)| row(at) + 1).max();
                    let needed = needed.unwrap_or(1);
                    rows = rows.max(needed);
                    if width == 880.0 {
                        assert_eq!(needed, 1, "{what}: one row");
                    }


                    if width == 640.0 {
                        let field = laid.items.iter().find(|(_, at)| *at == size);
                        let field = field.expect("the size's field");
                        assert_eq!(row(&field.1), 0, "{what}: {needed} rows");
                    }
                    let all =
                        under::<ZoomField>(&bench, bench.harness.get_widget(OPTIONS_ROW).id());
                    for field in all {
                        let entry = bench.harness.get_widget_with_id(field);
                        let text = entry.downcast::<ZoomField>().unwrap().inner().area();
                        let (text, field) = (rect(&bench, text), rect(&bench, field));
                        assert!(text.height() <= field.height(), "{what}: one line of text");
                    }
                    // a bare checkbox, the estimate's at 640 in some state; its
                    // name the tooltip and the checkbox's for a screen reader, and a click on it
                    // runs the switch. Last, for the click makes the bar anew.
                    if width == 640.0 && laid.shorts[n - 2] && !bare {
                        bare = true;
                        let estimate = laid.items[n - 2].0;
                        let name = if language == "en" {
                            "Type size estimate"
                        } else {
                            "Оценка кегля"
                        };
                        rest_on(&mut bench, estimate);
                        let tip = tooltip(&mut bench, estimate).map(|(text, _)| text);
                        assert_eq!(tip.as_deref(), Some(name), "{what}: the estimate's tooltip");
                        let check = under::<Checkbox>(&bench, estimate);
                        let named: Vec<String> =
                            check.iter().map(|id| field_name(&bench, *id)).collect();
                        assert_eq!(named, [name], "{what}: the estimate's name");
                        // The estimate as the gauge's extension keeps it, in its entry.
                        //
                        fn gauge_estimate(bench: &Bench) -> bool {
                            let a = bench.shell.session().start_arrangement();
                            (a.extension_settings.get("view.gauge"))
                                .and_then(|entry| entry.get("estimate"))
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(false)
                        }
                        let before = gauge_estimate(&bench);
                        click(&mut bench, estimate);
                        let after = gauge_estimate(&bench);
                        assert_eq!(after, !before, "{what}: a click on the bare estimate");
                        run(&mut bench, "gauge.estimate", json!({ "on": before }));
                    }
                }
                let path = format!("{language}, {width}");
                if width == 640.0 {
                    assert!(bare, "{path}: the estimate bare in some state");
                }
                if width == LEAST_CENTER {
                    assert!(
                        rows > 2 && wide,
                        "{path}: {rows} rows, an item as a row {wide}"
                    );
                }
                run(&mut bench, "gauge.drop", json!({ "place": 1 }));
                run(&mut bench, "gauge.show", json!({ "angle": 0.0 }));
            }
            if width == 880.0 {
                assert!(hung, "the plate hangs from the size's field in some state");
                three_presses(&mut bench);
            }
        }
    }

    /// The open tool menu's columns, each its box in the window and its marked row's title; none
    /// with no menu open.
    fn tool_menu(bench: &Bench) -> Option<Vec<(Rect, Option<String>)>> {
        let id = bench.state.menu?;
        let widget = bench.harness.try_get_widget_with_id(id)?;
        Some(widget.downcast::<ToolMenu>()?.inner().seen())
    }

    /// The middle of the open tool menu's row titled `title`.
    fn menu_row(bench: &Bench, title: &str) -> Point {
        let id = bench.state.menu.expect("a menu");
        let widget = bench.harness.get_widget_with_id(id);
        let menu = widget.downcast::<ToolMenu>().expect("the tool menu");
        menu.inner().row_middle(title).expect("the row")
    }

    /// the band's menu in the frame,
    /// the band of `gauge_1_band`'s scene. A right click on the band opens it at the point, drawn
    /// as the bar's dropdowns are (`gauge_5_menu`, nothing open); a click on a row runs it and
    /// closes the menu; Escape closes it and never reaches the tool; a drag on the page outside it
    /// closes it and does nothing else; near the window's right edge it stays inside the window.
    /// By the keyboard, Tab goes from the size's field to the bar's star, whose Space saves. A
    /// menu's submenu, over [`Menus`]: Right opens it beside its row; near the window's right edge,
    /// the side panel hidden, the menu and its submenu stay inside the window.
    #[test]
    fn the_gauges_menu_in_the_frame() {
        let (mut bench, _file) = inks_bench(1200, 750);
        run(&mut bench, "view.zoom.set", json!({ "scale": 1.5 }));
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.gauge" }),
        );
        run(&mut bench, "gauge.estimate", json!({ "on": true }));
        let shown = bench.shell.session().view(bench.window).cloned().unwrap();
        let user = |x: f64, y: f64| shown.user_point(shown.area_point([x, y]).unwrap()).unwrap();
        let [_, height] = shown.page_size().unwrap();
        let (from, to) = (user(30.0, 0.5 * height), user(60.0, 0.35 * height));
        run(
            &mut bench,
            "gauge.set",
            json!({ "page": 1, "from_x": from.x, "from_y": from.y, "to_x": to.x, "to_y": to.y, "from_near": 0.05, "to_near": 0.05 }),
        );
        // The band as the window shows it, the overlay's band.
        //
        let held = |bench: &Bench| {
            let marks = bench.shell.shown(bench.window).overlay;
            let band: Vec<_> = (marks.into_iter())
                .filter(|mark| matches!(mark.shape, ifpdf_view_commands::Shape::Band { .. }))
                .collect();
            assert!(!band.is_empty(), "the band held");
            band
        };
        let band = held(&bench);
        let surface = rect(&bench, bench.harness.get_widget(view::SURFACE).id());
        let [_, middle] = shown.area_point([45.0, 0.425 * height]).unwrap();
        let at = Point::new(surface.x0 + 300.0, surface.y0 + middle);
        ran(&mut bench);
        let menu = right_menu(&mut bench, at);
        let corner = menu[0].0.origin();
        assert!((corner - at).hypot() <= 1.0, "{corner:?} at {at:?}");
        assert_eq!(menu.len(), 1, "nothing open");
        assert_render_snapshot!(bench.harness, "gauge_5_menu");
        assert!(ran(&mut bench).is_empty(), "nothing run yet");

        // A click on a row runs it and closes the menu.
        let snap = menu_row(&bench, "Snap to Edges");
        press_at(&mut bench, snap, PointerButton::Primary, false);
        assert_eq!(
            ran(&mut bench),
            [invocation("gauge.snap", json!({ "on": false }))]
        );
        assert!(tool_menu(&bench).is_none(), "closed at the pick");

        // Escape closes it, and never reaches the tool, which would drop the band; the keys it does
        // not use do nothing.
        right_menu(&mut bench, at);
        ran(&mut bench);
        key(&mut bench, Code::PageDown);
        chord(&mut bench, Code::KeyM, "M", primary() | Modifiers::SHIFT);
        assert_eq!(ran(&mut bench), [], "the menu has all keys");
        assert!(tool_menu(&bench).is_some(), "open after other keys");
        key(&mut bench, Code::Escape);
        assert!(tool_menu(&bench).is_none(), "closed at Escape");
        assert!(ran(&mut bench).is_empty(), "nothing run at Escape");
        assert_eq!(held(&bench), band, "the band held after Escape");

        // Another tool closes it; the gauge and its band again.
        right_menu(&mut bench, at);
        run(&mut bench, TOOL_PICK.as_str(), json!({ "id": "view.hand" }));
        assert!(tool_menu(&bench).is_none(), "closed at another tool");
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.gauge" }),
        );
        run(
            &mut bench,
            "gauge.set",
            json!({ "page": 1, "from_x": from.x, "from_y": from.y, "to_x": to.x, "to_y": to.y, "from_near": 0.05, "to_near": 0.05 }),
        );
        assert_eq!(held(&bench), band, "the band again");
        ran(&mut bench);

        // A drag on the page outside it closes it and does nothing else.
        right_menu(&mut bench, at);
        // Right of and below the menu, on the page: under a root as big as the menu alone, the
        // press would reach the page.
        let outside = at + Vec2::new(260.0, 230.0);
        bench.harness.mouse_move(outside);
        bench
            .harness
            .mouse_button_press(Some(PointerButton::Primary));
        bench.harness.mouse_move(outside + Vec2::new(40.0, 0.0));
        bench
            .harness
            .mouse_button_release(Some(PointerButton::Primary));
        pump(&mut bench);
        assert!(tool_menu(&bench).is_none(), "closed at the press outside");
        assert!(
            ran(&mut bench).is_empty(),
            "nothing run at the press outside"
        );
        assert_eq!(held(&bench), band, "the band as it was");

        // At the right edge, the side panel hidden: the menu moved inside.
        run(&mut bench, "window.side", json!({ "shown": false }));
        let surface = rect(&bench, bench.harness.get_widget(view::SURFACE).id());
        let near = Point::new(surface.x1 - 20.0, at.y);
        let menu = right_menu(&mut bench, near);
        let (column, _) = menu[0];
        assert!((column.x1 - (1200.0 - 4.0)).abs() <= 1.0, "{column:?}");
        assert!(column.x0 < near.x, "{column:?}");
        key(&mut bench, Code::Escape);
        assert!(tool_menu(&bench).is_none(), "closed");
        run(&mut bench, "window.side", json!({ "shown": true }));
        ran(&mut bench);

        // By the keyboard: Tab from the size's field to the star, whose Space saves the size.
        let size = gauge_field(&mut bench, "Size");
        let size = (bench.harness.get_widget_with_id(size))
            .downcast::<ZoomField>()
            .expect("the size's field")
            .inner()
            .area();
        // The star, by place from the end: the look line, the estimate, the snap, the star.
        let star = {
            let items = laid(&bench).items;
            items[items.len() - 4].0
        };
        assert!(bench.harness.focus_text(size), "the size's field focused");
        named(&mut bench, NamedKey::Tab);
        assert_eq!(
            bench.harness.focused_widget_id(),
            Some(star),
            "Tab: the star"
        );
        chord(&mut bench, Code::Space, " ", Modifiers::empty());
        assert_eq!(ran(&mut bench), [invocation("gauge.keep", json!({}))]);

        // A submenu, over a test tool: the gauge's menu has none.
        let file = File::new("inks", &ifpdf_view_document::testing::inks_pdf());
        let mut bench = bench_with(Arc::new(Stub), 1200, 750, &[&Menuing]);
        open(&mut bench, &file);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "test.menus" }),
        );
        ran(&mut bench);
        let surface = rect(&bench, bench.harness.get_widget(view::SURFACE).id());
        let at = Point::new(surface.x0 + 300.0, surface.y0 + 200.0);
        let menu = right_menu(&mut bench, at);
        let (column, _) = menu[0];
        let row = menu_row(&bench, "More");
        down_to(&mut bench, "More");
        key(&mut bench, Code::ArrowRight);
        let menu = tool_menu(&bench).expect("the menu open");
        let sub = menu.get(1).expect("the submenu open").0;
        let beside = sub.x0 > column.center().x && sub.x0 <= column.x1 && sub.y0 <= row.y;
        assert!(beside, "{sub:?} beside {row:?} of {column:?}");
        // A row's color stands where the titles of the others begin, and its own title after it.
        let title = |text: &str| {
            let menu = bench.state.menu.expect("a menu");
            let label = (under::<Label>(&bench, menu).into_iter()).find(|id| {
                label_text(&bench.harness.get_widget_with_id(*id)).as_deref() == Some(text)
            });
            rect(&bench, label.expect("the row's title"))
        };
        let (two, three) = (title("Two"), title("Three"));
        assert!(
            two.x0 >= three.x0 + 12.0,
            "{two:?} after its square, {three:?}"
        );
        let at = Point::new(three.x0 + 6.0, two.center().y);
        let pixel = (bench.harness.render())
            .get_pixel(at.x as u32, at.y as u32)
            .0;
        assert_eq!(pixel[..3], TWO, "the square of Two at {at:?}");
        key(&mut bench, Code::Escape);
        key(&mut bench, Code::Escape);
        assert!(tool_menu(&bench).is_none(), "closed");

        // At the right edge, the side panel hidden: both inside, the submenu left of the menu.
        run(&mut bench, "window.side", json!({ "shown": false }));
        ran(&mut bench);
        let surface = rect(&bench, bench.harness.get_widget(view::SURFACE).id());
        let near = Point::new(surface.x1 - 20.0, at.y);
        let menu = right_menu(&mut bench, near);
        let (column, _) = menu[0];
        assert!((column.x1 - (1200.0 - 4.0)).abs() <= 1.0, "{column:?}");
        down_to(&mut bench, "More");
        key(&mut bench, Code::ArrowRight);
        let menu = tool_menu(&bench).expect("the menu open");
        let sub = menu.get(1).expect("the submenu open").0;
        assert!(sub.x0 >= 0.0 && sub.x1 <= 1200.0, "{sub:?} in the window");
        assert!(sub.x0 < column.x0, "{sub:?} left of {column:?}");
        key(&mut bench, Code::Escape);
        key(&mut bench, Code::Escape);
        assert!(tool_menu(&bench).is_none(), "closed");
        assert!(ran(&mut bench).is_empty(), "nothing run");
    }

    /// The tool menu opened by a right click at `at`: its columns.
    fn right_menu(bench: &mut Bench, at: Point) -> Vec<(Rect, Option<String>)> {
        press_at(bench, at, PointerButton::Secondary, false);
        tool_menu(bench).expect("the menu open")
    }

    /// Down in the open tool menu until the row titled `title` is marked.
    fn down_to(bench: &mut Bench, title: &str) {
        for _ in 0..8 {
            key(bench, Code::ArrowDown);
            let menu = tool_menu(bench).expect("the menu open");
            if menu[0].1.as_deref() == Some(title) {
                return;
            }
        }
        panic!("no row {title}");
    }

    /// `test.menus`: a tool whose right click answers one row and one submenu of two rows, the
    /// first with a color.
    struct Menus;

    /// The color of the row "Two".
    const TWO: [u8; 3] = [200, 30, 90];

    impl Tool for Menus {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                id: "test.menus",
                chord: None,
                icon: Icon("M5 5H19V19H5Z"),
                toolbar: None,
                shape: ifpdf_view_commands::PointerShape::default(),
            }
        }

        fn pointer(&mut self, _: &mut ToolContext<'_>, e: &PointerEvent) -> Reply {
            let row = |label: &str| ifpdf_view_commands::MenuEntry::Run {
                label: plain(label),
                run: invocation("test.row", json!({ "row": label })),
                checked: None,
                swatch: (label == "Two").then_some(TWO),
            };
            match (e.kind, e.button) {
                (PointerKind::Down, Some(ifpdf_view_commands::Button::Secondary)) => Reply::Handled,
                (PointerKind::Up, Some(ifpdf_view_commands::Button::Secondary)) => {
                    let more = ifpdf_view_commands::MenuEntry::Submenu {
                        label: plain("More"),
                        entries: vec![row("Two"), row("Three")],
                    };
                    Reply::Menu(vec![row("One"), more])
                }
                _ => Reply::Ignored,
            }
        }
    }

    struct Menuing;

    impl Extension for Menuing {
        fn name(&self) -> &'static str {
            "menuing"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.tool(Box::new(|| Box::new(Menus)))?;
            r.texts(Language::ENGLISH, "tool-test-menus = Menus\n")
        }
    }

    /// the picker of the gauge's color opened from the
    /// options bar's swatch, the gauge in hand over the stub. In 1200 × 750 it stands titled by
    /// the tool with its blue, its top left at the swatch's lower left. In a window 40 lower than
    /// the picker under the swatch needs, it stands at the swatch's left, its bottom 4 above the
    /// window's.
    #[test]
    fn the_picker_from_the_bar_swatch() {
        let opens = json!({ "id": "gauge.color", "settings": {} });
        let open = |height: u32| {
            let (mut bench, file) = inks_bench(1200, height);
            let gauge = json!({ "id": "view.gauge" });
            run(&mut bench, TOOL_PICK.as_str(), gauge);
            let swatch = bound(&bench, Part::Options, MARK_PICKER, opens.clone());
            let at = rect(&bench, swatch);
            click(&mut bench, swatch);
            (bench, file, at)
        };
        let (bench, _file, swatch) = open(750);
        let shown = data(&bench).picker.expect("the picker open");
        let Form::Mark(pick) = &shown.form else {
            panic!("a mark's: {:?}", shown.form);
        };
        let title = crate::content::text(bench.shell.texts(), &pick.title);
        let blue = [0, 70, 255];
        assert_eq!((title.as_str(), shown.current), ("Size Gauge", Some(blue)));
        let origin = picker_box(&bench).origin();
        let corner = Point::new(swatch.x0, swatch.y1);
        assert!((origin - corner).hypot() <= 1.0, "{origin:?} at {corner:?}");

        let height = swatch.y1 + picker_size(&bench).height - 40.0;
        let (bench, _file, swatch) = open(height.round() as u32);
        let origin = picker_box(&bench).origin();
        let bottom = origin.y + picker_size(&bench).height;
        assert!(
            (origin.x - swatch.x0).abs() <= 1.0,
            "{origin:?} at {swatch:?}"
        );
        let floor = height.round() - 4.0;
        assert!((bottom - floor).abs() <= 1.0, "{bottom} at {floor}");
    }

    /// The pictures of the sizes an extension gives:
    /// `gauge_2_document`, English, a band of one held, the plate with its document under the
    /// field; `gauge_3_regions`, Russian, the list open on the second tab under two sizes of the
    /// user's.
    #[test]
    fn the_gauges_regions_pictures() {
        let (mut bench, _file) = sizes_bench(1200, 750);
        run(&mut bench, "view.zoom.set", json!({ "scale": 1.5 }));
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.gauge" }),
        );
        // The label's last line, the type size, is asked for.
        run(&mut bench, "gauge.estimate", json!({ "on": true }));
        run(&mut bench, "gauge.show", json!({ "rule": SMALL }));
        let surface = rect(&bench, bench.harness.get_widget(view::SURFACE).id());
        let at = surface.center();
        click_at(&mut bench, (at.x, at.y));
        let marks = bench.shell.shown(bench.window).overlay;
        let band = |mark: &ifpdf_view_commands::Mark| {
            matches!(mark.shape, ifpdf_view_commands::Shape::Band { .. })
        };
        assert_eq!(
            marks.iter().filter(|mark| band(mark)).count(),
            1,
            "a band held"
        );
        bench.harness.mouse_move((1100.0, 700.0));
        pump(&mut bench);
        assert_render_snapshot!(bench.harness, "gauge_2_document");

        let (mut bench, _file) = sizes_bench(1200, 750);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.gauge" }),
        );
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        run(&mut bench, "gauge.keep", json!({ "size": 1.5 }));
        run(
            &mut bench,
            "gauge.name",
            json!({ "place": 1, "name": "Клиент" }),
        );
        run(&mut bench, "gauge.keep", json!({ "size": 2.5 }));
        run(&mut bench, TAB, json!({ "tab": "second" }));
        run(&mut bench, "gauge.show", json!({ "rule": INCH }));
        open_list(&mut bench);
        assert_render_snapshot!(bench.harness, "gauge_3_regions");
    }

    /// Objects open on the written sheet's page 1,
    /// the block and its column of copies unfolded, the turned copy selected (its
    /// properties with "not checked" rows), the pointer over the next copy's row: that copy's box
    /// lit, not the selected one's.
    #[test]
    fn the_objects_tree_picture() {
        use ifpdf_view_qc::layout::keys as k;
        let sheet =
            ifpdf_view_document::testing::layout_pdf(&ifpdf_view_document::testing::LayoutKeys {
                layout: k::LAYOUT,
                data: k::DATA,
                class: k::CLASS,
                content_flag: k::CONTENT_FLAG,
                param: k::PARAM,
                param_name: k::PARAM_NAME,
                item: k::ITEM,
                graphic: k::GRAPHIC,
                trim_size: k::TRIM_SIZE,
                margins: k::MARGINS,
                editor: k::EDITOR,
                properties: k::PROPERTIES,
                name: k::NAME,
                alias: k::ALIAS,
                die_shape: k::DIE_SHAPE,
                die_trim: k::DIE_TRIM,
                bleed: k::BLEED,
                page: k::PAGE,
                time_stamp: k::TIME_STAMP,
                object_name: k::OBJECT_NAME,
                grid: k::GRID,
                count: k::COUNT,
                link: k::LINK,
                address: k::ADDRESS,
            });
        let mut bench = bench(Arc::new(EngineRender), 1200, 900);
        let file = File::named("objects", "sheet.pdf", &sheet.bytes);
        open(&mut bench, &file);
        run(&mut bench, "window.drawer", json!({ "id": "view.objects" }));
        pump(&mut bench);
        // Each of these forms is placed once: its placement 0.
        let node = |name: &str| json!({ "form": sheet.id(name), "placement": 0 });
        for name in ["block", "column_group"] {
            let mut fold = node(name);
            fold["folded"] = json!(false);
            run(&mut bench, "objects.fold", fold);
        }
        run(&mut bench, "objects.select", node("k2"));
        pump(&mut bench);
        let rows = bench.find_hover("objects.highlight", &node("k3"));
        assert_eq!(rows.len(), 1, "the row of Column 3");
        bench.hover(rows[0]);
        assert_render_snapshot!(bench.harness, "objects_1_tree");
    }




    fn three_presses(bench: &mut Bench) {
        run(bench, "app.language", json!({ "language": "en" }));
        run(bench, "gauge.clear", json!({}));
        run(bench, "gauge.show", json!({ "size": 0 }));
        run(bench, "view.zoom.set", json!({ "scale": 4 }));
        let on_page = |bench: &Bench, at: Point| {
            let surface = rect(bench, bench.harness.get_widget(view::SURFACE).id());
            let view = bench.shell.session().view(bench.window).expect("a view");
            let on = view.user_point([at.x - surface.x0, at.y - surface.y0]);
            assert!(on.is_some(), "{at:?}: on the page");
        };
        let bands = |bench: &Bench| {
            let marks = bench.shell.shown(bench.window).overlay;
            let band = |mark: &&ifpdf_view_commands::Mark| {
                matches!(mark.shape, ifpdf_view_commands::Shape::Band { .. })
            };
            marks.iter().filter(band).count()
        };
        let hint = laid(bench).plate.first().expect("the hint").1.center();
        on_page(bench, hint);
        assert_eq!(bands(bench), 0, "nothing held");
        click_at(bench, (hint.x, hint.y));
        assert_eq!(bands(bench), 1, "the hint's plate lets the press through");
        named(bench, NamedKey::Escape);
        run(bench, "gauge.clear", json!({}));
        run(bench, "gauge.show", json!({ "rule": SMALL }));
        ran(bench);
        let ground = laid(bench).ground.expect("the document's plate");
        let on = Point::new(ground.x0 + 4.0, ground.center().y);
        on_page(bench, on);
        click_at(bench, (on.x, on.y));
        assert_eq!(ran(bench), [], "the document's plate takes the press");
        let beside = Point::new(ground.x1 + 4.0, ground.center().y);
        on_page(bench, beside);
        click_at(bench, (beside.x, beside.y));
        let ids: Vec<String> = ran(bench).into_iter().map(|run| run.id).collect();
        assert_eq!(ids, ["gauge.set"], "4 beside the plate");
    }

    /// the gauge's two fields: what Enter and Tab run, a row of the list, a chord taken from
    /// either with its text taken first and the value in effect shown again.
    #[test]
    fn the_gauges_fields() {
        let (mut bench, _file) = sizes_bench(1200, 750);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.gauge" }),
        );
        let typed = |bench: &mut Bench, field: usize, text: &str| -> Vec<Invocation> {
            let at = rect(bench, gauge_fields(bench)[field]);
            click_at(bench, (at.x0 + 20.0, at.center().y));
            type_text(bench, text);
            ran(bench);
            named(bench, NamedKey::Enter);
            ran(bench)
        };
        // the field of degrees, its sign and its "°" read; out of range or
        // no number nothing; emptied, Enter takes the angle from the artwork and Tab nothing.
        let degrees = |bench: &mut Bench, text: &str, key: NamedKey| -> Vec<Invocation> {
            let field = gauge_field(bench, "degrees");
            let at = rect(bench, field);
            click_at(bench, (at.x0 + 20.0, at.center().y));
            if text.is_empty() {
                named(bench, NamedKey::Backspace);
            } else {
                type_text(bench, text);
            }
            ran(bench);
            named(bench, key);
            ran(bench)
        };
        let angle = |a: f64| invocation("gauge.show", json!({ "angle": a }));
        let take = invocation("gauge.show", json!({ "take": true }));
        let field = gauge_field(&mut bench, "degrees");
        assert_eq!(entry_text(&bench, field), "0.00°");
        for (text, a) in [("24", 24.0), (".5", 0.5), ("-30°", -30.0), ("−30", -30.0)] {
            assert_eq!(
                degrees(&mut bench, text, NamedKey::Enter),
                [angle(a)],
                "{text}"
            );
        }
        for text in ["200", "x"] {
            assert_eq!(degrees(&mut bench, text, NamedKey::Enter), [], "{text}");
        }
        assert_eq!(degrees(&mut bench, "", NamedKey::Tab), [], "left empty");
        assert_eq!(
            degrees(&mut bench, "", NamedKey::Enter),
            std::slice::from_ref(&take)
        );
        // The angle's button pressed while it is on, found by its name.
        run(&mut bench, "gauge.show", json!({ "take": true }));
        ran(&mut bench);
        bench.harness.redraw();
        let buttons = under::<IconButton>(&bench, bench.harness.get_widget(OPTIONS_ROW).id());
        let button = buttons
            .into_iter()
            .find(|id| field_name(&bench, *id) == "Angle");
        let at = rect(&bench, button.expect("Angle")).center();
        click_at(&mut bench, (at.x, at.y));
        assert_eq!(ran(&mut bench), [take], "Angle pressed while chosen");
        run(&mut bench, "gauge.show", json!({ "angle": 0.0 }));

        let show = |size: f64| invocation("gauge.show", json!({ "size": size, "unit": "mm" }));
        assert_eq!(entry_text(&bench, gauge_fields(&bench)[0]), "Free");
        assert_eq!(typed(&mut bench, 0, "1.5"), [show(1.5)]);
        assert_eq!(entry_text(&bench, gauge_fields(&bench)[0]), "1.50 mm");
        run(&mut bench, "gauge.show", json!({ "size": 0 }));
        assert_eq!(typed(&mut bench, 0, "1,5 mm"), [show(1.5)]);
        // A unit typed is the command's, whatever is shown.
        let unit =
            |size: f64, unit: &str| invocation("gauge.show", json!({ "size": size, "unit": unit }));
        assert_eq!(typed(&mut bench, 0, "1/16 in"), [unit(0.0625, "in")]);
        run(&mut bench, "view.units", json!({ "unit": "in" }));
        assert_eq!(typed(&mut bench, 0, "1.2 mm"), [unit(1.2, "mm")]);
        run(&mut bench, "view.units", json!({ "unit": "mm" }));
        run(&mut bench, "gauge.show", json!({ "size": 1.5 }));
        for text in ["abc", "1.50 mm"] {
            assert_eq!(
                typed(&mut bench, 0, text),
                [],
                "{text}: no number, or the same"
            );
            assert_eq!(entry_text(&bench, gauge_fields(&bench)[0]), "1.50 mm");
        }
        // Tab takes the typed length as Enter does, a whole and its fraction
        // by a hyphen too.
        let at = rect(&bench, gauge_fields(&bench)[0]);
        click_at(&mut bench, (at.x0 + 20.0, at.center().y));
        type_text(&mut bench, "1-1/2 in");
        ran(&mut bench);
        named(&mut bench, NamedKey::Tab);
        assert_eq!(ran(&mut bench), [unit(1.5, "in")], "Tab");

        // The list, and a pick from it.
        let field = gauge_fields(&bench)[0];
        let at = rect(&bench, field);
        click_at(&mut bench, (at.x1 - 10.0, at.center().y));
        let list = bench.harness.get_widget_with_id(field);
        let list = list.downcast::<ZoomField>().unwrap().inner().list();
        let list = list.expect("the chevron opens the list");
        let said = |id: &WidgetId| {
            let label = bench.harness.get_widget_with_id(*id);
            label
                .downcast::<Label>()
                .unwrap()
                .inner()
                .text()
                .to_string()
        };
        let labels = under::<Label>(&bench, list);
        let texts: Vec<String> = labels.iter().map(said).collect();
        let expected = [
            "Free",
            "Test text",
            "2.00 mm",
            "Test figures",
            "2.00 mm",
            "Test mark",
            "5.00 mm",
            "Test tab one",
            "Test tab two",
        ];
        assert_eq!(texts, expected);
        let row = rect(&bench, labels[1]).center();
        click_at(&mut bench, (row.x, row.y));
        let pick = json!({ "rule": SMALL });
        assert_eq!(ran(&mut bench), [invocation("gauge.show", pick)]);
        assert_eq!(
            gauge_fields(&bench).len(),
            1,
            "a size given has no name to give"
        );

        // The name, empty at first, then both fields under a chord.
        run(&mut bench, "gauge.keep", json!({ "size": 1.5 }));
        assert_eq!(
            gauge_fields(&bench).len(),
            3,
            "the size, the name, the note"
        );
        let name = json!({ "place": 1, "name": "Cap" });
        assert_eq!(
            typed(&mut bench, 1, "Cap"),
            [invocation("gauge.name", name)]
        );
        assert_eq!(entry_text(&bench, gauge_fields(&bench)[1]), "Cap");
        // A chord takes the typed text first, then runs: 7 mm is no size kept, so
        // it has no name; 7 mm at three digits in inches is 0.276. Then the kept size again.
        let name = json!({ "place": 1, "name": "7" });
        let size = json!({ "size": 1.5, "unit": "mm" });
        for (field, then, shown) in [
            (
                0,
                invocation("gauge.show", json!({ "size": 7, "unit": "mm" })),
                vec!["0.276 in"],
            ),
            (1, invocation("gauge.name", name), vec!["4.25 pt", "7", ""]),
        ] {
            let at = rect(&bench, gauge_fields(&bench)[field]);
            click_at(&mut bench, (at.x0 + 20.0, at.center().y));
            type_text(&mut bench, "7");
            ran(&mut bench);
            chord(&mut bench, Code::KeyU, "u", primary());
            let units = Invocation::bare("view.units");
            assert_eq!(ran(&mut bench), [then, units], "{field}");
            let now: Vec<String> = (gauge_fields(&bench).into_iter())
                .map(|field| entry_text(&bench, field))
                .collect();
            assert_eq!(now, shown, "{field}");
            run(&mut bench, "gauge.show", size.clone());
        }

        // the places. The second tab clicked runs its giver's command; the
        // same list stays open, as wide, with that tab's rows; Left goes a place back; a row
        // there runs its rule.
        let list = open_list(&mut bench);
        let sides = |bench: &Bench| {
            let at = list_box(bench, list);
            [at.x0, at.x1]
        };
        let wide = sides(&bench);
        ran(&mut bench);
        click_row(&mut bench, list, "Test tab two");
        let tab = |id: &str| invocation(TAB, json!({ "tab": id }));
        assert_eq!(ran(&mut bench), [tab("second")]);
        assert_eq!(the_list(&bench), Some(list), "the same list stays open");
        assert_eq!(sides(&bench), wide, "as wide");
        let texts = list_texts(&bench, list);
        assert!(texts.contains(&"Test panel".to_string()));
        assert!(!texts.contains(&"Test text".to_string()));
        named(&mut bench, NamedKey::ArrowLeft);
        assert_eq!(ran(&mut bench), [tab("first")]);
        assert_eq!(the_list(&bench), Some(list), "Left");
        click_row(&mut bench, list, "Test text");
        let rule = |id: &str| invocation("gauge.show", json!({ "rule": id }));
        assert_eq!(ran(&mut bench), [rule(SMALL)]);

        // The document's link asks the system for the address its tooltip shows, for this window.
        let link = under::<Link>(&bench, bench.harness.get_widget(OPTIONS_ROW).id());
        let [link] = link[..] else {
            panic!("one link: {link:?}")
        };
        let tip = (bench.harness.get_widget_with_id(link))
            .downcast::<Link>()
            .unwrap()
            .inner()
            .tip()
            .to_string();
        bench.asked();
        let at = rect(&bench, link).center();
        click_at(&mut bench, (at.x, at.y));
        let ids: Vec<String> = ran(&mut bench).into_iter().map(|run| run.id).collect();
        assert_eq!(ids, [GIVEN_DOCUMENT]);
        let asked = bench.asked();
        assert!(
            matches!(
                &asked[..],
                [WindowRequest::Browse { window, address }]
                    if *window == bench.window && *address == tip
            ),
            "{asked:?} for {tip}"
        );

        // 20 sizes kept: the list ends in the window and scrolls; Up from the first row, Free,
        // shows the last one, and a click on it runs that one.
        for place in 0..20 {
            let mm = 1.0 + f64::from(place) / 10.0;
            run(&mut bench, "gauge.keep", json!({ "size": mm }));
        }
        run(&mut bench, "gauge.show", json!({ "size": 0 }));
        let list = open_list(&mut bench);
        assert!(list_box(&bench, list).y1 <= 750.0 - 4.0, "in the window");
        named(&mut bench, NamedKey::ArrowUp);
        ran(&mut bench);
        click_row(&mut bench, list, "Test mark");
        assert_eq!(ran(&mut bench), [rule(MARK)]);

        // In Russian a size given as a fraction of an inch is one the field reads back; at 760 wide
        // the list ends 4 before the window's edge.
        //
        let (mut bench, _file) = sizes_bench(760, 750);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.gauge" }),
        );
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        run(&mut bench, "gauge.show", json!({ "rule": INCH }));
        let field = gauge_fields(&bench)[0];
        assert_eq!(entry_text(&bench, field), "1/16\"");
        let at = rect(&bench, field);
        click_at(&mut bench, (at.x0 + 20.0, at.center().y));
        type_text(&mut bench, "1/8 дюйм");
        ran(&mut bench);
        named(&mut bench, NamedKey::Enter);
        let eighth = invocation("gauge.show", json!({ "size": 0.125, "unit": "in" }));
        assert_eq!(ran(&mut bench), [eighth]);
        let list = open_list(&mut bench);
        assert_eq!(list_box(&bench, list).x1, 760.0 - 4.0);
    }

    /// The gauge's size list, open.
    fn the_list(bench: &Bench) -> Option<WidgetId> {
        let field = bench.harness.get_widget_with_id(gauge_fields(bench)[0]);
        field.downcast::<ZoomField>().unwrap().inner().list()
    }

    /// The gauge's size list opened by its chevron.
    fn open_list(bench: &mut Bench) -> WidgetId {
        let at = rect(bench, gauge_fields(bench)[0]);
        click_at(bench, (at.x1 - 10.0, at.center().y));
        the_list(bench).expect("the chevron opens the list")
    }

    /// A list's box in the window.
    fn list_box(bench: &Bench, list: WidgetId) -> Rect {
        let list = bench.harness.get_widget_with_id(list);
        list.downcast::<ZoomList>().unwrap().inner().boxed()
    }

    /// The texts of a list's rows and places.
    fn list_texts(bench: &Bench, list: WidgetId) -> Vec<String> {
        let text = |id: &WidgetId| {
            let label = bench.harness.get_widget_with_id(*id);
            label
                .downcast::<Label>()
                .unwrap()
                .inner()
                .text()
                .to_string()
        };
        under::<Label>(bench, list).iter().map(text).collect()
    }

    /// A click on the middle of the row or place of a list that says `text`.
    fn click_row(bench: &mut Bench, list: WidgetId, text: &str) {
        let labels = under::<Label>(bench, list);
        let at = list_texts(bench, list).iter().position(|one| one == text);
        let label = labels[at.unwrap_or_else(|| panic!("{text} in the list"))];
        let at = rect(bench, label).center();
        click_at(bench, (at.x, at.y));
    }

    /// The toolbar's units.
    fn units_button(bench: &Bench) -> WidgetId {
        (bench.state.bound.iter())
            .find_map(|(part, id, bound)| match bound {
                Bound::Split(_) if *part == Part::Toolbar => Some(*id),
                _ => None,
            })
            .expect("one units' button")
    }

    /// The middle of the chevron of the toolbar's units.
    fn units_chevron(bench: &Bench) -> Point {
        let at = rect(bench, units_button(bench));
        Point::new(at.x1 - 10.0, at.center().y)
    }

    /// a click on the toolbar's units goes between millimeters and inches, from
    /// points back to the last of the two; the chevron's list picks any of the three. A number typed
    /// in the gauge's field is taken by the click in the unit shown then, before the unit changes.
    ///
    #[test]
    fn the_units_button() {
        let (mut bench, _file) = inks_bench(1200, 750);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.gauge" }),
        );
        run(&mut bench, "gauge.show", json!({ "size": 1.2 }));
        let shown = |bench: &Bench| {
            let [face] = under::<Elided>(bench, units_button(bench))[..] else {
                panic!("one face");
            };
            let face = label_text(&bench.harness.get_widget_with_id(face)).expect("a text");
            (face, entry_text(bench, gauge_fields(bench)[0]))
        };
        let of = |face: &str, size: &str| (face.to_string(), size.to_string());
        let (mm, inches, points) = (
            of("mm", "1.20 mm"),
            of("in", "0.047 in"),
            of("pt", "3.40 pt"),
        );
        let press = |bench: &mut Bench| {
            let at = rect(bench, units_button(bench));
            click_at(bench, (at.x0 + 12.0, at.center().y));
            shown(bench)
        };
        let pick = |bench: &mut Bench, name: &str| {
            let at = units_chevron(bench);
            click_at(bench, (at.x, at.y));
            let units = bench.harness.get_widget_with_id(units_button(bench));
            let list = units.downcast::<ZoomField>().unwrap().inner().list();
            let rows = under::<Label>(bench, list.expect("the chevron opens the list"));
            let named = |row: &&WidgetId| {
                label_text(&bench.harness.get_widget_with_id(**row)).is_some_and(|row| row == name)
            };
            let row = rect(bench, *rows.iter().find(named).expect("the row")).center();
            click_at(bench, (row.x, row.y));
            shown(bench)
        };
        assert_eq!(shown(&bench), mm);
        assert_eq!(press(&mut bench), inches);
        assert_eq!(press(&mut bench), mm);
        assert_eq!(pick(&mut bench, "Points"), points);
        assert_eq!(press(&mut bench), mm, "back to the last of the two");
        assert_eq!(press(&mut bench), inches);
        assert_eq!(pick(&mut bench, "Points"), points);
        assert_eq!(press(&mut bench), inches, "back to the last of the two");

        let at = rect(&bench, gauge_fields(&bench)[0]);
        click_at(&mut bench, (at.x0 + 20.0, at.center().y));
        type_text(&mut bench, "5");
        assert_eq!(entry_text(&bench, gauge_fields(&bench)[0]), "5");
        ran(&mut bench);
        // 5 in is 127 mm.
        assert_eq!(press(&mut bench), of("mm", "127.00 mm"));
        let (size, to) = (json!({ "size": 5, "unit": "in" }), json!({ "unit": "mm" }));
        let taken = invocation("gauge.show", size);
        assert_eq!(ran(&mut bench), [taken, invocation("view.units", to)]);

        // in Russian, where one unit's word is far wider, each stands at the arrow,
        // and the button is as wide with every one. Defect: a word away from its arrow.
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        let mut boxes = Vec::new();
        for unit in ["mm", "in", "pt"] {
            run(&mut bench, "view.units", json!({ "unit": unit }));
            let button = units_button(&bench);
            let [face] = under::<Elided>(&bench, button)[..] else {
                panic!("one face");
            };
            let word = label_text(&bench.harness.get_widget_with_id(face)).expect("a text");
            let width = bench.harness.edit_widget_with_id(face, |mut face| {
                let mut styles = StyleSet::new(theme::TEXT_SIZE_NORMAL);
                theme::default_text_styles(&mut styles);
                let (font, layout) = face.ctx.text_contexts();
                f64::from(lay_text(font, layout, &styles, &word, None).width())
            });
            let at = rect(&bench, button);
            // The arrow's room is 20 wide, twice what its middle is from the button's edge.
            let arrow = 2.0 * units_chevron(&bench).x - at.x1;
            let gap = arrow - (rect(&bench, face).x0 + width);
            assert!((0.0..=1.0).contains(&gap), "{word}: {gap} to the arrow");
            boxes.push((at, word));
        }
        let [(one, a), (two, b), (three, c)] = &boxes[..] else {
            panic!("three units");
        };
        assert!(one == two && two == three, "{boxes:?}");
        assert!(a != b && b != c, "three words: {boxes:?}");
    }

    /// with nothing put, the line hanging on the pointer goes when the
    /// pointer leaves the document for the bar. A drag by the middle button, the Hand's, keeps it
    /// until its release there.
    #[test]
    fn the_gauge_leaves_the_document() {
        use ifpdf_view_commands::Shape;
        let (mut bench, _file) = inks_bench(1200, 750);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.gauge" }),
        );
        let lines = |bench: &Bench| {
            let overlay = bench.shell.shown(bench.window).overlay;
            let band = |mark: &&ifpdf_view_commands::Mark| matches!(mark.shape, Shape::Band { .. });
            overlay.iter().filter(band).count()
        };
        // The bar's first row: the widget reaches down over the document.
        let bar = rect(&bench, bench.harness.get_widget(OPTIONS_ROW).id());
        let on_bar = Point::new(bar.center().x, bar.y0 + super::OPTIONS / 2.0);
        let on_page = Point::new(on_bar.x, 420.0);
        for middle in [false, true] {
            bench.harness.mouse_move(on_page);
            pump(&mut bench);
            assert_eq!(lines(&bench), 1, "over the document");
            let button = Some(PointerButton::Auxiliary);
            if middle {
                bench.harness.mouse_button_press(button);
                pump(&mut bench);
            }
            bench.harness.mouse_move(on_bar);
            pump(&mut bench);
            assert_eq!(lines(&bench), usize::from(middle), "on the bar");
            if middle {
                bench.harness.mouse_button_release(button);
                pump(&mut bench);
                assert_eq!(lines(&bench), 0, "released there");
            }
        }
    }

    /// a page change rebuilds the Document drawer's Page row, not the
    /// drawer: the label "PDF/X claim" keeps its widget.
    #[test]
    fn a_page_change_keeps_the_section() {
        let file = File::new("keep", &ifpdf_view_document::testing::info_pdf());
        let mut bench = bench(Arc::new(Stub), 1200, 750);
        open(&mut bench, &file);
        run(
            &mut bench,
            WINDOW_DRAWER.as_str(),
            json!({ "id": "view.document" }),
        );
        let before = label_id(&bench, DRAWER, "PDF/X claim");
        run(&mut bench, "view.page.next", json!({}));
        assert!(labels(&bench, DRAWER).contains(&"2 / 2".to_string()));
        assert_eq!(label_id(&bench, DRAWER, "PDF/X claim"), before);
    }

    /// Boxes of ±1e9 points (the trim, dashed, with its top edge at 10 points, across the area),
    /// a crop box of ±0.75e308 points whose corners at
    /// 150 % are finite but whose width overflows, and an art box with a NaN
    /// and an infinite coordinate.
    fn extreme_boxes() -> ifpdf_view_drawing::PageBoxes {
        use ifpdf_view_drawing::{ShownBox, ShownRect};
        let huge = ShownBox {
            rect: ShownRect {
                left: -1e9,
                top: -1e9,
                right: 1e9,
                bottom: 1e9,
            },
            declared: true,
        };
        let trim = ShownBox {
            rect: ShownRect {
                top: 10.0,
                ..huge.rect
            },
            declared: true,
        };
        let overflowing = ShownBox {
            rect: ShownRect {
                left: -0.75e308,
                top: 10.0,
                right: 0.75e308,
                bottom: 0.75e308,
            },
            declared: true,
        };
        let broken = ShownBox {
            rect: ShownRect {
                left: f64::NAN,
                top: 0.0,
                right: f64::INFINITY,
                bottom: 10.0,
            },
            declared: true,
        };
        ifpdf_view_drawing::PageBoxes {
            media: huge,
            crop: overflowing,
            bleed: huge,
            trim,
            art: broken,
            rotate: 0,
            user_unit: 1.0,
            device: [1.0, 0.0, 0.0, -1.0, 0.0, 0.0],
        }
    }

    /// A stub whose every page has [`extreme_boxes`].
    struct Extreme;

    impl Render for Extreme {
        fn plates(
            &self,
            d: &ifpdf_view_document::Document,
            r: &ifpdf_view_drawing::PlatesRequest,
        ) -> Result<Vec<ifpdf_view_drawing::Tile>, ifpdf_view_drawing::DrawError> {
            ifpdf_view_drawing::testing::plates(d.hash(), self.raster(d, r.page, r.ppi)?, r)
        }

        fn composite(
            &self,
            d: &ifpdf_view_document::Document,
            t: &ifpdf_view_drawing::Tile,
            s: &ifpdf_view_drawing::ShownInks,
        ) -> Result<ifpdf_view_drawing::Composite, ifpdf_view_drawing::DrawError> {
            Stub.composite(d, t, s)
        }

        fn swatch(
            &self,
            d: &ifpdf_view_document::Document,
            e: [u16; 4],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            Stub.swatch(d, e)
        }

        fn from_lab(
            &self,
            d: &ifpdf_view_document::Document,
            lab: [f32; 3],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            Stub.from_lab(d, lab)
        }

        fn to_lab(
            &self,
            d: &ifpdf_view_document::Document,
            rgb: [u8; 3],
        ) -> Result<[f32; 3], ifpdf_view_drawing::DrawError> {
            Stub.to_lab(d, rgb)
        }

        fn size(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
        ) -> Result<[f64; 2], ifpdf_view_drawing::DrawError> {
            Stub.size(d, page)
        }

        fn raster(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
            ppi: u32,
        ) -> Result<(u32, u32), ifpdf_view_drawing::DrawError> {
            Stub.raster(d, page, ppi)
        }

        fn boxes(
            &self,
            _: &ifpdf_view_document::Document,
            _: usize,
        ) -> Result<ifpdf_view_drawing::PageBoxes, ifpdf_view_drawing::DrawError> {
            Ok(extreme_boxes())
        }
    }

    /// The overlay of boxes of extreme or non-finite size draws, without a panic, within a time
    /// bound: only what the area shows is stroked, and every
    /// stroke at the view's scale is finite.
    #[test]
    fn extreme_boxes_draw_in_time() {
        let file = File::new("extreme", &three_pages());
        let mut bench = bench(Arc::new(Extreme), 1200, 750);
        open(&mut bench, &file);
        run(&mut bench, "view.zoom.set", json!({ "scale": 1.5 }));
        run(&mut bench, "view.boxes", json!({}));
        let view = bench.shell.session().view(bench.window).expect("a view");
        let area = view.area();
        let area = Rect::new(0.0, 0.0, area.width, area.height);
        let [x, y] = view.origin();
        let map =
            masonry::kurbo::Affine::translate((x, y)) * masonry::kurbo::Affine::scale(view.scale());
        let strokes = crate::surface::box_strokes(&extreme_boxes(), map, area);
        assert!(!strokes.is_empty(), "the trim's top edge crosses the area");
        for (line, stroke, _) in &strokes {
            assert!(
                line.p0.is_finite() && line.p1.is_finite() && stroke.dash_offset.is_finite(),
                "a stroke is not finite: {line:?}, phase {}",
                stroke.dash_offset
            );
        }
        let start = std::time::Instant::now();
        let _ = bench.harness.render();
        let took = start.elapsed();
        assert!(
            took < std::time::Duration::from_secs(5),
            "the overlay took {took:?}"
        );
    }

    /// the box over live text stands clear of a held band's label, laid out
    /// in the same frame: the surface lays the label out first and adds its place to the box's
    /// `clear`. The stub draws; the letters' job reads the document.
    #[test]
    fn the_letter_box_clears_the_label() {
        use ifpdf_view_commands::PointerKind;
        use ifpdf_view_document::testing::{LETTERS_TYPE, letters_pdf};
        let file = File::new("letters", &letters_pdf());
        let mut bench = bench(Arc::new(Stub), 1200, 750);
        open(&mut bench, &file);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.gauge" }),
        );
        // The label's last line, the type size, is asked for.
        run(&mut bench, "gauge.estimate", json!({ "on": true }));
        let view = |bench: &Bench| bench.shell.session().view(bench.window).cloned().unwrap();
        // Inside "Type", above its baseline.
        let [x, y] = LETTERS_TYPE;
        let shown = view(&bench).shown_point(x + 1.5, y + 3.0).unwrap();
        let mut start = crate::hang_tests::start();
        let held = |bench: &Bench| {
            let session = bench.shell.session();
            session.gauge_letter(bench.window, shown).is_some()
        };
        while !held(&bench) {
            let began = std::time::Instant::now();
            pump(&mut bench);
            if held(&bench) {
                break;
            }
            start.check("the list is held");
            let stalled = start.stalled(&mut bench.shell, began, false);
            assert!(
                !stalled,
                "the list is held: nothing runs and no wake is armed"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let over = view(&bench).area_point(shown).unwrap();
        mouse(&mut bench, PointerKind::Move, false, over, false);
        bench.harness.render();
        let surface = bench.harness.get_widget(crate::view::SURFACE);
        let alone = surface.inner().popup_rect().expect("the box, nothing put");
        // A level band whose second line, where its label stands, runs along the box's bottom; its
        // first line 40 pixels lower, so the label stands up, over the box.
        let now = view(&bench);
        let user = |at: [f64; 2]| now.user_point(at).unwrap();
        let bottom = [alone.center().x, alone.y1];
        let (from, to) = (user([bottom[0], bottom[1] + 40.0]), user(bottom));
        run(
            &mut bench,
            "gauge.set",
            json!({ "page": 1, "from_x": from.x, "from_y": from.y, "to_x": to.x, "to_y": to.y }),
        );
        bench.harness.render();
        let surface = bench.harness.get_widget(crate::view::SURFACE);
        let label = surface.inner().label_rect().expect("the band's label");
        let popup = surface.inner().popup_rect().expect("the box, a band held");
        assert!(
            label.intersect(popup).area() < 1e-6,
            "the box {popup:?} meets the label {label:?}"
        );
    }

    /// `test.boxed`: a tool with nothing in its bar and a box that finds no room beside its target.
    struct Boxed;

    impl Tool for Boxed {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                id: "test.boxed",
                chord: None,
                icon: Icon("M5 5H19V19H5Z"),
                toolbar: None,
                shape: ifpdf_view_commands::PointerShape::default(),
            }
        }

        fn pointer(&mut self, _: &mut ToolContext<'_>, _: &PointerEvent) -> Reply {
            Reply::Ignored
        }

        fn popup(&self, _: &ToolView<'_>) -> Option<ifpdf_view_commands::Popup> {
            let target = [580.0, 596.0, 600.0, 616.0];
            Some(ifpdf_view_commands::Popup {
                rows: Content::Label(plain("Boxed")),
                width: 200.0,
                target,
                clear: vec![target, [500.0, 576.0, 520.0, 596.0]],
            })
        }
    }

    impl Extension for Boxed {
        fn name(&self) -> &'static str {
            "boxed"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.tool(Box::new(|| Box::new(Boxed)))?;
            r.texts(Language::ENGLISH, "tool-test-boxed = Boxed\n")
        }
    }





    #[test]
    fn a_tools_box_stands_under_what_lies_over_the_page() {
        use crate::frame::NOTICE;
        use crate::widgets::options::Ground;
        let surface_rect =
            |bench: &Bench| rect(bench, bench.harness.get_widget(crate::view::SURFACE).id());
        let file = File::new("boxed", &ifpdf_view_document::testing::inks_pdf());
        let mut bench = bench_with(Arc::new(Stub), 900, 750, &[&Boxed]);
        open(&mut bench, &file);
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "view.meter" }),
        );
        run(&mut bench, ZOOM_SET.as_str(), json!({ "scale": 5.0 }));
        let surface = surface_rect(&bench);
        // Two points in the place left of the last one and over it.
        let (right, bottom) = (surface.width() - 40.0, surface.height() - 40.0);
        for (n, (dx, dy)) in [(120.0, 40.0), (60.0, 40.0), (0.0, 0.0)].iter().enumerate() {
            let at = [right - dx, bottom - dy];
            mouse(&mut bench, PointerKind::Move, false, at, n > 0);
            mouse(&mut bench, PointerKind::Down, true, at, n > 0);
            mouse(&mut bench, PointerKind::Up, false, at, n > 0);
        }
        // The box in the window, and where the hint's last ground ends.
        let popup = |bench: &mut Bench| {
            bench.harness.render();
            let widget = bench.harness.get_widget(crate::view::SURFACE);
            let popup = widget.inner().popup_rect().expect("the box");
            popup + surface_rect(bench).origin().to_vec2()
        };
        let hint = |bench: &Bench| {
            let bar = bench.harness.get_widget(OPTIONS_ROW);
            (bar.children().into_iter())
                .filter(|child| child.downcast::<Ground>().is_some() && !child.ctx().is_stashed())
                .map(|row| rect(bench, row.id()).y1)
                .reduce(f64::max)
        };
        let clear = bench.shell.shown(bench.window).popup.expect("a box").clear;
        assert_eq!(clear.len(), 3, "three columns");
        let under_hint = popup(&mut bench);
        let ground = hint(&bench).expect("the hint lies over the page");
        let near = 0.0..20.0;
        assert!(near.contains(&(under_hint.y0 - ground)), "{under_hint:?}");

        std::fs::write(file.path(), b"%PDF-1.7\nno objects\n%%EOF\n").expect("the file");
        run(&mut bench, "file.reload", json!({}));
        let strip = bench.harness.get_widget(NOTICE);
        assert!(!strip.ctx().is_stashed(), "the strip is shown");
        let strip = rect(&bench, strip.id());
        let under_strip = popup(&mut bench);
        assert!(
            near.contains(&(under_strip.y0 - strip.y1)),
            "{under_strip:?}"
        );

        let [_, close] = bench.harness.get_widget(NOTICE).inner().buttons();
        crate::testing::press(&mut bench, close);
        pump(&mut bench);
        assert_eq!(popup(&mut bench), under_hint, "the strip closed");
        run(
            &mut bench,
            TOOL_PICK.as_str(),
            json!({ "id": "test.boxed" }),
        );
        assert_eq!(hint(&bench), None);
        let top = popup(&mut bench).y0 - surface.y0;
        assert!(near.contains(&top) && top < ground - surface.y0, "{top}");
    }


    pub(crate) fn inks_bench(width: u32, height: u32) -> (Bench, File) {
        let file = File::new("inks", &ifpdf_view_document::testing::inks_pdf());
        let mut bench = bench(Arc::new(Stub), width, height);
        open(&mut bench, &file);
        (bench, file)
    }

    /// As [`inks_bench`], beside the extension that gives the gauge a test's sizes.
    fn sizes_bench(width: u32, height: u32) -> (Bench, File) {
        let file = File::new("inks", &ifpdf_view_document::testing::inks_pdf());
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        registrar
            .guest_module(Arc::new(giver(&Arc::default())))
            .expect("the giver registers");
        let stub = Arc::new(Stub);
        let mut bench =
            testing::bench_at("ifPDF View", registrar, stub, (width, height), 1.0, None);
        open(&mut bench, &file);
        (bench, file)
    }

    /// The row of `ink` (its right click shows it alone).
    fn row_of(bench: &Bench, ink: &str) -> WidgetId {
        bench
            .state
            .bound
            .iter()
            .find_map(|(_, widget, bound)| match bound {
                Bound::Row {
                    context: Some(run), ..
                } if run.settings["ink"] == ink => Some(*widget),
                _ => None,
            })
            .unwrap_or_else(|| panic!("a row of {ink}"))
    }

    /// The swatch of `ink`'s row.
    fn swatch_of(bench: &Bench, ink: &str) -> WidgetId {
        bench
            .state
            .bound
            .iter()
            .find_map(|(_, widget, bound)| match bound {
                Bound::Swatch(run) if run.settings["ink"] == ink => Some(*widget),
                _ => None,
            })
            .unwrap_or_else(|| panic!("a swatch of {ink}"))
    }

    /// A press and release of `button` at a window point, Control held if `control`, then the
    /// driver's round.
    fn press_at(bench: &mut Bench, at: Point, button: PointerButton, control: bool) {
        press_counted(bench, at, button, control, 1);
    }

    /// [`press_at`] as the `count`-th of quick clicks.
    fn press_counted(
        bench: &mut Bench,
        at: Point,
        button: PointerButton,
        control: bool,
        count: u8,
    ) {
        bench.harness.mouse_move(at);
        for down in [true, false] {
            let mut state = PointerState {
                position: PhysicalPosition::new(at.x, at.y),
                scale_factor: 1.0,
                count,
                ..PointerState::default()
            };
            if control {
                state.modifiers = Modifiers::CONTROL;
            }
            if down {
                state.buttons.insert(button);
            }
            let event = PointerButtonEvent {
                pointer: PRIMARY_MOUSE,
                button: Some(button),
                state,
            };
            bench.harness.process_pointer_event(if down {
                Pointer::Down(event)
            } else {
                Pointer::Up(event)
            });
        }
        pump(bench);
    }

    /// a double click on a row whose command showed no place runs it at each press.
    #[test]
    fn a_double_click_on_a_row_without_a_place_is_two_clicks() {
        let (mut bench, _file) = inks_bench(1200, 750);
        let (row, runs) = (bench.state.bound.iter())
            .find_map(|(_, id, bound)| match bound {
                Bound::Row { run: Some(run), .. } => Some((*id, run.clone())),
                _ => None,
            })
            .expect("a row that runs a command");
        let at = rect(&bench, row);
        let at = Point::new(at.x0 + 60.0, at.center().y);
        ran(&mut bench);
        for count in [1, 2] {
            press_counted(&mut bench, at, PointerButton::Primary, false, count);
        }
        assert_eq!(ran(&mut bench), [runs.clone(), runs]);
    }

    /// a double click on the Zoom tool's button in the toolbar picks the tool and fits the
    /// page; one click, and two on the Hand, leave the zoom.
    #[test]
    fn a_double_click_on_the_zoom_tool_fits() {
        let (mut bench, _file) = inks_bench(1200, 750);
        let clicks = |bench: &mut Bench, tool: &str, counts: &[u8]| {
            run(bench, ZOOM_SET.as_str(), json!({ "scale": 4.0 }));
            for count in counts {
                // The first click rebuilds the buttons.
                let pick = json!({ "id": tool });
                let button = bound(bench, Part::Toolbar, "tool.pick", pick);
                let at = rect(bench, button).center();
                press_counted(bench, at, PointerButton::Primary, false, *count);
            }
            let session = bench.shell.session();
            let zoom = session.view(bench.window).expect("a view").zoom();
            assert_eq!(session.tool(bench.window), Some(tool));
            zoom
        };
        let (lens, hand) = (ifpdf_view_commands::MAGNIFIER, ifpdf_view_commands::HAND);
        assert_ne!(clicks(&mut bench, lens, &[1]), Zoom::Fit, "one click");
        assert_ne!(clicks(&mut bench, hand, &[1, 2]), Zoom::Fit, "the Hand");
        assert_eq!(clicks(&mut bench, lens, &[1, 2]), Zoom::Fit, "two clicks");
    }

    /// The open picker's box size, as its form makes it.
    fn picker_size(bench: &Bench) -> Size {
        let id = bench.state.picker.widget().expect("the picker is open");
        let widget = bench.harness.get_widget_with_id(id);
        widget
            .downcast::<Picker>()
            .expect("a picker")
            .inner()
            .size()
    }

    /// The open picker's box in the window.
    fn picker_box(bench: &Bench) -> Rect {
        let id = bench.state.picker.widget().expect("the picker is open");
        let widget = bench.harness.get_widget_with_id(id);
        let picker = widget.downcast::<Picker>().expect("a picker");
        let picker = picker.inner();
        Rect::from_origin_size(picker.origin(), picker.size())
    }

    /// A left click at a point of the picker's box, in its own coordinates.
    fn in_picker(bench: &mut Bench, x: f64, y: f64) {
        let at = picker_box(bench).origin() + (x, y);
        press_at(bench, at, PointerButton::Primary, false);
    }

    /// A drag in the picker's box from one point to another, in its own coordinates.
    fn drag_in_picker(bench: &mut Bench, from: (f64, f64), to: (f64, f64)) {
        let origin = picker_box(bench).origin();
        bench.harness.mouse_move(origin + from);
        bench
            .harness
            .mouse_button_press(Some(PointerButton::Primary));
        bench.harness.mouse_move(origin + to);
        bench
            .harness
            .mouse_button_release(Some(PointerButton::Primary));
        pump(bench);
    }

    /// A named key pressed and released with no modifier, with its physical code.
    fn named(bench: &mut Bench, key: NamedKey) {
        let code = match key {
            NamedKey::Enter => Code::Enter,
            NamedKey::Escape => Code::Escape,
            NamedKey::ArrowLeft => Code::ArrowLeft,
            NamedKey::ArrowUp => Code::ArrowUp,
            NamedKey::ArrowDown => Code::ArrowDown,
            _ => Code::Unidentified,
        };
        for state in [KeyState::Down, KeyState::Up] {
            let event = KeyboardEvent {
                state,
                code,
                key: Logical::Named(key),
                ..KeyboardEvent::default()
            };
            bench.harness.process_text_event(TextEvent::Keyboard(event));
        }
        pump(bench);
    }

    /// The invocations run since the last call.
    fn ran(bench: &mut Bench) -> Vec<Invocation> {
        std::mem::take(&mut bench.shell.ran)
    }

    fn invocation(id: &str, settings: Value) -> Invocation {
        Invocation {
            id: id.to_string(),
            settings,
        }
    }

    /// The picker's OK, Cancel and Reset buttons,
    /// the switch's halves, in its coordinates.
    const OK: (f64, f64) = (276.0, 406.0);
    const CANCEL: (f64, f64) = (196.0, 406.0);
    const RESET: (f64, f64) = (52.0, 406.0);
    const RGB: (f64, f64) = (30.0, 220.0);
    const LAB: (f64, f64) = (66.0, 220.0);

    /// the inks section and the picker: every ink; "Die cut" hidden and
    /// Magenta alone; in black; "PANTONE 485 C"'s picker left of the panel at its row.
    #[test]
    fn the_inks_section() {
        let (mut bench, _file) = inks_bench(1200, 750);
        assert_render_snapshot!(bench.harness, "inks_1_all");
        let eye = bound(
            &bench,
            Part::Sections,
            "ink.visible",
            json!({ "ink": "Die cut", "on": false }),
        );
        click(&mut bench, eye);
        let name = rect(&bench, label_id(&bench, SIDE, "Magenta")).center();
        press_at(&mut bench, name, PointerButton::Secondary, false);
        assert!(data(&bench).status.contains("Magenta alone"));
        assert_render_snapshot!(bench.harness, "inks_2_alone");
        let black = bound(&bench, Part::Sections, "ink.black", json!({ "on": true }));
        click(&mut bench, black);
        assert_render_snapshot!(bench.harness, "inks_3_black");
        let row = rect(&bench, row_of(&bench, "PANTONE 485 C"));
        let swatch = swatch_of(&bench, "PANTONE 485 C");
        click(&mut bench, swatch);
        let shown = data(&bench).picker.expect("the picker is open");
        let own = bench
            .shell
            .session()
            .view(bench.window)
            .and_then(|view| view.inks().find("PANTONE 485 C").and_then(|ink| ink.swatch));
        let own = own.expect("its own color");
        assert_eq!(shown.fields, own.map(|channel| channel.to_string()));
        let side = bench.state.side_rect.get();
        let at = picker_box(&bench);

        let top = row.y0.min(side.y1 - 4.0 - at.height());
        assert_eq!(
            (at.x1, at.y0),
            (side.x0 - 8.0, top),
            "left of the panel at its row"
        );
        assert_render_snapshot!(bench.harness, "inks_4_picker");
    }

    /// The stub's frame on `testing::layers_pdf()`, Inks folded and Layers unfolded.
    fn layers_bench() -> (Bench, File) {
        let file = File::new("layers", &ifpdf_view_document::testing::layers_pdf());
        let mut bench = bench(Arc::new(Stub), 1200, 750);
        open(&mut bench, &file);
        let w = bench.window;
        let fold = |id: &str, folded: bool| {
            invocation(
                ifpdf_view_commands::SECTION_FOLD.as_str(),
                json!({ "id": id, "folded": folded }),
            )
        };
        bench.shell.run(w, fold(ifpdf_view_commands::INKS, true));
        bench.shell.run(w, fold(ifpdf_view_commands::LAYERS, false));
        pump(&mut bench);
        ran(&mut bench);
        (bench, file)
    }

    /// The id of the layer named `name`, as the layer commands take it.
    fn layer_id(bench: &Bench, name: &str) -> String {
        let session = bench.shell.session();
        let layers = session
            .layers_of(bench.window)
            .expect("read")
            .expect("layers");
        let item = layers
            .items
            .iter()
            .position(|layer| layer.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("a layer {name}"));
        layers.id_text(item)
    }



    #[test]
    fn the_layers_section() {
        let (mut bench, _file) = layers_bench();
        assert_render_snapshot!(bench.harness, "layers_1_printed");
        let dieline = layer_id(&bench, "Dieline");
        let settings = json!({ "layer": dieline, "on": true });
        let eye = bound(&bench, Part::Sections, "layer.visible", settings);
        click(&mut bench, eye);
        assert_render_snapshot!(bench.harness, "layers_2_changed");
        let settings = json!({ "node": "0", "folded": true });
        let fold = bound(&bench, Part::Sections, "layer.fold", settings);
        click(&mut bench, fold);
        assert_render_snapshot!(bench.harness, "layers_3_folded");
    }

    /// the pointer resting on the name of a form the layers hide says so, for the row
    /// itself is never asked for its tooltip; on a name that is whole and shown, nothing.
    #[test]
    fn the_form_hidden_by_layers_says_why() {
        let (mut bench, _file) = layers_bench();
        run(&mut bench, "window.drawer", json!({ "id": "view.objects" }));
        pump(&mut bench);
        let name = label_id(&bench, DRAWER, "Form");
        rest_on(&mut bench, name);
        let said = tooltip(&mut bench, name).map(|(text, _)| text);
        assert_eq!(said.as_deref(), Some("Form\nHidden by layers"));
        let dieline = layer_id(&bench, "Dieline");
        let on = json!({ "layer": dieline, "on": true });
        run(&mut bench, "layer.visible", on);
        pump(&mut bench);
        let name = label_id(&bench, DRAWER, "Form");
        rest_on(&mut bench, name);
        assert_eq!(tooltip(&mut bench, name), None);
    }

    /// the layer rows' input.
    #[test]
    fn the_layers_input() {
        let (mut bench, _file) = layers_bench();
        let one = |id: &str, settings: Value| vec![invocation(id, settings)];
        let dieline = layer_id(&bench, "Dieline");
        let settings = json!({ "layer": dieline, "on": true });
        let eye = bound(&bench, Part::Sections, "layer.visible", settings.clone());
        click(&mut bench, eye);
        assert_eq!(ran(&mut bench), one("layer.visible", settings), "an eye");
        let text = layer_id(&bench, "Text");
        let alone = || one("layer.alone", json!({ "layer": text }));
        let name = |bench: &Bench, text: &str| rect(bench, label_id(bench, SIDE, text)).center();
        let at = name(&bench, "Text");
        press_at(&mut bench, at, PointerButton::Secondary, false);
        assert_eq!(ran(&mut bench), alone(), "a right click on the name");
        let settings = json!({ "layer": text, "on": false });
        let eye = bound(&bench, Part::Sections, "layer.visible", settings);
        let at = rect(&bench, eye).center();
        press_at(&mut bench, at, PointerButton::Secondary, false);
        assert_eq!(ran(&mut bench), alone(), "a right click on the eye");
        let at = name(&bench, "Text");
        bench.state.platform = Platform::MacOs;
        press_at(&mut bench, at, PointerButton::Primary, true);
        bench.state.platform = Platform::Linux;
        assert_eq!(ran(&mut bench), alone(), "Control+click on macOS");
        let varnish = layer_id(&bench, "Varnish");
        let settings = json!({ "layer": varnish, "on": false });
        let eye = bound(&bench, Part::Sections, "layer.visible", settings);
        click(&mut bench, eye);
        assert_eq!(ran(&mut bench), vec![], "Varnish's dimmed eye");
        let settings = json!({ "node": "0", "folded": true });
        let fold = bound(&bench, Part::Sections, "layer.fold", settings.clone());
        click(&mut bench, fold);
        assert_eq!(ran(&mut bench), one("layer.fold", settings), "a triangle");
        let at = name(&bench, "As printed");
        press_at(&mut bench, at, PointerButton::Primary, false);
        assert_eq!(ran(&mut bench), one("layer.printed", json!({})));
        let settings = json!({ "on": true });
        // The last row, below the window's edge since the repeat's line.
        fold_navigator(&mut bench);
        ran(&mut bench);
        let toggle = bound(&bench, Part::Sections, "layer.all", settings.clone());
        click(&mut bench, toggle);
        assert_eq!(ran(&mut bench), one("layer.all", settings), "the toggle");
    }

    /// the layer rows as a tree for a screen reader; the fold named.
    #[test]
    fn the_layers_tree_for_a_screen_reader() {
        use masonry::accesskit::{NodeId, Role, TreeId};
        let (mut bench, _file) = layers_bench();
        let row = |bench: &Bench, name: &str| {
            let id = layer_id(bench, name);
            bench
                .state
                .bound
                .iter()
                .find_map(|(_, widget, bound)| match bound {
                    Bound::Row {
                        context: Some(run), ..
                    } if run.settings["layer"] == id.as_str() => Some(*widget),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("a row of {name}"))
        };
        // Role, level, expanded, disabled.
        let node = |bench: &mut Bench, widget: WidgetId| {
            let _ = bench.harness.render();
            let tree = bench.harness.access_tree();
            let state = tree.state();
            let node = state
                .node_by_tree_local_id(NodeId::from(widget), TreeId::ROOT)
                .expect("an accessibility node");
            let data = node.data();
            (
                node.role(),
                data.level(),
                data.is_expanded(),
                data.is_disabled(),
            )
        };
        let artwork = row(&bench, "Artwork");
        assert_eq!(
            node(&mut bench, artwork),
            (Role::TreeItem, Some(1), Some(true), false)
        );
        let text = row(&bench, "Text");
        assert_eq!(
            node(&mut bench, text),
            (Role::TreeItem, Some(2), None, false)
        );
        let varnish = layer_id(&bench, "Varnish");
        let settings = json!({ "layer": varnish, "on": false });
        let eye = bound(&bench, Part::Sections, "layer.visible", settings);
        assert!(node(&mut bench, eye).3, "Varnish's eye is disabled");
        // The fold triangle's name.
        let fold_name = |bench: &mut Bench, folded: bool| {
            let settings = json!({ "node": "0", "folded": folded });
            let fold = bound(bench, Part::Sections, "layer.fold", settings);
            let _ = bench.harness.render();
            let tree = bench.harness.access_tree();
            let state = tree.state();
            let node = state
                .node_by_tree_local_id(NodeId::from(fold), TreeId::ROOT)
                .expect("an accessibility node");
            (node.role(), node.label())
        };
        let unfolded = fold_name(&mut bench, true);
        assert_eq!(unfolded, (Role::Button, Some("Fold Artwork".to_string())));
        let w = bench.window;
        let settings = json!({ "node": "0", "folded": true });
        bench.shell.run(w, invocation("layer.fold", settings));
        pump(&mut bench);
        let artwork = row(&bench, "Artwork");
        assert_eq!(node(&mut bench, artwork).2, Some(false), "folded");
        let folded = fold_name(&mut bench, false);
        assert_eq!(folded, (Role::Button, Some("Unfold Artwork".to_string())));
    }



    #[test]
    fn the_inks_input() {
        let (mut bench, _file) = inks_bench(1200, 750);
        let ink = "PANTONE 485 C";
        let one = |id: &str, settings: Value| vec![invocation(id, settings)];
        ran(&mut bench);
        // An eye's left click; a right click on a row's name, then on its eye; a left click
        // on the name; Control+click on macOS; "All inks".
        let eye = bound(
            &bench,
            Part::Sections,
            "ink.visible",
            json!({ "ink": "Cyan", "on": false }),
        );
        click(&mut bench, eye);
        assert_eq!(
            ran(&mut bench),
            one("ink.visible", json!({ "ink": "Cyan", "on": false }))
        );
        let name = |bench: &Bench, ink: &str| rect(bench, label_id(bench, SIDE, ink)).center();
        let alone = |ink: &str| one("ink.alone", json!({ "ink": ink }));
        let at = name(&bench, "Magenta");
        press_at(&mut bench, at, PointerButton::Secondary, false);
        assert_eq!(
            ran(&mut bench),
            alone("Magenta"),
            "a right click on the name"
        );
        let eye = bound(
            &bench,
            Part::Sections,
            "ink.visible",
            json!({ "ink": "Magenta", "on": false }),
        );
        let at = rect(&bench, eye).center();
        press_at(&mut bench, at, PointerButton::Secondary, false);
        assert_eq!(
            ran(&mut bench),
            alone("Magenta"),
            "a right click on the eye"
        );
        let at = name(&bench, "Yellow");
        press_at(&mut bench, at, PointerButton::Primary, false);
        assert_eq!(ran(&mut bench), vec![], "a left click on the name");
        bench.state.platform = Platform::MacOs;
        press_at(&mut bench, at, PointerButton::Primary, true);
        bench.state.platform = Platform::Linux;
        assert_eq!(ran(&mut bench), alone("Yellow"), "Control+click on macOS");
        let at = name(&bench, "All inks");
        press_at(&mut bench, at, PointerButton::Primary, false);
        assert_eq!(ran(&mut bench), one("ink.all", json!({})));

        let w = bench.window;
        let trial = |bench: &Bench| {
            let trial = bench.shell.session().trial(w);
            trial.map(|(ink, color)| (ink.to_string(), color.cloned()))
        };
        let picker = |bench: &mut Bench| {
            let swatch = swatch_of(bench, ink);
            click(bench, swatch);
            data(bench).picker.expect("the picker is open")
        };
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1);
        // The strip at a third of its height, the field at the middle of its top edge.
        let shown = picker(&mut bench);
        let own = shown.current.expect("its own color");
        assert_eq!(shown.fields, own.map(|channel| channel.to_string()));
        assert_eq!(trial(&bench), Some((ink.to_string(), None)));
        in_picker(&mut bench, 228.0, 36.0 + 160.0 / 3.0);
        in_picker(&mut bench, 112.0, 36.0);
        let tried = match trial(&bench) {
            Some((_, Some(DisplayColor::Rgb(rgb)))) => rgb,
            other => panic!("an RGB trial, not {other:?}"),
        };
        assert!(near(tried, [128, 255, 128]), "tried {tried:?}");
        assert_eq!(ran(&mut bench), vec![], "a trial runs nothing");
        in_picker(&mut bench, OK.0, OK.1);
        let [r, g, b] = tried;
        let rgb = |[r, g, b]: [u8; 3]| json!({ "ink": ink, "r": r, "g": g, "b": b });
        assert_eq!(ran(&mut bench), one("ink.color.rgb", rgb([r, g, b])), "OK");
        assert_eq!(trial(&bench), None, "no trial after OK");
        assert!(data(&bench).picker.is_none());
        // "0" in R, Enter.
        picker(&mut bench);
        bench.harness.keyboard_type_chars("0");
        named(&mut bench, NamedKey::Enter);
        assert_eq!(
            ran(&mut bench),
            one("ink.color.rgb", rgb([0, g, b])),
            "Enter"
        );
        assert!(data(&bench).picker.is_none());
        // A press in the field, the switch to Lab: the trial is the fields' Lab.
        picker(&mut bench);
        in_picker(&mut bench, 60.0, 100.0);
        in_picker(&mut bench, LAB.0, LAB.1);
        let shown = data(&bench).picker.expect("open");
        let lab = shown
            .fields
            .clone()
            .map(|text| text.parse::<f32>().expect("a number"));
        let expected = DisplayColor::Lab {
            lab,
            rgb: ifpdf_view_drawing::testing::from_lab(lab),
        };
        assert_eq!(
            trial(&bench),
            Some((ink.to_string(), Some(expected))),
            "the switch"
        );
        let fields = ifpdf_view_drawing::testing::to_lab(shown.new);
        let one_decimal = |v: f32| format!("{:.1}", (v * 10.0).round() / 10.0);
        assert_eq!(shown.fields, fields.map(one_decimal), "the stub's to_lab");
        in_picker(&mut bench, CANCEL.0, CANCEL.1);
        assert_eq!(ran(&mut bench), vec![], "Cancel");
        // on Windows OK stands first, with its text and its act.
        bench.state.platform = Platform::Windows;
        for (at, name, runs) in [(CANCEL, "OK", 1), (OK, "Cancel", 0)] {
            picker(&mut bench);
            bench.harness.keyboard_type_chars("9");
            bench.harness.render();
            let id = bench.state.picker.widget().expect("the picker is open");
            let picker = bench.harness.get_widget_with_id(id);
            let picker = picker.downcast::<Picker>().expect("a picker");
            let button = picker.inner().button_at(at.0).to_raw().into();
            let state = bench.harness.access_tree().state();
            let node = state.node_by_tree_local_id(button, TreeId::ROOT);
            assert_eq!(node.and_then(|node| node.label()).as_deref(), Some(name));
            in_picker(&mut bench, at.0, at.1);
            assert_eq!(ran(&mut bench).len(), runs, "{name}");
        }
        bench.state.platform = Platform::Linux;
        assert_eq!(trial(&bench), None);
        // Lab: "50" in L, OK.
        picker(&mut bench);
        in_picker(&mut bench, LAB.0, LAB.1);
        let [_, a, b] = data(&bench)
            .picker
            .expect("open")
            .fields
            .map(|text| text.parse::<f32>().expect("a number"));
        // A click in L's field (WI2: the click keeps the field's focus), its text cleared.
        in_picker(&mut bench, 52.0, 256.0);
        named(&mut bench, NamedKey::End);
        for _ in 0..6 {
            named(&mut bench, NamedKey::Backspace);
        }
        bench.harness.keyboard_type_chars("50");
        in_picker(&mut bench, OK.0, OK.1);
        let lab = json!({ "ink": ink, "l": 50.0, "a": a, "b": b });
        assert_eq!(ran(&mut bench), one("ink.color.lab", lab), "Lab OK");
        // OK at once: nothing.
        let shown = picker(&mut bench);
        assert_eq!(
            shown.model,
            crate::picker::Model::Lab,
            "opened in the color's model"
        );
        in_picker(&mut bench, OK.0, OK.1);
        assert_eq!(ran(&mut bench), vec![], "OK unchanged");
        assert!(data(&bench).picker.is_none());
        // RGB, Reset, OK: the swatch's RGB.
        picker(&mut bench);
        in_picker(&mut bench, RGB.0, RGB.1);
        in_picker(&mut bench, RESET.0, RESET.1);
        in_picker(&mut bench, OK.0, OK.1);
        assert_eq!(ran(&mut bench), one("ink.color.rgb", rgb(own)), "Reset, OK");
        let view = bench.shell.session().view(w).expect("a view");
        assert_eq!(view.inks().color(ink), None, "the file's color back");
        // A drag, Cancel; a drag, Escape.
        let before = view.inks().clone();
        for escape in [false, true] {
            picker(&mut bench);
            drag_in_picker(&mut bench, (40.0, 60.0), (150.0, 120.0));
            assert!(
                matches!(trial(&bench), Some((_, Some(_)))),
                "the drag is tried"
            );
            if escape {
                named(&mut bench, NamedKey::Escape);
            } else {
                in_picker(&mut bench, CANCEL.0, CANCEL.1);
            }
            assert_eq!(ran(&mut bench), vec![], "Cancel or Escape runs nothing");
            assert_eq!(trial(&bench), None, "no trial left");
            let view = bench.shell.session().view(w).expect("a view");
            assert_eq!(*view.inks(), before, "the view's inks as before");
            assert!(!data(&bench).status.contains("Drawing stopped"));
        }
        // A click on the document, one on an eye outside the box: nothing; the picker stays.
        picker(&mut bench);
        let eye = bound(
            &bench,
            Part::Sections,
            "ink.visible",
            json!({ "ink": "Cyan", "on": false }),
        );
        let eye = rect(&bench, eye).center();
        assert!(!picker_box(&bench).contains(eye));
        let document = Point::new(400.0, 300.0);
        press_at(&mut bench, document, PointerButton::Primary, false);
        press_at(&mut bench, eye, PointerButton::Primary, false);
        assert_eq!(ran(&mut bench), vec![], "a click outside runs nothing");
        assert!(data(&bench).picker.is_some(), "the picker stays");
    }

    /// the side panel at 200 keeps the names in their rows; in the least window the lowest
    /// row's picker lies inside it, with its buttons, 4 at least on each side and 8 above the bottom,
    /// at the Simulation overlay too, which adds the Opacity row.
    #[test]
    fn inks_in_small_room() {
        let (mut bench, _file) = inks_bench(1200, 750);
        run(
            &mut bench,
            WINDOW_WIDTH.as_str(),
            json!({ "place": "side", "width": 200 }),
        );
        for ink in ["Cyan", "PANTONE 485 C", "Die cut"] {
            let name = rect(&bench, label_id(&bench, SIDE, ink));
            let row = rect(&bench, row_of(&bench, ink));
            let side = bench.state.side_rect.get();
            assert!(
                row.x1 <= side.x1,
                "{ink}'s row {row:?} inside the panel {side:?}"
            );
            assert!(name.x1 <= row.x1, "{ink}'s name {name:?} in its row");
        }
        assert_render_snapshot!(bench.harness, "inks_5_narrow");
        let least = least();
        for (mode, row) in [("simple", false), ("simulation", true)] {
            let (mut bench, _file) = inks_bench(least.0, least.1);
            let side = json!({ "place": "side", "width": 200 });
            run(&mut bench, WINDOW_WIDTH.as_str(), side);
            run(&mut bench, "app.overlay", json!({ "mode": mode }));
            fold_navigator(&mut bench);
            // The lowest ink row shown: its swatch inside the side panel (it scrolls).
            let side = bench.state.side_rect.get();
            let names = bench.shell.session().view(bench.window).map(|view| {
                let inks = view.inks().list();
                inks.iter().map(|ink| ink.name.clone()).collect::<Vec<_>>()
            });
            let lowest = names.unwrap_or_default().into_iter().rev().find(|name| {
                let swatch = rect(&bench, swatch_of(&bench, name));
                swatch.y1 <= side.y1
            });
            let lowest = lowest.expect("an ink row shown");
            let swatch = swatch_of(&bench, &lowest);
            click(&mut bench, swatch);
            let shown = data(&bench).picker.expect("the picker is open");
            assert_eq!(shown.opacity.is_some(), row, "{mode}: the Opacity row");
            let at = picker_box(&bench);
            let side = bench.state.side_rect.get();
            assert_eq!(at.x1, side.x0 - 8.0);
            assert!(at.x0 >= 4.0 && at.y0 >= 4.0, "{at:?}");
            let bottom = f64::from(least.1) - 8.0;
            assert_eq!(at.y1, bottom, "{at:?} 8 above the window's bottom");
        }
    }

    /// The picker's Kind button, ▲ and ▼, in its coordinates.
    const KIND_BUTTON: (f64, f64) = (184.0, 288.0);
    const EARLIER: (f64, f64) = (140.0, 372.0);
    const LATER: (f64, f64) = (244.0, 372.0);

    /// A point of the Kind list's row of `kind`.
    fn kind_row(bench: &Bench, kind: &str) -> (f64, f64) {
        let name = |kind: &ShownKind| match kind {
            ShownKind::Normal => "normal",
            ShownKind::Opaque => "opaque",
            ShownKind::SemiOpaque => "semi-opaque",
            ShownKind::Technical => "technical",
            ShownKind::Varnish => "varnish",
        };
        let kinds = data(bench).picker.expect("the picker is open").kinds;
        let at = kinds.iter().position(|row| name(row) == kind);
        let at = at.unwrap_or_else(|| panic!("a row of {kind} in {kinds:?}"));
        (184.0, 276.0 - 24.0 * (kinds.len() - at) as f64 + 12.0)
    }

    /// A primary press at `from`, moves to `to`, then the release unless `release` is false; the
    /// driver's round after each.
    fn drag_to(bench: &mut Bench, from: Point, to: Point, release: bool) {
        bench.harness.mouse_move(from);
        bench
            .harness
            .mouse_button_press(Some(PointerButton::Primary));
        pump(bench);
        bench
            .harness
            .mouse_move(Point::new(to.x, (from.y + to.y) / 2.0));
        bench.harness.mouse_move(to);
        pump(bench);
        if release {
            bench
                .harness
                .mouse_button_release(Some(PointerButton::Primary));
            pump(bench);
        }
    }

    /// The center of `ink`'s name, of its swatch, and its row in the window.
    fn ink_name(bench: &Bench, ink: &str) -> Point {
        rect(bench, label_id(bench, SIDE, ink)).center()
    }




    #[test]
    fn the_kinds_and_the_order() {
        let (mut bench, _file) = inks_bench(1200, 750);
        run(&mut bench, "view.page.next", json!({}));
        let kinds = [
            ("White", "opaque"),
            ("PANTONE 485 C", "opaque"),
            ("Die cut", "technical"),
            ("Yellow", "varnish"),
        ];
        for (ink, kind) in kinds {
            run(&mut bench, "ink.kind", json!({ "ink": ink, "kind": kind }));
        }
        let status = data(&bench).status;
        assert!(
            status.ends_with("Inks: 7 of 7, ink kinds changed"),
            "{status}"
        );
        let swatch = swatch_of(&bench, "White");
        click(&mut bench, swatch);
        let shown = data(&bench).picker.expect("the picker is open");
        assert_eq!(shown.current, Some([232, 232, 232]), "Current: the shade");
        assert_eq!(
            (shown.kind, shown.place, shown.count),
            (ShownKind::Opaque, 7, 7)
        );
        assert_render_snapshot!(bench.harness, "inks_6_kinds");
        in_picker(&mut bench, KIND_BUTTON.0, KIND_BUTTON.1);
        assert!(data(&bench).picker.expect("open").listing, "the list open");
        assert_render_snapshot!(bench.harness, "inks_8_kind_list");
        in_picker(&mut bench, CANCEL.0, CANCEL.1);
        in_picker(&mut bench, CANCEL.0, CANCEL.1);
        assert!(data(&bench).picker.is_none());
        let from = ink_name(&bench, "PANTONE 485 C");
        let cyan = rect(&bench, row_of(&bench, "Cyan"));
        drag_to(&mut bench, from, Point::new(from.x, cyan.y0 + 2.0), true);
        let status = data(&bench).status;
        assert!(status.ends_with(", print order changed"), "{status}");
        assert_render_snapshot!(bench.harness, "inks_7_order");
    }




    struct SourcedStub {
        cyan: Option<f64>,

        white: Option<(Applied<(FileKind, u8)>, &'static str)>,
    }

    impl Render for SourcedStub {
        fn plates(
            &self,
            d: &ifpdf_view_document::Document,
            r: &ifpdf_view_drawing::PlatesRequest,
        ) -> Result<Vec<ifpdf_view_drawing::Tile>, ifpdf_view_drawing::DrawError> {
            Stub.plates(d, r)
        }

        fn composite(
            &self,
            d: &ifpdf_view_document::Document,
            t: &ifpdf_view_drawing::Tile,
            s: &ifpdf_view_drawing::ShownInks,
        ) -> Result<ifpdf_view_drawing::Composite, ifpdf_view_drawing::DrawError> {
            Stub.composite(d, t, s)
        }

        fn swatch(
            &self,
            d: &ifpdf_view_document::Document,
            e: [u16; 4],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            Stub.swatch(d, e)
        }

        fn from_lab(
            &self,
            d: &ifpdf_view_document::Document,
            lab: [f32; 3],
        ) -> Result<[u8; 3], ifpdf_view_drawing::DrawError> {
            Stub.from_lab(d, lab)
        }

        fn to_lab(
            &self,
            d: &ifpdf_view_document::Document,
            rgb: [u8; 3],
        ) -> Result<[f32; 3], ifpdf_view_drawing::DrawError> {
            Stub.to_lab(d, rgb)
        }

        fn size(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
        ) -> Result<[f64; 2], ifpdf_view_drawing::DrawError> {
            Stub.size(d, page)
        }

        fn raster(
            &self,
            d: &ifpdf_view_document::Document,
            page: usize,
            ppi: u32,
        ) -> Result<(u32, u32), ifpdf_view_drawing::DrawError> {
            Stub.raster(d, page, ppi)
        }

        fn info(
            &self,
            document: &ifpdf_view_document::Document,
            cancel: &ifpdf_host::Cancel,
        ) -> ifpdf_view_document::FileInfo {
            let mut info = document.info(cancel);
            info.values = ifpdf_view_document::testing::sourced_values();
            info.screens = ifpdf_view_document::testing::sourced_screens();
            if let Some((kind, method)) = &self.white {
                let white = info.values.inks.entry("White".to_string()).or_default();
                white.kind = kind.clone();
                white.method = Some((*method).to_string());
            }
            if let Some(value) = self.cyan {
                let cyan = info.values.inks.entry("Cyan".to_string()).or_default();
                cyan.readings.push(ifpdf_view_document::Reading::Solidity {
                    value,
                    from: ifpdf_view_document::info::HintFrom::Ink,
                    origin: ifpdf_view_document::Origin::Intent,
                });
            }
            info
        }
    }


    fn sourced_bench(width: u32, height: u32) -> (Bench, File) {
        let file = File::new("inks", &ifpdf_view_document::testing::inks_pdf());
        let stub = SourcedStub {
            cyan: None,
            white: None,
        };
        let mut bench = bench(Arc::new(stub), width, height);
        open(&mut bench, &file);
        (bench, file)
    }

    /// The open picker's source column in English: the pending kind's, place's and method's.
    fn sources(bench: &Bench) -> [String; 3] {
        let shown = data(bench).picker.expect("the picker is open");
        shown
            .sources
            .map(|source| crate::content::text(bench.shell.registrar().text_tables(), &source))
    }

    /// The number in the open picker's Opacity row, none in a row without one; `None` without the
    /// row.
    fn opacity(bench: &Bench) -> Option<Option<u8>> {
        data(bench).picker.expect("the picker is open").opacity
    }

    /// The labels of the drawer whose text `pick` takes, with their places.
    fn drawer_labels(bench: &Bench, pick: &dyn Fn(&str) -> bool) -> Vec<(String, Rect)> {
        fn walk(
            bench: &Bench,
            widget: masonry::core::WidgetRef<'_, dyn Widget>,
            pick: &dyn Fn(&str) -> bool,
            out: &mut Vec<(String, Rect)>,
        ) {
            if let Some(text) = label_text(&widget).filter(|text| pick(text)) {
                out.push((text, rect(bench, widget.id())));
            }
            for child in widget.children() {
                walk(bench, child, pick, out);
            }
        }
        let mut out = Vec::new();
        let drawer = bench.harness.get_widget(DRAWER).id();
        walk(
            bench,
            bench.harness.get_widget_with_id(drawer),
            pick,
            &mut out,
        );
        out
    }






    #[test]
    fn the_ink_details_drawer() {
        let (mut bench, _file) = sourced_bench(1200, 750);
        run(&mut bench, "view.page.next", json!({}));
        let details = json!({ "id": "view.ink.details" });
        let strip = bound(&bench, Part::Strip, WINDOW_DRAWER.as_str(), details.clone());
        click(&mut bench, strip);
        assert_render_snapshot!(bench.harness, "ink_details_1");
        // Beside: each value starts on its name's row, right of the column.
        let beside = |bench: &Bench, name: &str, value: &str| {
            let names = drawer_labels(bench, &|text| text == name);
            let values = drawer_labels(bench, &|text| text == value);
            assert!(!values.is_empty(), "{value}");
            for (_, value) in &values {
                let name = names.iter().find(|(_, name)| name.y0 == value.y0);
                let (_, name) = name.unwrap_or_else(|| panic!("{value:?} beside {names:?}"));
                assert!(value.x0 > name.x1, "{name:?} {value:?}");
            }
        };
        beside(&bench, "Printing method", "Offset");
        beside(&bench, "Kind", "Opaque");
        beside(&bench, "Kind", "Semi-opaque");
        run(
            &mut bench,
            "ink.kind",
            json!({ "ink": "Cyan", "kind": "technical" }),
        );
        let narrow = |bench: &mut Bench| {
            run(
                bench,
                WINDOW_WIDTH.as_str(),
                json!({ "place": "drawer", "width": 160 }),
            );
            run(bench, "app.language", json!({ "language": "ru" }));
            // At 160 wide a block in the middle is whole neither at the drawer's top nor at its end.
            let size = PhysicalSize::new(1200, 750);
            (bench.harness).process_window_event(WindowEvent::Resize(size));
            pump(bench);
            fits_the_drawer(bench);
        };
        narrow(&mut bench);
        // Under: each "Вид краски" a row of its own, its value from its left edge under it.
        let kinds = drawer_labels(&bench, &|text| text == "Вид краски");
        let line = kinds[0].1.height();
        let technical = drawer_labels(&bench, &|text| text == "Техническая");
        assert_eq!(technical.len(), 2, "Cyan and Die cut");
        for (_, value) in &technical {
            assert_eq!(value.height(), line, "one line high");
            let name = (kinds.iter().map(|(_, name)| *name))
                .filter(|name| name.y1 <= value.y0 + 0.5)
                .max_by(|a, b| a.y1.total_cmp(&b.y1))
                .expect("its name over it");
            assert_eq!(value.x0, name.x0, "{value:?} under {name:?}");
            assert!((value.y0 - name.y1).abs() < 0.5, "{value:?} under {name:?}");
        }



        let title = |bench: &Bench| {
            let drawer = bench.harness.get_widget(DRAWER).id();
            let label = under::<Elided>(bench, drawer).into_iter().find(|id| {
                label_text(&bench.harness.get_widget_with_id(*id)).as_deref()
                    == Some("Свойства красок")
            });
            rect(bench, label.expect("the drawer's title")).width()
        };
        run(
            &mut bench,
            WINDOW_WIDTH.as_str(),
            json!({ "place": "drawer", "width": 178 }),
        );
        pump(&mut bench);
        let wide = title(&bench);
        run(
            &mut bench,
            WINDOW_WIDTH.as_str(),
            json!({ "place": "drawer", "width": ifpdf_view_commands::DRAWER_WIDTH[0] }),
        );
        pump(&mut bench);
        assert_eq!(wide, title(&bench), "the title cut at 178");

        // A remark has no name row: Cyan's, given a solidity, right under its value.
        let file = File::new("inks", &ifpdf_view_document::testing::inks_pdf());
        let stub = SourcedStub {
            cyan: Some(0.5),
            white: None,
        };
        let mut bench = super::tests::bench(Arc::new(stub), 1200, 750);
        open(&mut bench, &file);
        let strip = bound(&bench, Part::Strip, WINDOW_DRAWER.as_str(), details);
        click(&mut bench, strip);
        narrow(&mut bench);
        let solidity = drawer_labels(&bench, &|text| text.starts_with("0,5 · "));
        let remark = drawer_labels(&bench, &|text| text == "к триадной краске не применяется");
        let ([(_, solidity)], [(_, remark)]) = (solidity.as_slice(), remark.as_slice()) else {
            panic!("{solidity:?} {remark:?}");
        };
        assert_eq!(remark.x0, solidity.x0, "{remark:?} under {solidity:?}");
        let gap = remark.y0 - solidity.y1;
        assert!(
            (0.0..=2.5).contains(&gap),
            "{gap} between {solidity:?} and {remark:?}"
        );
    }




    #[test]
    fn the_sources_pictured() {
        let (mut bench, _file) = sourced_bench(1200, 750);
        run(&mut bench, "view.page.next", json!({}));
        let status = data(&bench).status;
        assert!(
            status.ends_with("Inks: 7 of 7, ink values from the file"),
            "{status}"
        );
        let swatch = swatch_of(&bench, "White");
        click(&mut bench, swatch);
        let shown = data(&bench).picker.expect("the picker is open");
        assert_eq!((shown.kind, shown.place), (ShownKind::Opaque, 7));
        let all = ["from the file", "from the file", "default"];
        assert_eq!(sources(&bench), all);
        assert_eq!(opacity(&bench), Some(None));
        assert_render_snapshot!(bench.harness, "inks_12_sources");
        // The longest words of its rows.
        run(&mut bench, "app.language", json!({ "language": "ru" }));
        assert_render_snapshot!(bench.harness, "inks_12_sources_russian");
        run(&mut bench, "app.language", json!({ "language": "en" }));
        in_picker(&mut bench, CANCEL.0, CANCEL.1);
        let swatch = swatch_of(&bench, "PANTONE 485 C");
        click(&mut bench, swatch);
        let all = ["from the file"; 3];
        assert_eq!(sources(&bench), all);
        assert_eq!(
            opacity(&bench),
            Some(Some(70)),
            "the number in its row alone"
        );
        assert_eq!(
            data(&bench).picker.map(|shown| shown.kind),
            Some(ShownKind::SemiOpaque)
        );
        assert_eq!(data(&bench).picker.map(|shown| shown.place), Some(5));
        assert_render_snapshot!(bench.harness, "inks_13_source_file");
        pick_kind(&mut bench, "normal");
        assert_eq!(sources(&bench)[0], "changed");
        assert_render_snapshot!(bench.harness, "inks_13_source_changed");
    }

    /// the source column follows the pending kind and place, not the applied ones;
    /// Reset gives the source's kind; the box's x is at least 4.
    #[test]
    fn the_source_column() {
        let (mut bench, _file) = sourced_bench(1200, 750);
        let kinds = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window).expect("a view");
            (
                view.inks().kind("PANTONE 485 C"),
                view.inks().kinds_changed(),
            )
        };
        let swatch = swatch_of(&bench, "PANTONE 485 C");
        click(&mut bench, swatch);
        pick_kind(&mut bench, "normal");
        assert_eq!(sources(&bench)[0], "changed", "before OK");
        assert_eq!(opacity(&bench), Some(None));
        pick_kind(&mut bench, "semi-opaque");
        assert_eq!(sources(&bench)[0], "from the file");
        assert_eq!(opacity(&bench), Some(Some(70)));
        ran(&mut bench);
        in_picker(&mut bench, OK.0, OK.1);
        assert!(data(&bench).picker.is_none());
        assert_eq!(ran(&mut bench), vec![], "OK ran nothing");
        assert_eq!(kinds(&bench), (InkKind::Opaque, false), "OK ran nothing");
        // After a change, Reset gives the file's kind.
        run(
            &mut bench,
            "ink.kind",
            json!({ "ink": "PANTONE 485 C", "kind": "normal" }),
        );
        assert_eq!(kinds(&bench), (InkKind::Normal, true));
        let swatch = swatch_of(&bench, "PANTONE 485 C");
        click(&mut bench, swatch);
        ran(&mut bench);
        in_picker(&mut bench, RESET.0, RESET.1);
        in_picker(&mut bench, OK.0, OK.1);
        // Reset, then OK: `ink.kind` semi-opaque, then the color command with the kind's own color,
        // which clears a color change.
        let after_reset = ran(&mut bench);
        assert_eq!(
            after_reset.first(),
            Some(&invocation(
                "ink.kind",
                json!({ "ink": "PANTONE 485 C", "kind": "semi-opaque" })
            )),
            "Reset, then OK: ink.kind semi-opaque first"
        );
        assert_eq!(after_reset.len(), 2, "then the own color only");
        assert_eq!(after_reset[1].id, "ink.color.rgb", "the own color");
        assert_eq!(kinds(&bench), (InkKind::Opaque, false), "ink.kind opaque");
        let view = bench.shell.session().view(bench.window).expect("a view");
        assert_eq!(view.inks().color("PANTONE 485 C"), None, "no color run");
        // ▲: the place is a change.
        let swatch = swatch_of(&bench, "PANTONE 485 C");
        click(&mut bench, swatch);
        in_picker(&mut bench, EARLIER.0, EARLIER.1);
        assert_eq!(sources(&bench)[1], "changed");
        in_picker(&mut bench, CANCEL.0, CANCEL.1);
        // At 720 × 480 with the side panel at its widest: x 4–416, over the panel.
        let (mut bench, _file) = sourced_bench(720, 480);
        fold_navigator(&mut bench);
        let side = bench
            .state
            .bound
            .iter()
            .find(|(_, _, bound)| *bound == Bound::Width("side"))
            .map(|(_, widget, _)| *widget)
            .expect("the handle");
        drag(&mut bench, side, -1000.0);
        assert_eq!(bench.state.side_rect.get().x0, 280.0, "at its widest");
        let swatch = swatch_of(&bench, "PANTONE 485 C");
        click(&mut bench, swatch);
        let at = picker_box(&bench);
        assert_eq!((at.x0, at.x1), (4.0, 416.0));
    }

    /// The substrate's picker's buttons and Kind row,
    /// in its coordinates.
    const SUBSTRATE_OK: (f64, f64) = (276.0, 322.0);
    const SUBSTRATE_CANCEL: (f64, f64) = (196.0, 322.0);
    const SUBSTRATE_RESET: (f64, f64) = (52.0, 322.0);
    const SUBSTRATE_KIND: (f64, f64) = (198.0, 288.0);
    const SUBSTRATE_ROWS: [(&str, (f64, f64)); 3] = [
        ("paper", (198.0, 216.0)),
        ("clear", (198.0, 240.0)),
        ("metallized", (198.0, 264.0)),
    ];

    /// The substrate's swatch.
    fn substrate_swatch(bench: &Bench) -> WidgetId {
        bench
            .state
            .bound
            .iter()
            .find_map(|(_, widget, bound)| match bound {
                Bound::Swatch(run) if run.id == ifpdf_view_commands::SUBSTRATE_PICKER => {
                    Some(*widget)
                }
                _ => None,
            })
            .expect("the substrate's swatch")
    }

    /// The open substrate picker's title and its Kind button's text.
    fn substrate_picker(bench: &Bench) -> (String, String) {
        let id = bench.state.picker.widget().expect("the picker is open");
        let widget = bench.harness.get_widget_with_id(id);
        let picker = widget.downcast::<Picker>().expect("a picker");
        let (title, name) = picker.inner().title_and_name();
        let name = bench.harness.get_widget_with_id(name);
        let name = name.downcast::<Elided>().expect("the kind's name");
        (title.to_string(), name.inner().text().to_string())
    }

    /// A substrate kind of the open list.
    fn substrate_row(kind: &str) -> (f64, f64) {
        SUBSTRATE_ROWS
            .iter()
            .find(|(name, _)| *name == kind)
            .map(|(_, at)| *at)
            .expect("a substrate kind")
    }



    #[test]
    fn the_substrate_pictures() {
        let (mut bench, _file) = inks_bench(1200, 750);
        fold_navigator(&mut bench);
        run(&mut bench, "view.page.next", json!({}));
        run(
            &mut bench,
            "ink.kind",
            json!({ "ink": "White", "kind": "opaque" }),
        );
        let [r, g, b] = [190, 150, 105];
        run(
            &mut bench,
            "substrate.color.rgb",
            json!({ "r": r, "g": g, "b": b }),
        );
        let status = data(&bench).status;
        assert!(
            status.ends_with("Inks: 7 of 7, ink kinds changed, substrate changed"),
            "{status}"
        );
        let swatch = substrate_swatch(&bench);
        let row = rect(&bench, swatch);
        let heading = rect(&bench, label_id(&bench, SIDE, "Inks")).center().y;
        let at = (row.x0, (row.center().y - heading).round());
        assert_eq!(at, (952.0, 34.0), "the swatch, in the section's first row");
        click(&mut bench, swatch);
        let shown = data(&bench).picker.expect("the picker is open");
        assert_eq!(shown.form, Form::Substrate(SubstrateKind::Paper));
        assert_eq!((shown.current, shown.new), (Some([r, g, b]), [r, g, b]));
        assert_eq!(shown.fields, ["190", "150", "105"].map(str::to_string));
        assert_eq!(
            substrate_picker(&bench),
            ("Substrate".to_string(), "Paper or board".to_string())
        );
        assert_eq!(
            picker_box(&bench).origin(),
            Point::new(588.0, row.y0 - 4.0),
            "its top at the row's"
        );
        assert_render_snapshot!(bench.harness, "inks_9_substrate");
        in_picker(&mut bench, SUBSTRATE_KIND.0, SUBSTRATE_KIND.1);
        assert!(data(&bench).picker.expect("open").listing, "the list open");
        assert_render_snapshot!(bench.harness, "inks_11_substrate_kinds");
        in_picker(&mut bench, SUBSTRATE_CANCEL.0, SUBSTRATE_CANCEL.1);
        in_picker(&mut bench, SUBSTRATE_CANCEL.0, SUBSTRATE_CANCEL.1);
        assert!(data(&bench).picker.is_none());
        run(&mut bench, "substrate.kind", json!({ "kind": "clear" }));
        label_id(&bench, SIDE, "Substrate: Clear film");
        assert_render_snapshot!(bench.harness, "inks_10_clear");
    }

    /// The swatch whose picker is of each form: an ink's, the substrate's, a mark's.
    fn swatches(bench: &Bench) -> [WidgetId; 3] {
        [
            swatch_of(bench, "Magenta"),
            substrate_swatch(bench),
            mark_square(bench, ""),
        ]
    }

    /// The inks sample with the marks' own color beside its inks.
    fn swatches_bench() -> (Bench, File) {
        let (mut bench, file) = inks_bench(1200, 1000);
        let on = json!({ "id": OVERLAP, "on": true });
        run(&mut bench, CHECK_PICK.as_str(), on);
        ran(&mut bench);
        (bench, file)
    }

    /// "New" and "Current" over and under the two colors lie whole in the picker, 12 from
    /// its edges as all it has, in every form and language; every form is as wide as its words need.
    #[test]
    fn the_words_by_the_colors_lie_in_the_picker() {
        let (mut bench, _file) = swatches_bench();
        for language in ["en", "ru"] {
            run(&mut bench, "app.language", json!({ "language": language }));
            for form in 0..3 {
                let swatch = swatches(&bench)[form];
                click(&mut bench, swatch);
                let room = picker_box(&bench).inset(-12.0);
                let id = bench.state.picker.widget().expect("the picker is open");
                let widget = bench.harness.get_widget_with_id(id);
                let picker = widget.downcast::<Picker>().expect("a picker");
                for word in picker.inner().words() {
                    let label = bench.harness.get_widget_with_id(word);
                    let text = label_text(&label).expect("a label");
                    let place = rect(&bench, word);
                    let wide = bench.harness.edit_widget_with_id(word, |mut label| {
                        crate::widgets::elided::widest(&mut label.ctx, [&text])
                    });
                    assert!(wide > 0.0, "{language}: {text}");
                    let drawn = Rect::from_origin_size(place.origin(), (wide, place.height()));
                    assert!(
                        room.contains_rect(drawn),
                        "{language}, form {form}: {text} at {drawn:?} in {room:?}"
                    );
                }
                named(&mut bench, NamedKey::Escape);
            }
        }
    }

    /// in the application's rounds, those an action brings and those [`wake`] asks for, the
    /// picker of every form has its first field focused before a key comes, and "116" typed at once is
    /// in it; then no round is asked for.
    #[test]
    fn the_first_digit_goes_to_the_picker() {
        let (mut bench, _file) = swatches_bench();
        let now = std::time::Instant::now();
        for form in 0..3 {
            let swatch = rect(&bench, swatches(&bench)[form]).center();
            bench.harness.mouse_move(swatch);
            let button = Some(PointerButton::Primary);
            bench.harness.mouse_button_press(button);
            bench.harness.mouse_button_release(button);
            testing::round(&mut bench);
            // The refresh after the press, then those asked for. In the application, as here on its
            // own tree, a picker made in one is in the tree only after it.
            let mut rounds = 0;
            loop {
                let shown = data(&bench);
                let texts = bench.shell.texts();
                refresh(bench.harness.render_root(), texts, &shown, &mut bench.state);
                // Any call of the harness itself takes the picker in, as the application does.
                bench.harness.edit_widget(super::ROOT, |_| ());
                rounds += 1;
                assert!(rounds < 4, "form {form}: it asks on and on");
                if super::wake(&bench.state, now).is_none() {
                    break;
                }
            }
            bench.harness.keyboard_type_chars("116");
            pump(&mut bench);
            named(&mut bench, NamedKey::Tab);
            let shown = data(&bench).picker.expect("the picker is open");
            assert_eq!(shown.fields[0], "116", "form {form}");
            assert_eq!(super::wake(&bench.state, now), None, "form {form}: still");
            named(&mut bench, NamedKey::Escape);
        }
    }

    /// as the picker closes, by a key, a button or an opening, the focus is where the press
    /// on the swatch took it from: in the zoom field, or nowhere.
    #[test]
    fn the_focus_after_the_picker() {
        let next = File::new("focus-next", &three_pages());
        let button = |at: (f64, f64)| move |bench: &mut Bench| in_picker(bench, at.0, at.1);
        let key = |key: NamedKey| move |bench: &mut Bench| named(bench, key);
        let opening = |bench: &mut Bench| open(bench, &next);
        type Close<'a> = Box<dyn Fn(&mut Bench) + 'a>;
        let ways: [(&str, Close<'_>); 5] = [
            ("OK", Box::new(button(SUBSTRATE_OK))),
            ("Cancel", Box::new(button(SUBSTRATE_CANCEL))),
            ("Enter", Box::new(key(NamedKey::Enter))),
            ("Escape", Box::new(key(NamedKey::Escape))),
            ("an opening", Box::new(opening)),
        ];
        let (mut bench, _file) = swatches_bench();
        for (way, close) in ways {
            for from_field in [true, false] {
                let zoom = bench.harness.get_widget(ZOOM).inner().area();
                if from_field {
                    let field = into_field(&bench);
                    click_at(&mut bench, field);
                }
                let before = bench.harness.focused_widget_id();
                assert_eq!(before, from_field.then_some(zoom), "{way}");
                let swatch = substrate_swatch(&bench);
                click(&mut bench, swatch);
                assert!(data(&bench).picker.is_some(), "{way}");
                assert_ne!(bench.harness.focused_widget_id(), before, "{way}");
                type_text(&mut bench, "116");
                close(&mut bench);
                assert_eq!(data(&bench).picker, None, "{way}");
                assert_eq!(bench.harness.focused_widget_id(), before, "{way}");
                named(&mut bench, NamedKey::Escape);
                if way == "an opening" {
                    let inks = File::new("focus-inks", &ifpdf_view_document::testing::inks_pdf());
                    open(&mut bench, &inks);
                }
            }
        }
    }

    /// a field whose panel is made anew under the picker, by the number typed into it and by
    /// the color taken, has the focus back, also where the swatch stands in another part, which alone
    /// the press holds; one whose row is gone meanwhile gives it to no neighbor.
    #[test]
    fn the_focus_after_the_picker_in_a_panel_made_anew() {
        let file = File::new("focus-anew", &three_pages());
        let mut bench = seven_typed(&file);
        let square = mark_square(&bench, "2");
        click_applied(&mut bench, square);
        assert!(data(&bench).picker.is_some(), "it is open");
        in_picker(&mut bench, 158.0 + 2.5 * 22.0, 288.0);
        assert_eq!(data(&bench).picker, None);
        let field = |bench: &Bench, row: usize| count_area(bench, counts(bench)[row].0);
        let focused = |bench: &Bench| bench.harness.focused_widget_id();
        assert_eq!(counts(&bench).len(), 2, "two rows");
        let rows = [0, 1].map(|row| field(&bench, row));
        let back = focused(&bench).expect("the focus is back");
        assert!(rows.contains(&back), "in the panel");
        assert_eq!(
            area_text(&bench, back),
            "7",
            "in the row of the number typed"
        );

        let gauge = json!({ "id": "view.gauge" });
        run(&mut bench, TOOL_PICK.as_str(), gauge);
        typed_in(&mut bench, "8");
        let opens = json!({ "id": "gauge.color", "settings": {} });
        let swatch = bound(&bench, Part::Options, MARK_PICKER, opens);
        click_applied(&mut bench, swatch);
        assert!(data(&bench).picker.is_some(), "the bar's is open");
        named(&mut bench, NamedKey::Escape);
        assert_eq!(numbers(&bench).len(), 2, "two rows");
        let back = focused(&bench).expect("the focus is back from the bar's");
        assert_eq!(area_text(&bench, back), "8", "in the row typed in");
        run(
            &mut bench,
            "overlap.number",
            json!({ "inks": "8", "to": "7" }),
        );

        let square = mark_square(&bench, "3");
        click_applied(&mut bench, square);
        let second = bench.shell.open_window();
        let gone = invocation("overlap.remove", json!({ "inks": "7" }));
        bench.shell.run(second, gone);
        pump(&mut bench);
        named(&mut bench, NamedKey::Escape);
        assert_eq!(counts(&bench).len(), 1, "one row");
        assert_eq!(focused(&bench), None, "its row is gone");
    }

    /// the substrate's row and picker by input, on page 1.
    #[test]
    fn the_substrate_input() {
        let (mut bench, _file) = inks_bench(1200, 750);
        let one = |id: &str, settings: Value| vec![invocation(id, settings)];
        ran(&mut bench);
        let open = |bench: &mut Bench| {
            let swatch = rect(bench, substrate_swatch(bench)).center();
            press_at(bench, swatch, PointerButton::Primary, false);
            data(bench).picker.expect("the picker is open")
        };
        // A press and release on the swatch: the substrate's picker.
        let shown = open(&mut bench);
        assert_eq!(shown.form, Form::Substrate(SubstrateKind::Paper));
        assert_eq!(
            substrate_picker(&bench),
            ("Substrate".to_string(), "Paper or board".to_string())
        );
        // "Clear film", OK: the kind only.
        in_picker(&mut bench, SUBSTRATE_KIND.0, SUBSTRATE_KIND.1);
        let (x, y) = substrate_row("clear");
        in_picker(&mut bench, x, y);
        assert_eq!(ran(&mut bench), vec![], "nothing before OK");
        in_picker(&mut bench, SUBSTRATE_OK.0, SUBSTRATE_OK.1);
        assert_eq!(
            ran(&mut bench),
            one("substrate.kind", json!({ "kind": "clear" })),
            "a kind: its default color sent by no command"
        );
        assert!(data(&bench).picker.is_none());
        // R 200, "Clear film" again, OK: the color only.
        open(&mut bench);
        bench.harness.keyboard_type_chars("200");
        in_picker(&mut bench, SUBSTRATE_KIND.0, SUBSTRATE_KIND.1);
        in_picker(&mut bench, x, y);
        assert_eq!(
            data(&bench).picker.expect("open").fields,
            ["200", "255", "255"].map(str::to_string),
            "the pending kind again keeps the color"
        );
        in_picker(&mut bench, SUBSTRATE_OK.0, SUBSTRATE_OK.1);
        assert_eq!(
            ran(&mut bench),
            one(
                "substrate.color.rgb",
                json!({ "r": 200, "g": 255, "b": 255 })
            ),
            "the color only"
        );
        // Reset, OK: white paper by `substrate.reset`; in the Lab
        // model too.
        let reset = one("substrate.reset", json!({}));
        open(&mut bench);
        in_picker(&mut bench, SUBSTRATE_RESET.0, SUBSTRATE_RESET.1);
        in_picker(&mut bench, SUBSTRATE_OK.0, SUBSTRATE_OK.1);
        assert_eq!(ran(&mut bench), reset, "Reset");
        run(
            &mut bench,
            "substrate.color.rgb",
            json!({ "r": 190, "g": 150, "b": 105 }),
        );
        ran(&mut bench);
        open(&mut bench);
        in_picker(&mut bench, LAB.0, LAB.1);
        in_picker(&mut bench, SUBSTRATE_RESET.0, SUBSTRATE_RESET.1);
        in_picker(&mut bench, SUBSTRATE_OK.0, SUBSTRATE_OK.1);
        assert_eq!(ran(&mut bench), reset, "Reset in the Lab model");
        // White paper's picker: OK sends nothing.
        open(&mut bench);
        in_picker(&mut bench, SUBSTRATE_OK.0, SUBSTRATE_OK.1);
        assert_eq!(ran(&mut bench), vec![], "OK on white paper");
        // A change, Cancel: nothing.
        open(&mut bench);
        in_picker(&mut bench, 60.0, 100.0);
        in_picker(&mut bench, SUBSTRATE_CANCEL.0, SUBSTRATE_CANCEL.1);
        assert_eq!(ran(&mut bench), vec![], "Cancel");
        assert!(data(&bench).picker.is_none());
        // The list open, Escape: the list closed, the picker open.
        open(&mut bench);
        in_picker(&mut bench, SUBSTRATE_KIND.0, SUBSTRATE_KIND.1);
        assert!(data(&bench).picker.expect("open").listing);
        named(&mut bench, NamedKey::Escape);
        let shown = data(&bench).picker.expect("the picker stays");
        assert!(!shown.listing, "the list closed");
        named(&mut bench, NamedKey::Escape);
        assert!(data(&bench).picker.is_none());
        assert_eq!(ran(&mut bench), vec![], "Escape runs nothing");
        // A press on the row's text, moved to White's row and released: nothing.
        let text = rect(&bench, label_id(&bench, SIDE, "Substrate: Paper or board")).center();
        let white = ink_name(&bench, "White");
        drag_to(&mut bench, text, Point::new(text.x, white.y), true);
        assert_eq!(ran(&mut bench), vec![], "the row is not dragged");
        // "PANTONE 485 C" let go over the substrate's row: first.
        let from = ink_name(&bench, "PANTONE 485 C");
        drag_to(&mut bench, from, Point::new(from.x, text.y), true);
        assert_eq!(
            ran(&mut bench),
            one("ink.order.move", json!({ "ink": "PANTONE 485 C", "to": 1 })),
            "over the substrate's row"
        );
    }

    /// the rows' drags, the swatch, the Kind list, ▲ ▼, Cancel.
    ///
    #[test]
    fn the_kinds_and_the_order_input() {
        let (mut bench, _file) = inks_bench(1200, 750);
        let p485 = "PANTONE 485 C";
        let moved = |ink: &str, to: usize| {
            vec![invocation(
                "ink.order.move",
                json!({ "ink": ink, "to": to }),
            )]
        };
        let reset = |bench: &mut Bench| {
            run(bench, "ink.order.reset", json!({}));
            ran(bench);
        };
        ran(&mut bench);
        // A move of 3 px is a click: no command.
        let from = ink_name(&bench, p485);
        drag_to(&mut bench, from, from + (0.0, 3.0), true);
        assert_eq!(ran(&mut bench), vec![], "a move of 3 px");
        // To the gap above Cyan: 1.
        let cyan = rect(&bench, row_of(&bench, "Cyan"));
        drag_to(&mut bench, from, Point::new(from.x, cyan.y0 + 2.0), true);
        assert_eq!(ran(&mut bench), moved(p485, 1), "above Cyan");
        reset(&mut bench);
        // Cyan into the gap under Magenta: 2.
        let magenta = rect(&bench, row_of(&bench, "Magenta"));
        let at = ink_name(&bench, "Cyan");
        drag_to(&mut bench, at, Point::new(at.x, magenta.y1 - 2.0), true);
        assert_eq!(ran(&mut bench), moved("Cyan", 2), "under Magenta");
        reset(&mut bench);
        // Yellow released over "All inks": 1.
        let all = rect(&bench, label_id(&bench, SIDE, "All inks"));
        let at = ink_name(&bench, "Yellow");
        drag_to(&mut bench, at, Point::new(at.x, all.center().y), true);
        assert_eq!(ran(&mut bench), moved("Yellow", 1), "over All inks");
        reset(&mut bench);
        // A release over the section above, in the side panel: none.
        let above = rect(&bench, label_id(&bench, SIDE, "Quality Control"));
        let at = ink_name(&bench, "Yellow");
        drag_to(&mut bench, at, Point::new(at.x, above.center().y), true);
        assert_eq!(ran(&mut bench), vec![], "over the section above");
        // A release left of the panel: none.
        let side = bench.state.side_rect.get();
        let at = ink_name(&bench, "Yellow");
        drag_to(&mut bench, at, Point::new(side.x0 - 40.0, cyan.y0), true);
        assert_eq!(ran(&mut bench), vec![], "left of the panel");
        // A drag ended by a move with no button held: nothing, the focus given back.
        let focused = bench.harness.focused_widget_id();
        let to = Point::new(from.x, cyan.y0 + 2.0);
        drag_to(&mut bench, from, to, false);
        assert_ne!(
            bench.harness.focused_widget_id(),
            focused,
            "a drag takes it"
        );
        bench
            .harness
            .process_pointer_event(Pointer::Move(PointerUpdate {
                pointer: PRIMARY_MOUSE,
                current: PointerState {
                    position: PhysicalPosition::new(to.x, to.y),
                    scale_factor: 1.0,
                    ..PointerState::default()
                },
                coalesced: vec![],
                predicted: vec![],
            }));
        pump(&mut bench);
        assert_eq!(bench.harness.focused_widget_id(), focused, "given back");
        bench
            .harness
            .mouse_button_release(Some(PointerButton::Primary));
        pump(&mut bench);
        assert_eq!(ran(&mut bench), vec![], "a move with no button held");
        // Escape before the release: nothing, drawing goes on.
        drag_to(&mut bench, from, Point::new(from.x, cyan.y0 + 2.0), false);
        named(&mut bench, NamedKey::Escape);
        bench
            .harness
            .mouse_button_release(Some(PointerButton::Primary));
        pump(&mut bench);
        assert_eq!(ran(&mut bench), vec![], "Escape cancels, consumed");
        assert!(!data(&bench).status.contains("Drawing stopped"));
        // A drag started on the swatch moves the row and opens no picker.
        let swatch = rect(&bench, swatch_of(&bench, p485)).center();
        drag_to(
            &mut bench,
            swatch,
            Point::new(swatch.x, cyan.y0 + 2.0),
            true,
        );
        assert_eq!(ran(&mut bench), moved(p485, 1), "a drag from the swatch");
        assert!(data(&bench).picker.is_none(), "a drag opens no picker");
        reset(&mut bench);
        // A drag from the swatch, Escape, a release 3 px from the press: no picker.
        let swatch = rect(&bench, swatch_of(&bench, p485)).center();
        drag_to(
            &mut bench,
            swatch,
            Point::new(swatch.x, cyan.y0 + 2.0),
            false,
        );
        named(&mut bench, NamedKey::Escape);
        bench.harness.mouse_move(swatch + (0.0, 3.0));
        bench
            .harness
            .mouse_button_release(Some(PointerButton::Primary));
        pump(&mut bench);
        assert_eq!(
            ran(&mut bench),
            vec![],
            "a drag, Escape, a release near the press"
        );
        assert!(data(&bench).picker.is_none(), "a drag ran: no picker");
        // A press on the swatch, a move of 3 px, a release: the picker.
        drag_to(&mut bench, swatch, swatch + (0.0, 3.0), true);
        assert!(data(&bench).picker.is_some(), "a click opens the picker");
        ran(&mut bench);
        // The Kind button, "Opaque", Enter.
        in_picker(&mut bench, KIND_BUTTON.0, KIND_BUTTON.1);
        let (x, y) = kind_row(&bench, "opaque");
        in_picker(&mut bench, x, y);
        assert_eq!(ran(&mut bench), vec![], "nothing before OK");
        named(&mut bench, NamedKey::Enter);
        let kind = |kind: &str| vec![invocation("ink.kind", json!({ "ink": p485, "kind": kind }))];
        assert_eq!(ran(&mut bench), kind("opaque"), "the kind at OK");
        run(
            &mut bench,
            "ink.kind",
            json!({ "ink": p485, "kind": "normal" }),
        );
        ran(&mut bench);
        let picker = |bench: &mut Bench, ink: &str| {
            let swatch = swatch_of(bench, ink);
            click(bench, swatch);
            data(bench).picker.expect("the picker is open")
        };
        // "Opaque", then "Normal", OK: none.
        picker(&mut bench, p485);
        for kind in ["opaque", "normal"] {
            in_picker(&mut bench, KIND_BUTTON.0, KIND_BUTTON.1);
            let (x, y) = kind_row(&bench, kind);
            in_picker(&mut bench, x, y);
        }
        in_picker(&mut bench, OK.0, OK.1);
        assert_eq!(ran(&mut bench), vec![], "back to its kind");
        // The list opened, Escape: the list closed, the picker open, nothing run.
        picker(&mut bench, p485);
        in_picker(&mut bench, KIND_BUTTON.0, KIND_BUTTON.1);
        named(&mut bench, NamedKey::Escape);
        let shown = data(&bench).picker.expect("the picker stays");
        assert!(!shown.listing, "the list closed");
        assert_eq!(ran(&mut bench), vec![]);
        // ▲ twice, OK: its place less 2.
        for _ in 0..2 {
            in_picker(&mut bench, EARLIER.0, EARLIER.1);
        }
        assert_eq!(ran(&mut bench), vec![], "the place applies at OK");
        in_picker(&mut bench, OK.0, OK.1);
        assert_eq!(ran(&mut bench), moved(p485, 3), "▲ twice");
        reset(&mut bench);
        // ▲ on the first ink: disabled.
        picker(&mut bench, "Cyan");
        in_picker(&mut bench, EARLIER.0, EARLIER.1);
        assert_eq!(data(&bench).picker.expect("open").place, 1, "▲ disabled");
        in_picker(&mut bench, OK.0, OK.1);
        assert_eq!(ran(&mut bench), vec![]);
        // ▲ then ▼, OK: none.
        picker(&mut bench, p485);
        in_picker(&mut bench, EARLIER.0, EARLIER.1);
        in_picker(&mut bench, LATER.0, LATER.1);
        in_picker(&mut bench, OK.0, OK.1);
        assert_eq!(ran(&mut bench), vec![], "▲ then ▼");
        // A change, then Cancel: none.
        picker(&mut bench, p485);
        in_picker(&mut bench, KIND_BUTTON.0, KIND_BUTTON.1);
        let (x, y) = kind_row(&bench, "technical");
        in_picker(&mut bench, x, y);
        in_picker(&mut bench, EARLIER.0, EARLIER.1);
        in_picker(&mut bench, CANCEL.0, CANCEL.1);
        assert_eq!(ran(&mut bench), vec![], "Cancel");
        assert!(data(&bench).picker.is_none());
        // the page tries the kind OK would leave, whatever set it: the list, a
        // method, Reset.
        let tried = |bench: &Bench| {
            let session = bench.shell.session();
            session.tried_value(bench.window).map(|(kind, _)| kind)
        };
        keep_methods(&mut bench, &[("screen", MethodKind::Opaque, None)]);
        picker(&mut bench, p485);
        assert_eq!(tried(&bench), None, "as in force");
        pick_kind(&mut bench, "technical");
        assert_eq!(tried(&bench), Some(InkKind::Technical));
        in_picker(&mut bench, CANCEL.0, CANCEL.1);
        picker(&mut bench, p485);
        pick_method(&mut bench, "Screen Printing");
        assert_eq!(tried(&bench), Some(InkKind::Opaque), "the method's");
        in_picker(&mut bench, CANCEL.0, CANCEL.1);
        let varnish = json!({ "ink": p485, "kind": "varnish" });
        run(&mut bench, "ink.kind", varnish);
        ran(&mut bench);
        picker(&mut bench, p485);
        in_picker(&mut bench, RESET.0, RESET.1);
        assert_eq!(tried(&bench), Some(InkKind::Normal), "the source's");
    }

    /// The picker's Printing method button, in its coordinates.
    const METHOD_BUTTON: (f64, f64) = (184.0, 344.0);

    /// The method list's `at`-th row shown, in the picker's coordinates: it opens upward from
    /// y 332, 24 a row, eleven rows at most.
    fn method_row(at: usize) -> (f64, f64) {
        (250.0, 80.0 + 24.0 * at as f64)
    }

    /// The open picker's pending method and the rows of its list, in English.
    fn methods(bench: &Bench) -> (String, Vec<String>) {
        let shown = data(bench).picker.expect("the picker is open");
        let tables = bench.shell.registrar().text_tables();
        let text = |source: &ifpdf_view_commands::Text| crate::content::text(tables, source);
        (
            text(&shown.method),
            shown.methods.iter().map(text).collect(),
        )
    }

    /// Picks `name` in the open picker's method list; one of the first eleven rows.
    fn pick_method(bench: &mut Bench, name: &str) {
        let at = methods(bench).1.iter().position(|row| row == name);
        let at = at.unwrap_or_else(|| panic!("a row of {name}"));
        in_picker(bench, METHOD_BUTTON.0, METHOD_BUTTON.1);
        let (x, y) = method_row(at);
        in_picker(bench, x, y);
    }

    /// Picks `kind` in the open picker's Kind list.
    fn pick_kind(bench: &mut Bench, kind: &str) {
        in_picker(bench, KIND_BUTTON.0, KIND_BUTTON.1);
        let (x, y) = kind_row(bench, kind);
        in_picker(bench, x, y);
    }

    /// Puts methods into the settings: each its name, its kind and its percent.
    pub(crate) fn kept_methods(
        shell: &mut crate::shell::Shell,
        methods: &[(&str, MethodKind, Option<u8>)],
    ) {
        let mut start = shell.session().start_arrangement().clone();
        let kept = |&(name, kind, percent): &(&str, _, _)| KeptMethod {
            name: name.to_string(),
            kind,
            percent,
        };
        start.methods = methods.iter().map(kept).collect();
        shell.set_start_arrangement(start);
    }

    /// [`kept_methods`] of the bench's shell, and a round of it.
    fn keep_methods(bench: &mut Bench, methods: &[(&str, MethodKind, Option<u8>)]) {
        kept_methods(&mut bench.shell, methods);
        pump(bench);
    }

    /// the table of the picker's Printing method row: the Kind and
    /// its source before OK, then what OK runs. The library: Screen Printing Opaque, Flexo
    /// Normal, the rest Not Set.
    #[test]
    fn the_picked_method() {
        let p485 = "PANTONE 485 C";
        let library = |bench: &mut Bench| {
            let kept = [
                ("screen", MethodKind::Opaque),
                ("flexo", MethodKind::Normal),
            ];
            keep_methods(bench, &kept.map(|(name, kind)| (name, kind, None)));
        };
        // The file silent on every spot ink and no method in it.
        let silent = || {
            let (mut bench, file) = inks_bench(1200, 750);
            library(&mut bench);
            (bench, file)
        };
        // White by the file: `kind` and `method`.
        let white = |kind: Applied<(FileKind, u8)>, method: &'static str| {
            let file = File::new("inks", &ifpdf_view_document::testing::inks_pdf());
            let stub = SourcedStub {
                cyan: None,
                white: Some((kind, method)),
            };
            let mut bench = bench(Arc::new(stub), 1200, 750);
            open(&mut bench, &file);
            (bench, file)
        };
        let normal = || {
            let (mut bench, file) = white(Applied::Applied((FileKind::Normal, 0)), "Letterpress");
            library(&mut bench);
            (bench, file)
        };
        let picker = |bench: &mut Bench, ink: &str| {
            let swatch = swatch_of(bench, ink);
            click(bench, swatch);
            ran(bench);
        };
        let shown = |bench: &Bench| {
            let kind = data(bench).picker.expect("the picker is open").kind;
            (kind, sources(bench)[0].clone())
        };
        let by_method = |kind| (kind, "by the method".to_string());
        let changed = |kind| (kind, "changed".to_string());
        let ok = |bench: &mut Bench| {
            in_picker(bench, OK.0, OK.1);
            assert!(data(bench).picker.is_none(), "OK closes");
            ran(bench)
        };
        let applies = |bench: &Bench, ink: &str| {
            let view = bench.shell.session().view(bench.window).expect("a view");
            view.inks().kind(ink)
        };
        let method_of = |ink: &str, method: &str| {
            invocation("ink.method", json!({ "ink": ink, "method": method }))
        };
        let kind_of =
            |ink: &str, kind: &str| invocation("ink.kind", json!({ "ink": ink, "kind": kind }));

        // 1: the file silent; a method that brings Opaque picked.
        let (mut bench, _file) = silent();
        picker(&mut bench, p485);
        pick_method(&mut bench, "Screen Printing");
        assert_eq!(shown(&bench), by_method(ShownKind::Opaque), "row 1");
        assert_eq!(ok(&mut bench), [method_of(p485, "screen")], "row 1");

        // 2: the file says Normal; the same, then a method at Not Set: the file's again.
        let (mut bench, _file) = normal();
        picker(&mut bench, "White");
        pick_method(&mut bench, "Screen Printing");
        assert_eq!(shown(&bench), by_method(ShownKind::Opaque), "row 2");
        assert_eq!(ok(&mut bench), [method_of("White", "screen")], "row 2");
        picker(&mut bench, "White");
        pick_method(&mut bench, "Offset");
        let from_file = (ShownKind::Normal, "from the file".to_string());
        assert_eq!(shown(&bench), from_file, "row 2, Not Set");
        assert_eq!(ok(&mut bench), [method_of("White", "offset")], "row 2");
        assert_eq!(applies(&bench, "White"), InkKind::Normal, "row 2");

        // 3: the same, then Kind to Normal by hand.
        let (mut bench, _file) = normal();
        picker(&mut bench, "White");
        pick_method(&mut bench, "Screen Printing");
        pick_kind(&mut bench, "normal");
        assert_eq!(shown(&bench), changed(ShownKind::Normal), "row 3");
        let runs = [method_of("White", "screen"), kind_of("White", "normal")];
        assert_eq!(ok(&mut bench), runs, "row 3");
        assert_eq!(applies(&bench, "White"), InkKind::Normal, "row 3");

        // 4: Opaque by hand from before; a method that brings Normal picked. 5: then a method at
        // Not Set.
        let by_hand = || {
            let (mut bench, file) = silent();
            let settings = json!({ "ink": p485, "kind": "opaque" });
            run(&mut bench, "ink.kind", settings);
            picker(&mut bench, p485);
            pick_method(&mut bench, "Flexo");
            (bench, file)
        };
        let (mut bench, _file) = by_hand();
        assert_eq!(shown(&bench), by_method(ShownKind::Normal), "row 4");
        let runs = [method_of(p485, "flexo"), kind_of(p485, "normal")];
        assert_eq!(ok(&mut bench), runs, "row 4");
        let (mut bench, _file) = by_hand();
        pick_method(&mut bench, "Offset");
        assert_eq!(shown(&bench), changed(ShownKind::Opaque), "row 5");
        assert_eq!(ok(&mut bench), [method_of(p485, "offset")], "row 5");

        // 6: a process ink; a Technical or Varnish kind picked before the method: neither moves.
        let (mut bench, _file) = silent();
        picker(&mut bench, "Cyan");
        pick_method(&mut bench, "Screen Printing");
        let default = (ShownKind::Normal, "default".to_string());
        assert_eq!(shown(&bench), default, "row 6, Cyan");
        assert_eq!(ok(&mut bench), [method_of("Cyan", "screen")], "row 6");
        for (name, kind) in [
            ("technical", ShownKind::Technical),
            ("varnish", ShownKind::Varnish),
        ] {
            let (mut bench, _file) = silent();
            picker(&mut bench, p485);
            pick_kind(&mut bench, name);
            pick_method(&mut bench, "Screen Printing");
            assert_eq!(shown(&bench), changed(kind), "row 6, {name}");
            let runs = [method_of(p485, "screen"), kind_of(p485, name)];
            assert_eq!(ok(&mut bench), runs, "row 6, {name}");
        }

        // 7: an earlier choice of a method that brings Opaque; Reset.
        let (mut bench, _file) = normal();
        let earlier = json!({ "ink": "White", "method": "screen" });
        run(&mut bench, "ink.method", earlier);
        picker(&mut bench, "White");
        in_picker(&mut bench, RESET.0, RESET.1);
        assert_eq!(shown(&bench), from_file, "row 7");
        assert_eq!(methods(&bench).0, "Letterpress", "row 7");
        assert_eq!(sources(&bench)[2], "from the file", "row 7");
        let runs = ok(&mut bench);
        assert_eq!(
            runs.first(),
            Some(&method_of("White", "letterpress")),
            "row 7"
        );
        let ids: Vec<&str> = runs.iter().map(|run| run.id.as_str()).collect();
        assert_eq!(ids, ["ink.method", "ink.color.rgb"], "row 7: no ink.kind");

        // 8: the file silent on the kind; Opaque by hand from before, then the file's method set
        // to Opaque in the library; Reset asks for the kind by hand, hidden as it is.
        let (mut bench, _file) = white(Applied::Absent, "ScreenPrinting");
        let settings = json!({ "ink": "White", "kind": "opaque" });
        run(&mut bench, "ink.kind", settings);
        keep_methods(&mut bench, &[("screen", MethodKind::Opaque, None)]);
        picker(&mut bench, "White");
        in_picker(&mut bench, RESET.0, RESET.1);
        assert_eq!(shown(&bench), by_method(ShownKind::Opaque), "row 8");
        let runs = ok(&mut bench);
        assert_eq!(runs.first(), Some(&kind_of("White", "opaque")), "row 8");
        let ids: Vec<&str> = runs.iter().map(|run| run.id.as_str()).collect();
        assert_eq!(ids, ["ink.kind", "ink.color.rgb"], "row 8");
        keep_methods(&mut bench, &[]);
        picker(&mut bench, "White");
        let default = (ShownKind::Normal, "default".to_string());
        assert_eq!(shown(&bench), default, "row 8, the method at Not Set");
    }

    /// the Opacity row's number and source are of the value OK would leave, by the pending
    /// kind and method; a kind picked again shows the user's own value where OK sends nothing, and
    /// Reset asks for the source's though the kinds are equal. In Simple the window is as before.
    #[test]
    fn the_opacity_row() {
        let white = white_bench;
        let picker = |bench: &mut Bench| {
            let swatch = swatch_of(bench, "White");
            click(bench, swatch);
            ran(bench);
        };
        let row = |bench: &Bench| {
            let number = opacity(bench).expect("the row");
            (number, sources(bench)[0].clone())
        };
        let is = |number: Option<u8>, source: &str| (number, source.to_string());

        let (mut bench, _file) = white(153);
        keep_methods(&mut bench, &[("screen", MethodKind::Opaque, None)]);
        picker(&mut bench);
        assert_eq!(row(&bench), is(Some(60), "from the file"));
        pick_kind(&mut bench, "normal");
        assert_eq!(row(&bench), is(None, "changed"));
        pick_kind(&mut bench, "opaque");
        assert_eq!(row(&bench), is(None, "changed"));
        pick_kind(&mut bench, "semi-opaque");
        assert_eq!(row(&bench), is(Some(60), "from the file"));
        pick_method(&mut bench, "Screen Printing");
        assert_eq!(row(&bench), is(None, "by the method"));
        in_picker(&mut bench, CANCEL.0, CANCEL.1);

        // Opaque by hand where 30 % reads as Normal.
        let (mut bench, _file) = white(77);
        let kind = |kind: &str| json!({ "ink": "White", "kind": kind });
        run(&mut bench, "app.overlay", json!({ "mode": "simple" }));
        run(&mut bench, "ink.kind", kind("opaque"));
        run(&mut bench, "app.overlay", json!({ "mode": "simulation" }));
        picker(&mut bench);
        assert_eq!(row(&bench), is(None, "changed"));
        pick_kind(&mut bench, "normal");
        assert_eq!(row(&bench), is(None, "changed"));
        pick_kind(&mut bench, "opaque");
        assert_eq!(row(&bench), is(None, "changed"));
        in_picker(&mut bench, OK.0, OK.1);
        assert_eq!(ran(&mut bench), vec![], "OK sends nothing");
        picker(&mut bench);
        in_picker(&mut bench, RESET.0, RESET.1);
        assert_eq!(row(&bench), is(Some(30), "from the file"));
        in_picker(&mut bench, OK.0, OK.1);
        let sent = invocation("ink.kind", kind("semi-opaque"));
        assert_eq!(ran(&mut bench).first(), Some(&sent));
        picker(&mut bench);
        assert_eq!(row(&bench), is(Some(30), "from the file"), "what OK left");

        // The mode changed while it is open.
        run(&mut bench, "app.overlay", json!({ "mode": "simple" }));
        assert_eq!(opacity(&bench), None);
        assert_eq!(picker_box(&bench).size(), BOX, "as before");
        assert_eq!(sources(&bench)[0], "from the file, 0.3");
    }

    /// The inks sample with White of an opacity by the file, of 255.
    fn white_bench(opacity: u8) -> (Bench, File) {
        let file = File::new("inks", &ifpdf_view_document::testing::inks_pdf());
        // The kind as the simple mode reads it, the file's gatherer gives.
        let kind = match opacity {
            128.. => FileKind::Opaque,
            _ => FileKind::Normal,
        };
        let value = Applied::Applied((kind, opacity));
        let stub = SourcedStub {
            cyan: None,
            white: Some((value, "Letterpress")),
        };
        let mut bench = bench(Arc::new(stub), 1200, 750);
        open(&mut bench, &file);
        (bench, file)
    }

    /// Opens the picker of `ink`, forgetting what ran before.
    fn open_picker_of(bench: &mut Bench, ink: &str) {
        let swatch = swatch_of(bench, ink);
        click(bench, swatch);
        ran(bench);
    }

    /// The description of the kind mark in `ink`'s row; `None` without a mark.
    fn mark_of(bench: &mut Bench, ink: &str) -> Option<String> {
        use masonry::accesskit::{NodeId, TreeId};
        fn walk(widget: masonry::core::WidgetRef<'_, dyn Widget>) -> Option<WidgetId> {
            if widget.short_type_name() == "KindMark" {
                return Some(widget.id());
            }
            widget.children().into_iter().find_map(walk)
        }
        let row = row_of(bench, ink);
        let mark = walk(bench.harness.get_widget_with_id(row))?;
        let _ = bench.harness.render();
        let tree = bench.harness.access_tree();
        let node = (tree.state()).node_by_tree_local_id(NodeId::from(mark), TreeId::ROOT);
        node.expect("an accessibility node").description()
    }

    /// The kind and the opacity White is drawn with.
    fn white_drawn(bench: &Bench) -> (InkKind, u8) {
        let view = bench.shell.session().view(bench.window).expect("a view");
        let shown = view.shown_inks();
        let white = shown.inks.iter().find(|ink| ink.name == "White");
        white.map(|ink| (ink.kind, ink.opacity)).expect("White")
    }

    /// what an ink of each solidity shows, in both modes: its kind, the number in the
    /// picker's Opacity row, and its mark's tip.
    #[test]
    fn semi_opaque_by_solidity() {
        use ShownKind::{Normal, Opaque, SemiOpaque};
        let semi = |percent: u8| {
            format!(
                "Semi-opaque, {percent} %: covers the inks printed before it by {percent} % \
                 (from the file)"
            )
        };
        let hides = "Opaque: hides the inks printed before it (from the file)";
        // Solidity, 0–255: 0, 0.003, 0.01, 0.3, 0.6, 0.99, 0.997, 1.
        let table = [
            (0, Normal, None, None),
            (1, Normal, None, None),
            (3, SemiOpaque, Some(1), Some(semi(1))),
            (77, SemiOpaque, Some(30), Some(semi(30))),
            (153, SemiOpaque, Some(60), Some(semi(60))),
            (252, SemiOpaque, Some(99), Some(semi(99))),
            (254, Opaque, None, Some(hides.to_string())),
            (255, Opaque, None, Some(hides.to_string())),
        ];
        for (opacity_of_255, kind, number, mark) in table {
            let (mut bench, _file) = white_bench(opacity_of_255);
            let simulation = (kind, Some(number), mark);
            let at_half = opacity_of_255 >= 128;
            let simple_kind = if at_half { Opaque } else { Normal };
            for (mode, (kind, row, mark)) in [
                ("simulation", simulation),
                ("simple", (simple_kind, None, None)),
            ] {
                run(&mut bench, "app.overlay", json!({ "mode": mode }));
                open_picker_of(&mut bench, "White");
                let shown = data(&bench).picker.expect("the picker is open");
                assert_eq!(
                    (shown.kind, shown.opacity),
                    (kind, row),
                    "{opacity_of_255}, {mode}"
                );
                in_picker(&mut bench, CANCEL.0, CANCEL.1);
                let tip = mark_of(&mut bench, "White");
                match mode {
                    // Simple's tip keeps the source's solidity in its words.
                    "simple" => assert_eq!(
                        tip.map(|tip| tip.starts_with("Opaque: hides")),
                        at_half.then_some(true),
                        "{opacity_of_255}, {mode}"
                    ),
                    _ => assert_eq!(tip, mark, "{opacity_of_255}, {mode}"),
                }
            }
        }
    }

    /// the picker of a 30 % ink: Semi-opaque with its number; Opaque picked is 100 %, a
    /// change OK sends; Semi-opaque picked again brings the source's back.
    #[test]
    fn semi_opaque_in_the_picker() {
        let (mut bench, _file) = white_bench(77);
        let state = |bench: &Bench| {
            let shown = data(bench).picker.expect("the picker is open");
            (shown.kind, shown.opacity, sources(bench)[0].clone())
        };
        let own = |bench: &Bench| {
            let view = bench.shell.session().view(bench.window).expect("a view");
            view.inks().user_kind("White")
        };
        let kind = |kind: &str| invocation("ink.kind", json!({ "ink": "White", "kind": kind }));
        let semi = (
            ShownKind::SemiOpaque,
            Some(Some(30)),
            "from the file".to_string(),
        );
        open_picker_of(&mut bench, "White");
        assert_eq!(state(&bench), semi);
        in_picker(&mut bench, KIND_BUTTON.0, KIND_BUTTON.1);
        assert_render_snapshot!(bench.harness, "inks_15_semi_opaque_list");
        in_picker(&mut bench, KIND_BUTTON.0, KIND_BUTTON.1);
        pick_kind(&mut bench, "opaque");
        let opaque = (ShownKind::Opaque, Some(None), "changed".to_string());
        assert_eq!(state(&bench), opaque);
        in_picker(&mut bench, OK.0, OK.1);
        assert_eq!(ran(&mut bench), [kind("opaque")]);
        let (full, _other) = white_bench(255);
        assert_eq!(white_drawn(&bench), white_drawn(&full), "as at 100 %");

        open_picker_of(&mut bench, "White");
        pick_kind(&mut bench, "semi-opaque");
        assert_eq!(state(&bench), semi);
        in_picker(&mut bench, OK.0, OK.1);
        assert_eq!(ran(&mut bench), [kind("semi-opaque")]);
        assert_eq!(own(&bench), None, "no kind of one's own");
        assert_eq!(white_drawn(&bench), (InkKind::Opaque, 77));
    }

    /// the up and down keys on Kind step over the list's rows, Semi-opaque among them
    /// only for an ink that has it.
    #[test]
    fn the_keys_step_over_semi_opaque() {
        use ShownKind::{Normal, Opaque, SemiOpaque, Technical};
        let steps = |bench: &mut Bench, keys: &[NamedKey]| {
            for _ in 0..3 {
                named(bench, NamedKey::Tab);
            }
            let mut kinds = Vec::new();
            for &key in keys {
                named(bench, key);
                kinds.push(data(bench).picker.expect("open").kind);
            }
            kinds
        };
        let (down, up) = (NamedKey::ArrowDown, NamedKey::ArrowUp);
        let (mut bench, _file) = white_bench(77);
        open_picker_of(&mut bench, "White");
        let kinds = steps(&mut bench, &[up, down, down, up, up]);
        assert_eq!(kinds, [Opaque, SemiOpaque, Technical, SemiOpaque, Opaque]);
        let (mut bench, _file) = inks_bench(1200, 750);
        open_picker_of(&mut bench, "PANTONE 485 C");
        assert_eq!(data(&bench).picker.expect("open").kind, Normal);
        let kinds = steps(&mut bench, &[down, down, up]);
        assert_eq!(kinds, [Opaque, Technical, Opaque]);
    }



    pub(crate) struct Dye {
        /// The inks it was asked a field of.
        asked: Arc<Mutex<Vec<String>>>,
        /// It answers with a command that is not its own, which stops it.
        wrong: Arc<AtomicBool>,
    }

    impl Dye {
        const BARE: &str = "Magenta";
        pub(crate) const SET: &str = "dye.set";

        /// What makes it, with what its instances share: the inks asked of and whether it strays.
        pub(crate) fn made() -> (GuestMaker, Arc<Mutex<Vec<String>>>, Arc<AtomicBool>) {
            let (asked, wrong) = (Arc::default(), Arc::default());
            let told = (Arc::clone(&asked), Arc::clone(&wrong));
            let make = move || -> Box<dyn ifpdf_view_extension::Guest> {
                let (asked, wrong) = told.clone();
                Box::new(Dye { asked, wrong })
            };
            (Arc::new(make), asked, wrong)
        }
    }

    impl ifpdf_view_extension::Guest for Dye {
        fn declare(&self) -> ifpdf_view_extension::Declaration {
            use ifpdf_view_extension as wire;
            wire::Declaration {
                about: wire::About {
                    id: "dye".to_string(),
                    name: "command-dye-set".to_string(),
                    ..Default::default()
                },
                opacity: true,
                commands: vec![wire::CommandDecl {
                    id: Dye::SET.to_string(),
                    settings: json!({
                        "type": "object",
                        "properties": { "ink": {}, "method": {}, "percent": {} },
                    }),
                    output: json!({ "type": "object" }),
                    ..Default::default()
                }],
                texts: vec![wire::TextTable {
                    language: "en".to_string(),
                    ftl: "command-dye-set = Dye\n    .description = Set how much an ink covers.\n"
                        .to_string(),
                }],
                ..Default::default()
            }
        }

        fn handle(
            &mut self,
            _: &mut dyn ifpdf_view_extension::Reach,
            request: ifpdf_view_extension::Request,
        ) -> Result<ifpdf_view_extension::Response, ifpdf_view_extension::Failure> {
            use ifpdf_view_extension as wire;
            Ok(match request {
                wire::Request::Run { settings, .. } => {
                    let percent = settings["percent"].as_u64().map(|percent| percent as u8);
                    let effect = match settings["method"].as_str() {
                        Some(method) => wire::Effect::MethodOpacity {
                            method: method.to_string(),
                            percent: percent.unwrap_or_default(),
                        },
                        None => wire::Effect::Opacity {
                            ink: settings["ink"].as_str().unwrap_or_default().to_string(),
                            percent,
                        },
                    };
                    wire::Response::Ran {
                        output: json!({}),
                        effects: vec![effect],
                    }
                }
                wire::Request::InkOpacity { .. } | wire::Request::MethodOpacity { .. } => {
                    let (of, name, percent) = match request {
                        wire::Request::MethodOpacity { method, percent } => {
                            ("method", method, percent)
                        }
                        wire::Request::InkOpacity { ink, percent, .. } => {
                            self.asked.lock().unwrap().push(ink.clone());
                            ("ink", ink, percent)
                        }
                        _ => return Ok(wire::Response::Done),
                    };
                    let wrong = self.wrong.load(std::sync::atomic::Ordering::Relaxed);
                    let amount = wire::Content::Amount {
                        label: wire::Text::Plain(String::new()),
                        value: f64::from(percent),
                        decimals: 0,
                        unit: wire::Text::Plain(String::new()),
                        tip: Some(wire::Text::Key("command-dye-set".to_string())),
                        run: wire::Invocation {
                            id: if wrong { "ink.kind" } else { Dye::SET }.to_string(),
                            settings: json!({ of: name }),
                        },
                        key: "percent".to_string(),
                        enabled: true,
                        length: None,
                        range: None,
                        check: None,
                    };
                    wire::Response::Content((name != Dye::BARE).then(|| wire::Content::Stepped {
                        amount: Box::new(amount),
                        step: [1.0, 10.0],
                    }))
                }
                _ => wire::Response::Done,
            })
        }
    }

    /// A bench of `render` with [`Dye`], and what the extension shares.
    fn dyed_bench(render: Arc<dyn Render>) -> (Bench, Arc<Mutex<Vec<String>>>, Arc<AtomicBool>) {
        let (dye, asked, wrong) = Dye::made();
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View's extension");
        registrar.guest_module(dye).expect("the dye");
        let bench = testing::bench_at("ifPDF View", registrar, render, (1200, 750), 1.0, None);
        (bench, asked, wrong)
    }

    /// A bench of the inks sample with [`Dye`].
    struct Dyed {
        bench: Bench,
        _file: File,
        asked: Arc<Mutex<Vec<String>>>,
        wrong: Arc<AtomicBool>,
    }

    impl Dyed {
        /// White at `source` of 255 by the file, or with none.
        fn new(source: Option<u8>) -> Dyed {
            let file = File::new("inks", &ifpdf_view_document::testing::inks_pdf());
            let value = source.map_or(Applied::Absent, |opacity| {
                Applied::Applied((FileKind::Normal, opacity))
            });
            let stub = SourcedStub {
                cyan: None,
                white: Some((value, "Letterpress")),
            };
            let (mut bench, asked, wrong) = dyed_bench(Arc::new(stub));
            open(&mut bench, &file);
            Dyed {
                bench,
                _file: file,
                asked,
                wrong,
            }
        }

        /// The extension sets White's own percent.
        fn own(&mut self, percent: u8) {
            let settings = json!({ "ink": "White", "percent": percent });
            run(&mut self.bench, Dye::SET, settings);
        }

        /// The extension answers wrong and is stopped, with no round of the program.
        fn stop(&self) {
            self.wrong.store(true, std::sync::atomic::Ordering::Relaxed);
            let session = self.bench.shell.session();
            assert_eq!(session.opacity_field(self.bench.window, "White"), None);
            assert_eq!(session.opacity_by(self.bench.window), None, "stopped");
        }

        fn percent_area(&self) -> WidgetId {
            let id = self
                .bench
                .state
                .picker
                .widget()
                .expect("the picker is open");
            let widget = self.bench.harness.get_widget_with_id(id);
            let picker = widget.downcast::<Picker>().expect("a picker");
            picker.inner().percent_area().expect("the field")
        }

        /// The field's text typed anew, not yet applied.
        fn typed(&mut self, text: &str) {
            in_picker(&mut self.bench, 156.0, 316.0);
            let area = self.percent_area();
            assert_eq!(self.bench.harness.focused_widget_id(), Some(area));
            (self.bench.harness).edit_widget_with_id(area, |mut area| {
                crate::view::select_all(area.downcast());
            });
            if text.is_empty() {
                named(&mut self.bench, NamedKey::Backspace);
            } else {
                type_text(&mut self.bench, text);
            }
        }

        /// The field's text typed and applied by leaving it.
        fn applied(&mut self, text: &str) {
            self.typed(text);
            named(&mut self.bench, NamedKey::Tab);
        }

        /// Up or Down in the field, by the application's road; the number then.
        fn step(&mut self, key: NamedKey, modifiers: Modifiers) -> Option<u8> {
            let code = match key {
                NamedKey::ArrowUp => Code::ArrowUp,
                _ => Code::ArrowDown,
            };
            for state in [KeyState::Down, KeyState::Up] {
                self.bench.key_event(KeyboardEvent {
                    state,
                    code,
                    key: Logical::Named(key),
                    modifiers,
                    ..KeyboardEvent::default()
                });
            }
            pump(&mut self.bench);
            let shown = data(&self.bench).picker.expect("the picker is open");
            let text = shown.entry.expect("the field").text;
            assert_eq!(area_text(&self.bench, self.percent_area()), text);
            assert_eq!(text.parse().ok(), shown.opacity.flatten());
            shown.opacity.flatten()
        }

        /// The Opacity row: its number, whether it is a field, its source.
        fn row(&self) -> (Option<u8>, bool, String) {
            let shown = data(&self.bench).picker.expect("the picker is open");
            let source = sources(&self.bench)[0].clone();
            (shown.opacity.flatten(), shown.entry.is_some(), source)
        }

        /// Whether the Kind list has Semi-opaque.
        fn offers(&self) -> bool {
            let shown = data(&self.bench).picker.expect("the picker is open");
            shown.kinds.contains(&ShownKind::SemiOpaque)
        }

        fn image(&self) -> Vec<u8> {
            let view = self.bench.shell.session().view(self.bench.window);
            let shown = view.expect("a view").shown().expect("an image");
            shown.rgba.to_vec()
        }

        fn open(&mut self) {
            open_picker_of(&mut self.bench, "White");
        }

        /// What OK sends.
        #[track_caller]
        fn ok(&mut self) -> Vec<Invocation> {
            // The Simple mode's box has no Opacity row: its buttons are higher.
            let up = picker_box(&self.bench).height() - 22.0;
            in_picker(&mut self.bench, OK.0, up);
            assert!(data(&self.bench).picker.is_none(), "OK closes");
            ran(&mut self.bench)
        }
    }

    /// the ink's window where an extension lets the percent be set: the row's number
    /// and source, and what OK sends.
    #[test]
    fn an_own_opacity_in_the_picker() {
        let field = |percent: u8, source: &str| (Some(percent), true, source.to_string());
        let value = |percent: Option<u8>, source: &str| (percent, false, source.to_string());
        let (file, changed) = ("from the file", "changed");
        let set = |percent: u8| invocation(Dye::SET, json!({ "ink": "White", "percent": percent }));
        let kind = |kind: &str| invocation("ink.kind", json!({ "ink": "White", "kind": kind }));

        // The file's 30 %.
        let mut dyed = Dyed::new(Some(77));
        dyed.open();
        assert_eq!(dyed.row(), field(30, file));
        assert_eq!(dyed.ok(), []);
        dyed.open();
        dyed.applied("30");
        assert_eq!(dyed.row(), field(30, file));
        assert_eq!(dyed.ok(), []);
        dyed.open();
        dyed.applied("60");
        assert_eq!(dyed.row(), field(60, changed));
        assert_eq!(dyed.ok(), [set(60)]);
        // One's own 60 % over it.
        dyed.open();
        assert_eq!(dyed.row(), field(60, changed));
        assert_eq!(dyed.ok(), []);
        dyed.open();
        dyed.applied("30");
        assert_eq!(dyed.row(), field(30, file));
        assert_eq!(dyed.ok(), [kind("semi-opaque")]);
        dyed.own(60);
        dyed.open();
        in_picker(&mut dyed.bench, RESET.0, RESET.1);
        assert_eq!(dyed.row(), field(30, file));
        assert_eq!(dyed.ok().first(), Some(&kind("semi-opaque")));
        // Another kind picked: the number typed goes.
        dyed.open();
        dyed.applied("60");
        pick_kind(&mut dyed.bench, "opaque");
        assert_eq!(dyed.row(), value(None, changed));
        pick_kind(&mut dyed.bench, "semi-opaque");
        assert_eq!(dyed.row(), field(30, file));
        for wrong in ["0", "100", ""] {
            dyed.applied(wrong);
            let entry = data(&dyed.bench).picker.expect("open").entry;
            let entry = entry.expect("the field");
            assert_eq!((entry.text.as_str(), entry.invalid), (wrong, true));
            in_picker(&mut dyed.bench, OK.0, OK.1);
            assert!(data(&dyed.bench).picker.is_some(), "{wrong:?}: it stays");
            assert_eq!(ran(&mut dyed.bench), [], "{wrong:?}");
        }
        // The steps, from the number typed; the greater one with Shift.
        dyed.typed("30");
        let (up, down) = (NamedKey::ArrowUp, NamedKey::ArrowDown);
        let (none, shift) = (Modifiers::empty(), Modifiers::SHIFT);
        for (typed, key, with, number) in [
            (None, up, none, 31),
            (None, down, none, 30),
            (None, up, shift, 40),
            (None, down, shift, 30),
            (Some("95"), up, shift, 99),
            (None, up, none, 99),
            (Some("5"), down, shift, 1),
            (None, down, none, 1),
        ] {
            if let Some(typed) = typed {
                dyed.typed(typed);
            }
            assert_eq!(dyed.step(key, with), Some(number), "{typed:?}, {key:?}");
        }
        in_picker(&mut dyed.bench, CANCEL.0, CANCEL.1);

        // No source.
        let mut dyed = Dyed::new(None);
        dyed.open();
        assert_eq!(dyed.row().0, None);
        pick_kind(&mut dyed.bench, "semi-opaque");
        assert_eq!(dyed.row(), field(50, changed));
        assert_eq!(dyed.ok(), [set(50)]);
        let mode = |mode: &str| json!({ "mode": mode });
        for (percent, reads) in [(40, ShownKind::Normal), (60, ShownKind::Opaque)] {
            dyed.own(percent);
            run(&mut dyed.bench, "app.overlay", mode("simple"));
            dyed.open();
            let shown = data(&dyed.bench).picker.expect("open");
            assert_eq!((shown.kind, shown.opacity), (reads, None), "{percent}");
            assert!(!dyed.offers(), "{percent}, Simple");
            assert_eq!(dyed.ok(), [], "{percent}");
            run(&mut dyed.bench, "app.overlay", mode("simulation"));
            let view = dyed.bench.shell.session().view(dyed.bench.window);
            assert_eq!(view.expect("a view").inks().opacity("White"), percent);
        }
        // One's own 60 %, the extension stopped.
        dyed.stop();
        dyed.open();
        assert_eq!(dyed.row(), value(Some(60), changed));
        assert_eq!(dyed.ok(), []);
        dyed.open();
        in_picker(&mut dyed.bench, RESET.0, RESET.1);
        let shown = data(&dyed.bench).picker.expect("open");
        assert_eq!((shown.kind, dyed.offers()), (ShownKind::Normal, false));
        assert_eq!(dyed.ok().first(), Some(&kind("normal")));

        // a method that brings a percent goes over one's own 60 % and over a number
        // typed before it; one that brings a kind or nothing leaves one's own percent.
        #[derive(Debug)]
        enum Step {
            Method(&'static str),
            Semi,
            Typed(&'static str),
        }
        use Step::{Method, Semi, Typed};
        let method = |id: &str| invocation("ink.method", json!({ "ink": "White", "method": id }));
        let semi = || kind("semi-opaque");
        let by_method = "by the method";
        for (inputs, row, sent) in [
            (
                vec![Method("Screen Printing")],
                field(30, by_method),
                vec![method("screen"), semi()],
            ),
            (
                vec![Typed("70"), Method("Screen Printing")],
                field(30, by_method),
                vec![method("screen"), semi()],
            ),
            (
                vec![Method("Screen Printing"), Semi],
                field(30, by_method),
                vec![method("screen"), semi()],
            ),
            (
                vec![Method("Screen Printing"), Typed("70")],
                field(70, changed),
                vec![method("screen"), set(70)],
            ),
            (
                vec![Method("Flexo"), Semi],
                field(60, changed),
                vec![method("flexo")],
            ),
            (
                vec![Method("Offset")],
                field(60, changed),
                vec![method("offset")],
            ),
        ] {
            let mut dyed = Dyed::new(None);
            let kept = [
                ("screen", MethodKind::NotSet, Some(30)),
                ("flexo", MethodKind::Opaque, None),
            ];
            keep_methods(&mut dyed.bench, &kept);
            dyed.own(60);
            dyed.open();
            for input in &inputs {
                match input {
                    Method(name) => pick_method(&mut dyed.bench, name),
                    Semi => pick_kind(&mut dyed.bench, "semi-opaque"),
                    Typed(text) => dyed.applied(text),
                }
            }
            assert_eq!(dyed.row(), row, "{inputs:?}");
            assert_eq!(dyed.ok(), sent, "{inputs:?}");
        }
    }

    /// a number typed and applied is tried on the page, and Cancel gives the picture
    /// back; an extension stopped meanwhile takes its field and the number with it, in one round of
    /// the idle program; it is asked once for an open window, one that answers nothing too.
    #[test]
    fn an_own_opacity_tried() {
        let asked = |dyed: &Dyed| std::mem::take(&mut *dyed.asked.lock().unwrap());
        for source in [Some(77), None] {
            let mut dyed = Dyed::new(source);
            // White is painted on the second page.
            run(&mut dyed.bench, PAGE_GO.as_str(), json!({ "page": 2 }));
            ran(&mut dyed.bench);
            let first = dyed.image();
            dyed.open();
            if source.is_none() {
                pick_kind(&mut dyed.bench, "semi-opaque");
            }
            dyed.applied("60");
            let tried = dyed.image();
            assert!(tried != first, "{source:?}: tried");
            in_picker(&mut dyed.bench, CANCEL.0, CANCEL.1);
            assert!(dyed.image() == first, "{source:?}: Cancel");
            assert_eq!(ran(&mut dyed.bench), []);
            assert_eq!(asked(&dyed), ["White"], "{source:?}: asked once");

            dyed.open();
            if source.is_none() {
                pick_kind(&mut dyed.bench, "semi-opaque");
            }
            dyed.applied("60");
            dyed.typed("70");
            assert!(dyed.image() == tried, "{source:?}: not applied");
            dyed.stop();
            dyed.bench.shell.poll();
            assert!(dyed.image() == first, "{source:?}: stopped");
            let percent = source.map(|_| 30);
            let row = dyed.row();
            assert_eq!((row.0, row.1), (percent, false), "{source:?}");
            assert_eq!(dyed.offers(), source.is_some(), "{source:?}");
            pump(&mut dyed.bench);
            named(&mut dyed.bench, NamedKey::Escape);
            assert!(data(&dyed.bench).picker.is_none(), "{source:?}: Escape");
        }
        let mut dyed = Dyed::new(None);
        open_picker_of(&mut dyed.bench, Dye::BARE);
        assert!(!dyed.offers());
        pick_kind(&mut dyed.bench, "opaque");
        pump(&mut dyed.bench);
        assert_eq!(asked(&dyed), [Dye::BARE], "nothing is an answer");
    }

    /// Tab goes the fields, Kind, the percent's field while it is there, the method.
    /// The picture `inks_16_own_opacity`: the row's parts beside each other.
    #[test]
    fn an_own_opacity_by_tab() {
        let mut dyed = Dyed::new(Some(77));
        dyed.open();
        let first = dyed.bench.harness.focused_widget_id();
        for _ in 0..4 {
            named(&mut dyed.bench, NamedKey::Tab);
        }
        let focused = dyed.bench.harness.focused_widget_id();
        assert_eq!(focused, Some(dyed.percent_area()), "after Kind");
        named(&mut dyed.bench, NamedKey::Tab);
        let method = methods(&dyed.bench).0;
        named(&mut dyed.bench, NamedKey::ArrowDown);
        assert_ne!(methods(&dyed.bench).0, method, "then the method");
        named(&mut dyed.bench, NamedKey::ArrowUp);
        named(&mut dyed.bench, NamedKey::Tab);
        assert_eq!(dyed.bench.harness.focused_widget_id(), first, "round");
        assert_render_snapshot!(dyed.bench.harness, "inks_16_own_opacity");
        for _ in 0..3 {
            named(&mut dyed.bench, NamedKey::Tab);
        }
        named(&mut dyed.bench, NamedKey::ArrowUp);
        assert_eq!(dyed.row().0, None, "Opaque");
        named(&mut dyed.bench, NamedKey::Tab);
        named(&mut dyed.bench, NamedKey::ArrowDown);
        assert_ne!(methods(&dyed.bench).0, method, "past the field");
    }

    /// the method list: the wheel reaches its last row, which opens the Printing Methods
    /// tab and leaves the picker with what is pending; Escape closes the list, then the picker;
    /// Tab goes round the fields, Kind and the method.
    #[test]
    fn the_method_list() {
        use masonry::core::ScrollDelta;
        use masonry::core::pointer::PointerScrollEvent;
        let (mut bench, _file) = inks_bench(1200, 750);
        let p485 = "PANTONE 485 C";
        let swatch = swatch_of(&bench, p485);
        click(&mut bench, swatch);
        pick_kind(&mut bench, "opaque");
        ran(&mut bench);
        bench.shell.take_requests();
        in_picker(&mut bench, METHOD_BUTTON.0, METHOD_BUTTON.1);
        assert_eq!(methods(&bench).1.len(), 12, "more than the eleven rows");
        assert_render_snapshot!(bench.harness, "inks_14_method_list");
        let over = picker_box(&bench).origin() + method_row(0);
        bench.harness.mouse_move(over);
        bench
            .harness
            .process_pointer_event(Pointer::Scroll(PointerScrollEvent {
                pointer: PRIMARY_MOUSE,
                delta: ScrollDelta::LineDelta(0.0, -1.0),
                state: PointerState {
                    position: PhysicalPosition::new(over.x, over.y),
                    scale_factor: 1.0,
                    ..PointerState::default()
                },
            }));
        pump(&mut bench);
        let (x, y) = method_row(10);
        in_picker(&mut bench, x, y);
        let settings = invocation("app.settings", json!({ "tab": "methods" }));
        assert_eq!(ran(&mut bench), [settings]);
        let asked = bench.shell.session().settings_asked();
        assert_eq!(asked, (1, Some(SettingsTab::Methods)));
        let shown = data(&bench).picker.expect("the picker stays");
        assert!(!shown.method_listing, "the list closed");
        assert_eq!(shown.kind, ShownKind::Opaque, "what is pending stays");

        in_picker(&mut bench, METHOD_BUTTON.0, METHOD_BUTTON.1);
        named(&mut bench, NamedKey::Escape);
        let shown = data(&bench).picker.expect("the picker stays");
        assert!(!shown.method_listing, "Escape closes the list");
        named(&mut bench, NamedKey::Escape);
        assert!(data(&bench).picker.is_none(), "then the picker");
        assert_eq!(ran(&mut bench), vec![]);

        click(&mut bench, swatch);
        let kind = |bench: &Bench| data(bench).picker.expect("open").kind;
        let first = bench.harness.focused_widget_id();
        for _ in 0..3 {
            named(&mut bench, NamedKey::Tab);
        }
        named(&mut bench, NamedKey::ArrowDown);
        assert_eq!(kind(&bench), ShownKind::Opaque, "after the fields, Kind");
        named(&mut bench, NamedKey::Tab);
        named(&mut bench, NamedKey::ArrowDown);
        assert_eq!(methods(&bench).0, "Offset", "then the method");
        named(&mut bench, NamedKey::Tab);
        assert_eq!(bench.harness.focused_widget_id(), first, "round");
    }

    /// a picker left open with nothing picked shows what is run elsewhere, and OK on a
    /// color runs the color's command alone.
    #[test]
    fn the_open_picker_follows() {
        let (mut bench, _file) = inks_bench(1200, 750);
        let p485 = "PANTONE 485 C";
        let swatch = swatch_of(&bench, p485);
        click(&mut bench, swatch);
        let picker = |bench: &Bench| data(bench).picker.expect("the picker is open");
        run(
            &mut bench,
            "ink.kind",
            json!({ "ink": p485, "kind": "opaque" }),
        );
        assert_eq!(picker(&bench).kind, ShownKind::Opaque);
        assert_eq!(sources(&bench)[0], "changed");
        run(
            &mut bench,
            "ink.order.move",
            json!({ "ink": p485, "to": 1 }),
        );
        assert_eq!(picker(&bench).place, 1);
        assert_eq!(sources(&bench)[1], "changed");
        run(
            &mut bench,
            "ink.method",
            json!({ "ink": p485, "method": "screen" }),
        );
        assert_eq!(methods(&bench).0, "Screen Printing");
        assert_eq!(sources(&bench)[2], "changed");
        ran(&mut bench);
        type_text(&mut bench, "12");
        named(&mut bench, NamedKey::Enter);
        let after: Vec<_> = ran(&mut bench).into_iter().map(|run| run.id).collect();
        assert_eq!(after, ["ink.color.rgb"], "the color's command alone");

        // A method at Not Set pending, then its kind and one more method from elsewhere.
        let (mut bench, ..) = dyed_bench(Arc::new(Stub));
        let file = File::new("inks", &ifpdf_view_document::testing::inks_pdf());
        open(&mut bench, &file);
        let swatch = swatch_of(&bench, p485);
        click(&mut bench, swatch);
        pick_method(&mut bench, "Offset");
        assert_eq!(picker(&bench).kind, ShownKind::Normal);
        let opaque = json!({ "method": "offset", "kind": "opaque" });
        run(&mut bench, "app.method.kind", opaque);
        let add = json!({ "name": "Stamp", "entered": true });
        run(&mut bench, "app.method.add", add);
        assert_eq!(picker(&bench).kind, ShownKind::Opaque);
        assert_eq!(sources(&bench)[0], "by the method");
        let rows = methods(&bench).1;
        assert!(rows.iter().any(|row| row == "Stamp"), "{rows:?}");

        // The method picked is removed: the ink's own is pending again.
        in_picker(&mut bench, CANCEL.0, CANCEL.1);
        click(&mut bench, swatch);
        let own = methods(&bench).0;
        pick_method(&mut bench, "Thermal Transfer");
        named(&mut bench, NamedKey::ArrowDown);
        assert_eq!(methods(&bench).0, "Stamp", "past the rows shown");
        run(
            &mut bench,
            "app.method.remove",
            json!({ "method": "Stamp" }),
        );
        assert_eq!(methods(&bench).0, own);
        ran(&mut bench);
        in_picker(&mut bench, OK.0, OK.1);
        assert_eq!(ran(&mut bench), vec![]);
    }

    /// A bench at Fit (156 %: 626 / 400 of 72 ppi rounded down, 112) with the frame tests' three
    /// pages, `three.pdf` in a folder named by `folder`: tests run side by side, and one's file
    /// must not be another's.
    fn zoom_bench(folder: &str) -> (Bench, File) {
        let file = File::in_folder(folder, "three", &three_pages());
        let mut bench = bench(Arc::new(Stub), 1200, 750);
        open(&mut bench, &file);
        assert_eq!(field_text(&bench), "156 %");
        ran(&mut bench);
        (bench, file)
    }

    /// The zoom field's shown text.
    fn field_text(bench: &Bench) -> String {
        area_text(bench, bench.harness.get_widget(ZOOM).inner().area())
    }

    /// A field's shown text, by its text area.
    fn area_text(bench: &Bench, area: WidgetId) -> String {
        let area = bench.harness.get_widget_with_id(area);
        let area = area
            .downcast::<masonry::widgets::TextArea<true>>()
            .expect("the field's text area");
        area.inner().text().into_iter().collect()
    }

    /// The zoom field's open list, if any.
    fn zoom_list(bench: &Bench) -> Option<WidgetId> {
        let list = bench.harness.get_widget(ZOOM).inner().list()?;
        bench
            .harness
            .try_get_widget_with_id(list)
            .map(|list| list.id())
    }

    /// A press and release at a point of the window, then the driver's round.
    fn click_at(bench: &mut Bench, at: (f64, f64)) {
        bench.harness.mouse_move(at);
        bench
            .harness
            .mouse_button_press(Some(PointerButton::Primary));
        bench
            .harness
            .mouse_button_release(Some(PointerButton::Primary));
        pump(bench);
    }

    /// Text typed into the focused widget, then the driver's round.
    fn type_text(bench: &mut Bench, text: &str) {
        bench.harness.keyboard_type_chars(text);
        pump(bench);
    }

    /// the zoom field's box is 80 × 24 in the toolbar, its chevron the 20 at its right, its list's
    /// "200 %" row 181 below the box's middle. The places are the widget's own, so a button more in
    /// the toolbar moves them with it.
    fn field_box(bench: &Bench) -> Rect {
        rect(bench, bench.harness.get_widget(ZOOM).id())
    }

    fn into_field(bench: &Bench) -> (f64, f64) {
        let field = field_box(bench);
        (field.x0 + 28.0, field.center().y)
    }

    fn chevron(bench: &Bench) -> (f64, f64) {
        let field = field_box(bench);
        (field.x1 - 10.0, field.center().y)
    }

    fn row_200(bench: &Bench) -> (f64, f64) {
        let field = field_box(bench);
        (field.x0 + 48.0, field.center().y + 181.0)
    }

    /// [`click_at`] a place of the frame as it stands.
    fn click_on(bench: &mut Bench, place: fn(&Bench) -> (f64, f64)) {
        let at = place(bench);
        click_at(bench, at);
    }

    /// The document under the toolbar.
    const DOCUMENT: (f64, f64) = (600.0, 400.0);

    fn zoom_set(percent: f64) -> Invocation {
        invocation(ZOOM_SET.as_str(), json!({ "percent": percent }))
    }


    #[test]
    fn the_zoom_field() {
        // 1: the list, and a pick from it.
        let (mut bench, _file) = zoom_bench("zoom-field");
        click_on(&mut bench, chevron);
        assert!(zoom_list(&bench).is_some(), "the chevron opens the list");
        assert_render_snapshot!(bench.harness, "zoom_1_list");
        click_on(&mut bench, row_200);
        assert_eq!(ran(&mut bench), [zoom_set(200.0)]);
        assert_eq!(zoom_list(&bench), None, "the pick closes the list");
        assert_eq!(field_text(&bench), "200 %");

        // 2: a typed value applies on Enter.
        let (mut bench, _file) = zoom_bench("zoom-field");
        click_on(&mut bench, into_field);
        type_text(&mut bench, "150");
        assert_eq!(field_text(&bench), "150");
        assert_render_snapshot!(bench.harness, "zoom_2_typed");
        named(&mut bench, NamedKey::Enter);
        assert_eq!(ran(&mut bench), [zoom_set(150.0)]);
        assert_eq!(field_text(&bench), "150 %");
        assert_eq!(bench.state.field.get(), None, "Enter gives the focus up");

        // 3: the zoom text does not change; the field's own restore shows it.
        let (mut bench, _file) = zoom_bench("zoom-field");
        click_on(&mut bench, into_field);
        type_text(&mut bench, "156");
        named(&mut bench, NamedKey::Enter);
        assert_eq!(ran(&mut bench), [zoom_set(156.0)]);
        assert_eq!(field_text(&bench), "156 %");

        // 4: refused text, Escape and the chevron run nothing and show the zoom again; leaving runs
        // the typed zoom.
        let (mut bench, _file) = zoom_bench("zoom-field");
        let stopped = bench
            .shell
            .texts()
            .get(&Language::ENGLISH, &TextKey::message("status-stopped"), &[])
            .expect("the text exists");
        click_on(&mut bench, into_field);
        type_text(&mut bench, "abc");
        named(&mut bench, NamedKey::Enter);
        assert_eq!(ran(&mut bench), []);
        assert_eq!(field_text(&bench), "156 %");
        click_on(&mut bench, into_field);
        type_text(&mut bench, "300");
        named(&mut bench, NamedKey::Escape);
        assert_eq!(ran(&mut bench), []);
        assert_eq!(field_text(&bench), "156 %");
        assert!(
            !data(&bench).status.contains(&stopped),
            "Escape stayed the field's"
        );
        click_on(&mut bench, into_field);
        type_text(&mut bench, "300");
        click_on(&mut bench, chevron);
        assert_eq!(ran(&mut bench), [], "the chevron drops the edit");
        assert!(zoom_list(&bench).is_some(), "the chevron opens the list");
        assert_eq!(field_text(&bench), "156 %");
        key(&mut bench, Code::Escape);
        click_on(&mut bench, into_field);
        type_text(&mut bench, "300");
        click_at(&mut bench, DOCUMENT);
        assert_eq!(ran(&mut bench), [zoom_set(300.0)]);
        assert_eq!(field_text(&bench), "300 %");

        // 7: a rebuild of the buttons keeps the field's edit and focus.
        let (mut bench, _file) = zoom_bench("zoom-field");
        click_on(&mut bench, into_field);
        type_text(&mut bench, "15");
        let before = bound(&bench, Part::Toolbar, MIRROR.as_str(), json!({}));
        run(&mut bench, MIRROR.as_str(), json!({}));
        ran(&mut bench);
        let after = bound(&bench, Part::Toolbar, MIRROR.as_str(), json!({}));
        assert_ne!(before, after, "the buttons are rebuilt");
        assert_eq!(bench.state.field.get(), Some(bench.state.zoom));
        let area = bench.harness.get_widget(ZOOM).inner().area();
        assert_eq!(bench.harness.focused_widget_id(), Some(area));
        assert_eq!(field_text(&bench), "15");
        named(&mut bench, NamedKey::Enter);
        assert_eq!(ran(&mut bench), [zoom_set(15.0)]);
    }

    /// the page field between the arrows, each case from page 1 of three on a
    /// new bench; the widget's own keys are [`the_zoom_field`]'s.
    #[test]
    fn the_page_field() {
        let text = |bench: &Bench| area_text(bench, bench.harness.get_widget(PAGE).inner().area());
        let into = |bench: &Bench| {
            let field = rect(bench, bench.harness.get_widget(PAGE).id());
            (field.x0 + 8.0, field.center().y)
        };
        let button = |bench: &Bench, id: &str| bound(bench, Part::Toolbar, id, json!({}));
        let go = |page: usize| invocation(PAGE_GO.as_str(), json!({ "page": page }));
        // How far the middle of the drawn text, of `chars` characters, is from the field's: by the
        // places of the carets before and after it.
        let off_middle = |bench: &mut Bench, chars: usize| {
            bench.harness.redraw();
            let field = rect(bench, bench.harness.get_widget(PAGE).id());
            let area = NodeId::from(bench.harness.get_widget(PAGE).inner().area());
            let node = (bench.harness.access_tree().state())
                .node_by_tree_local_id(area, TreeId::ROOT)
                .expect("the text area's node");
            let caret = |at| {
                let at = node.text_position_from_global_usv_index(at);
                at.expect("a place").to_degenerate_range().bounding_boxes()[0].x0
            };
            ((caret(0) + caret(chars)) / 2.0 - field.center().x).abs()
        };
        // A bench with `typed` in the field, not yet applied.
        let typed = |typed: &str| {
            let (mut bench, file) = zoom_bench("page-field");
            let at = into(&bench);
            click_at(&mut bench, at);
            type_text(&mut bench, typed);
            assert_eq!(text(&bench), typed);
            (bench, file)
        };

        // 1: the places from left to right; Next Page turns the number and stays the same widget.
        let (mut bench, _file) = zoom_bench("page-field");
        let next = button(&bench, PAGE_NEXT.as_str());
        let row = [
            button(&bench, PAGE_PREVIOUS.as_str()),
            bench.harness.get_widget(PAGE).id(),
            label_id(&bench, TOOLBAR_ROW, "of 3"),
            next,
        ]
        .map(|id| rect(&bench, id));
        assert!(row.is_sorted_by(|a, b| a.x1 <= b.x0), "{row:?}");
        assert_eq!(text(&bench), "1");
        click(&mut bench, next);
        assert_eq!(text(&bench), "2");
        let after = button(&bench, PAGE_NEXT.as_str());
        assert_eq!(after, next, "a page turn makes no button anew");
        // The field's width follows the page count.
        let width = |bench: &Bench| rect(bench, bench.harness.get_widget(PAGE).id()).width();
        let narrow = width(&bench);
        let mut shown = data(&bench);
        shown.page.pages = 100;
        refresh(
            &mut bench.harness,
            bench.shell.texts(),
            &shown,
            &mut bench.state,
        );
        assert!(
            width(&bench) > narrow,
            "three digits take more than {narrow}"
        );
        // The number stands in the middle of a field of five digits, shown and typed. No
        // round of the driver here: it would bring back the three pages of the document.
        (shown.page.page, shown.page.pages) = (1, 11599);
        refresh(
            &mut bench.harness,
            bench.shell.texts(),
            &shown,
            &mut bench.state,
        );
        let wide = width(&bench);
        assert_eq!(text(&bench), "1");
        let off = off_middle(&mut bench, 1);
        assert!(off <= 1.0, "\"1\" is {off} off the middle");
        let at = into(&bench);
        bench.harness.mouse_move(at);
        (bench.harness).mouse_button_press(Some(PointerButton::Primary));
        (bench.harness).mouse_button_release(Some(PointerButton::Primary));
        bench.harness.keyboard_type_chars("115");
        assert_eq!((text(&bench).as_str(), width(&bench)), ("115", wide));
        let off = off_middle(&mut bench, 3);
        assert!(off <= 1.0, "\"115\" is {off} off the middle");

        // 2: Enter goes to the typed page, and so does leaving the field.
        let (mut bench, _file) = typed("3");
        named(&mut bench, NamedKey::Enter);
        assert_eq!(ran(&mut bench), [go(3)]);
        assert_eq!(text(&bench), "3");
        let (mut bench, _file) = typed("3");
        click_at(&mut bench, DOCUMENT);
        assert_eq!(ran(&mut bench), [go(3)]);

        // 3: what is no page of the document runs nothing, and the number shown is back.
        for wrong in ["0", "4", "abc"] {
            let (mut bench, _file) = typed(wrong);
            named(&mut bench, NamedKey::Enter);
            assert_eq!(ran(&mut bench), [], "{wrong}");
            assert_eq!(text(&bench), "1", "{wrong}");
        }

        // 4: the buttons made anew keep the edit and the focus.
        let (mut bench, _file) = typed("2");
        run(&mut bench, MIRROR.as_str(), json!({}));
        ran(&mut bench);
        assert_eq!(text(&bench), "2");
        assert_eq!(bench.state.field.get(), Some(bench.state.page));
        named(&mut bench, NamedKey::Enter);
        assert_eq!(ran(&mut bench), [go(2)]);

        // 5: a chord taken from the field goes to the typed page first.
        let (mut bench, _file) = typed("3");
        chord(&mut bench, Code::Digit0, "0", primary());
        let fit = Invocation::bare(ZOOM_FIT.as_str());
        assert_eq!(ran(&mut bench), [go(3), fit]);

        // 6: a pressed button acts at its release though another command changes the toolbar in
        // between. `apply` after each, as the application: `pump` refreshes before it takes the
        // actions, so the click would be lost with the button held or not.
        let (mut bench, _file) = zoom_bench("page-field");
        let mirror = button(&bench, MIRROR.as_str());
        let next = rect(&bench, button(&bench, PAGE_NEXT.as_str())).center();
        bench.harness.mouse_move(next);
        (bench.harness).mouse_button_press(Some(PointerButton::Primary));
        apply(&mut bench);
        run(&mut bench, MIRROR.as_str(), json!({}));
        (bench.harness).mouse_button_release(Some(PointerButton::Primary));
        apply(&mut bench);
        let ids: Vec<String> = ran(&mut bench).into_iter().map(|run| run.id).collect();
        assert_eq!(ids, [MIRROR.as_str(), PAGE_NEXT.as_str()]);
        let after = button(&bench, MIRROR.as_str());
        assert_ne!(after, mirror, "the toolbar catches up after the release");

        // 7: another document drops the edit, though it too shows page 1.
        let (mut bench, _file) = typed("3");
        let other = File::new("page-field-other", &three_pages());
        open(&mut bench, &other);
        ran(&mut bench);
        assert_eq!(text(&bench), "1");
        click_at(&mut bench, DOCUMENT);
        assert_eq!(ran(&mut bench), []);

        // 8: a document of one page opened while the field is edited: no field and no count. The
        // same file with two pages out of its tree, the length and so the offsets kept.
        let (mut bench, _file) = typed("3");
        let three = String::from_utf8(three_pages()).expect("the test's file is ASCII");
        let kids = "/Kids [3 0 R 4 0 R 5 0 R] /Count 3";
        assert!(three.contains(kids));
        let one = three.replace(
            kids,
            &format!("{:1$}", "/Kids [3 0 R] /Count 1", kids.len()),
        );
        open(&mut bench, &File::new("page-field-one", one.as_bytes()));
        assert!(data(&bench).status.starts_with("Page 1 of 1"));
        let field =
            |entry: &ToolbarEntry| matches!(entry, ToolbarEntry::Page | ToolbarEntry::Count(_));
        assert!(!data(&bench).toolbar.iter().any(|(_, entry)| field(entry)));
        assert!(bench.harness.get_widget(PAGE).ctx().is_stashed());
        assert_eq!(bench.state.field.get(), None);
    }

    /// the open list's keys and its closing.
    #[test]
    fn the_zoom_list() {
        let (mut bench, _file) = zoom_bench("zoom-list");
        click_on(&mut bench, chevron);
        key(&mut bench, Code::ArrowDown);
        key(&mut bench, Code::ArrowDown);
        key(&mut bench, Code::Enter);
        assert_eq!(ran(&mut bench), [Invocation::bare(ZOOM_PIXELS.as_str())]);

        let (mut bench, _file) = zoom_bench("zoom-list");
        let stopped = bench
            .shell
            .texts()
            .get(&Language::ENGLISH, &TextKey::message("status-stopped"), &[])
            .expect("the text exists");
        click_on(&mut bench, chevron);
        key(&mut bench, Code::PageDown);
        key(&mut bench, Code::Escape);
        assert_eq!(ran(&mut bench), []);
        let status = data(&bench).status;
        assert!(status.starts_with("Page 1 of 3"), "status: {status}");
        assert!(!status.contains(&stopped), "status: {status}");
        assert_eq!(zoom_list(&bench), None);

        let (mut bench, _file) = zoom_bench("zoom-list");
        click_on(&mut bench, chevron);
        run(&mut bench, ZOOM_IN.as_str(), json!({}));
        assert_eq!(zoom_list(&bench), None, "a zoom change closes the list");

        // A pick by the keys gives the focus up, as a pick by the pointer does.
        let (mut bench, _file) = zoom_bench("zoom-list");
        click_on(&mut bench, chevron);
        key(&mut bench, Code::ArrowDown);
        key(&mut bench, Code::Enter);
        assert_eq!(ran(&mut bench), [Invocation::bare(ZOOM_NATURAL.as_str())]);
        assert_eq!(bench.state.field.get(), None);
        let field = bench.harness.get_widget(ZOOM).id();
        assert_ne!(
            bench.harness.focused_widget_id(),
            Some(field),
            "the field gave the focus up"
        );

        // Hiding the toolbar stashes the field: its list closes. At Natural Size, so the zoom
        // the field shows stays (at Fit the taller area would change it, which closes the list
        // too).
        let (mut bench, _file) = zoom_bench("zoom-list");
        run(&mut bench, ZOOM_NATURAL.as_str(), json!({}));
        click_on(&mut bench, chevron);
        assert!(zoom_list(&bench).is_some());
        let zoom = data(&bench).zoom;
        run(&mut bench, "window.toolbar", json!({}));
        assert_eq!(data(&bench).zoom, zoom, "the zoom the field shows stays");
        assert_eq!(
            zoom_list(&bench),
            None,
            "hiding the toolbar closes the list"
        );

        let (mut bench, _file) = zoom_bench("zoom-list");
        click_on(&mut bench, chevron);
        assert!(zoom_list(&bench).is_some());
        bench
            .harness
            .process_text_event(TextEvent::WindowFocusChange(false));
        pump(&mut bench);
        assert_eq!(
            zoom_list(&bench),
            None,
            "the window losing the focus closes it"
        );
    }

    /// Primary as [`crate::keys::of`] reads it: Meta on macOS, Ctrl elsewhere.
    fn primary() -> Modifiers {
        if cfg!(target_os = "macos") {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        }
    }

    /// Down and Up of a character key with modifiers and its physical code, as winit gives
    /// them, by the application's road ([`Bench::key_event`]).
    fn chord(bench: &mut Bench, code: Code, character: &str, modifiers: Modifiers) {
        for state in [KeyState::Down, KeyState::Up] {
            let event = KeyboardEvent {
                state,
                code,
                key: Logical::Character(character.into()),
                modifiers,
                ..KeyboardEvent::default()
            };
            bench.key_event(event);
        }
    }

    /// a screen reader's press of an icon button runs what the pointer's does; one that
    /// is not enabled declares no press and runs nothing.
    #[test]
    fn a_screen_reader_presses_an_icon_button() {
        use masonry::accesskit::Action;

        let (mut bench, _file) = zoom_bench("icon-click");
        let out = bound(&bench, Part::Toolbar, ZOOM_OUT.as_str(), json!({}));
        click(&mut bench, out);
        let by_pointer = ran(&mut bench);
        assert_eq!(by_pointer.len(), 1, "{by_pointer:?}");
        testing::acme::ask(&mut bench.harness, out, Action::Click);
        pump(&mut bench);
        assert_eq!(ran(&mut bench), by_pointer);

        for enabled in [true, false] {
            let eye = Content::Eye {
                label: plain("Cyan"),
                on: true,
                run: invocation("test.count", json!({})),
                enabled,
            };
            let mut bound = Vec::new();
            let eye = crate::content::build(bench.shell.texts(), &eye, false, &mut bound);
            let id = bound[0].0;
            let root = masonry::core::NewWidget::new(masonry::widgets::Align::left(eye));
            let theme = masonry::theme::default_property_set();
            let mut harness = TestHarness::create_with_size(theme, root, (100, 100));
            assert_eq!(testing::acme::told(&mut harness, id).1[2], enabled);
            testing::acme::ask(&mut harness, id, Action::Click);
            assert_eq!(harness.pop_action_erased().is_some(), enabled);
        }
    }

    /// a text longer than the zoom field stays one line, where it could break too. The
    /// text area is as high as the field's inside whatever it holds: its lines tell.
    #[test]
    fn a_long_text_in_the_zoom_field_is_one_line() {
        let (mut bench, _file) = zoom_bench("zoom-long");
        click_on(&mut bench, into_field);
        let digits = ["1234567890"; 6].join(" ");
        type_text(&mut bench, &digits);
        assert_eq!(field_text(&bench), digits);
        let area = bench.harness.get_widget(ZOOM).inner().area();
        let area = bench.harness.get_widget_with_id(area);
        assert_eq!(area.ctx().last_baseline(), area.ctx().first_baseline());
    }

    /// a choice holds the longest of its values, whichever is chosen, and is never
    /// wider than its place: under its label in a list inside a list, and as a setting's control.
    #[test]
    fn a_choice_is_as_wide_as_its_longest_value() {
        use ifpdf_view_commands::PickOption;
        use masonry::layout::AsUnit;
        use masonry::widgets::SizedBox;

        use crate::widgets::elided::Elided;

        const PLACE: WidgetTag<SizedBox> = WidgetTag::named("the place");
        let texts = bench(Arc::new(Stub), 720, 400);
        let texts = texts.shell.texts();
        let long = "Coated board, water-based inks, 150 l/in, the second press";
        let option = |name: &str| PickOption {
            name: plain(name),
            note: plain(""),
            enabled: true,
            run: invocation("test.count", json!({ "name": name })),
        };
        let pick = |chosen: usize| Content::Pick {
            label: plain("Curve"),
            options: vec![option(long), option("None")],
            chosen,
        };
        let inside = |content: Content| Content::List(vec![Content::List(vec![content])]);
        let setting = |chosen: usize| {
            Content::List(vec![Content::Setting {
                label: plain("Curve"),
                control: Box::new(pick(chosen)),
                note: None,
            }])
        };
        // The field's box, the width its words have and the place's right edge.
        let laid = |content: &Content, wide: f64| {
            let mut bound = Vec::new();
            let built = crate::content::build(texts, content, false, &mut bound);
            let place = masonry::core::NewWidget::new(SizedBox::new(built).width(wide.px()))
                .with_tag(PLACE);
            let root = masonry::core::NewWidget::new(masonry::widgets::Align::left(place));
            let theme = masonry::theme::default_property_set();
            let harness = TestHarness::create_with_size(theme, root, (1200, 200));
            let (field, _) = (bound.iter())
                .find(|(_, bound)| *bound == Bound::Pick)
                .expect("the choice");
            let field = harness.get_widget_with_id(*field);
            let right = |widget: &masonry::core::WidgetRef<'_, dyn Widget>| {
                let own = widget.ctx().border_box();
                widget.ctx().window_transform().transform_rect_bbox(own).x1
            };
            let children = field.children();
            let words = (children.iter())
                .find_map(|child| child.downcast::<Elided>())
                .expect("its words");
            let room = words.ctx().border_box().width();
            let chevron = right(children.last().expect("its chevron"));
            let place = harness.get_widget(PLACE).ctx().border_box().x1;
            (chevron, room, place)
        };
        let longest = {
            let label = Content::Label(plain(long));
            let mut bound = Vec::new();
            let built = crate::content::build(texts, &label, false, &mut bound);
            let id = built.id();
            let root = masonry::core::NewWidget::new(masonry::widgets::Align::left(built));
            let theme = masonry::theme::default_property_set();
            let harness = TestHarness::create_with_size(theme, root, (1200, 200));
            harness.get_widget_with_id(id).ctx().border_box().width()
        };
        assert!(longest > 144.0, "{longest}: longer than the least choice");
        // A setting's names' column takes its part of the narrow place.
        for (content, name, narrow) in [
            (inside(pick(1)), "a pick", 380.0),
            (setting(1), "a setting", 440.0),
        ] {
            let (chevron, room, place) = laid(&content, 1000.0);
            assert!(room >= longest, "{name}: {room} for {longest}");
            assert!(chevron <= place, "{name}: {chevron} in {place}");
            let (chevron, room, place) = laid(&content, narrow);
            assert!(room < longest, "{name}: the place is narrower");
            assert!(chevron <= place, "{name}: {chevron} in {place}");
        }
    }


    struct Numbered {
        harness: TestHarness<masonry::widgets::Align>,
        amount: WidgetId,
        place: Rect,
    }

    impl Numbered {
        fn new(
            built: masonry::core::NewWidget<dyn Widget>,
            bound: &[(WidgetId, Bound)],
            wide: f64,
        ) -> Numbered {
            use masonry::layout::AsUnit;
            use masonry::widgets::{Align, SizedBox};

            let place = masonry::core::NewWidget::new(SizedBox::new(built).width(wide.px()));
            let id = place.id();
            let root = masonry::core::NewWidget::new(Align::left(place));
            let theme = masonry::theme::default_property_set();
            let harness = TestHarness::create_with_size(theme, root, (1200, 200));
            let place = Self::at(&harness, id);
            let amount = (bound.iter())
                .find(|(_, bound)| matches!(bound, Bound::Amount { .. } | Bound::Count { .. }));
            Numbered {
                harness,
                amount: amount.expect("the field").0,
                place,
            }
        }

        fn at(harness: &TestHarness<masonry::widgets::Align>, id: WidgetId) -> Rect {
            let widget = harness.get_widget_with_id(id);
            let own = widget.ctx().border_box();
            widget.ctx().window_transform().transform_rect_bbox(own)
        }

        /// The boxes of its label, if any, its field and its unit.
        fn parts(&self) -> Vec<Rect> {
            let children = self.harness.get_widget_with_id(self.amount).children();
            let ids = children.iter().map(|child| child.id());
            ids.map(|id| Self::at(&self.harness, id)).collect()
        }

        fn area(&self) -> WidgetId {
            let amount = self.harness.get_widget_with_id(self.amount);
            amount.downcast::<Amount>().unwrap().inner().area()
        }

        /// The width inside the field, where its text stands.
        fn inside(&self) -> f64 {
            Self::at(&self.harness, self.area()).width()
        }

        /// Whether all of it is in the place, nothing over another.
        fn holds(&self) -> bool {
            let parts = self.parts();
            parts.first().is_some_and(|first| first.x0 >= self.place.x0)
                && parts.last().is_some_and(|last| last.x1 <= self.place.x1)
                && parts.windows(2).all(|two| two[0].x1 <= two[1].x0)
        }

        fn typed(&mut self, text: &str) {
            let area = self.area();
            assert!(self.harness.render_root().focus_text(area));
            self.harness.keyboard_type_chars(text);
        }
    }

    /// The widths of texts as the toolkit's normal style has them.
    fn widths<const N: usize>(bench: &mut Bench, texts: [&str; N]) -> [f64; N] {
        let id = bench.harness.get_widget(STATUS_LINE).id();
        (bench.harness).edit_widget_with_id(id, |mut widget| {
            texts.map(|text| crate::widgets::elided::widest(&mut widget.ctx, [text]))
        })
    }

    const LONG_NUMBER: f64 = 112_888.9;
    const LONGER_SIDE: &str = "Longer side of the sheet";

    fn amount_of(value: f64) -> Content {
        Content::Amount {
            label: plain(LONGER_SIDE),
            value,
            decimals: 1,
            unit: plain("mm"),
            tip: None,
            run: invocation("test.count", json!({})),
            key: "long".to_string(),
            enabled: true,
            length: None,
            range: None,
            check: None,
        }
    }

    /// a field holds its number in a place that has the room, with what stands beside
    /// it cut there; a long number takes no more than its place and widens no list it stands in.
    #[test]
    fn a_field_is_as_wide_as_its_number() {
        let mut bench = bench(Arc::new(Stub), 720, 400);
        let shown = LONG_NUMBER.to_string();
        let [number, mm, dots, label] = widths(&mut bench, [&shown, "mm", "…", LONGER_SIDE]);
        let texts = bench.shell.texts();
        let count = |value: f64| Content::Count {
            label: plain("Boards"),
            value: value.to_string(),
            unit: plain("mm"),
            run: invocation("test.count", json!({})),
            key: "long".to_string(),
        };
        // The gaps and what stands beside the field: what the line asks for at least, its least and
        // whole.
        let amount = [14.0 + dots + mm, 14.0 + dots + mm, 14.0 + label + mm];
        let row = [6.0 + mm, 6.0 + dots, 6.0 + mm];
        for (name, [asked, least, whole], cut) in [("an amount", amount, 0), ("a count", row, 1)] {
            let content = |value: f64| match cut {
                0 => amount_of(value),
                _ => count(value),
            };
            let field = (number + 14.0).ceil();
            let [asked, least, whole] = [44.0 + asked, field + least, field + whole];
            assert!(asked < least && least < whole, "{name}");
            let places = [
                ("wide", whole + 100.0),
                ("narrow", (least + whole) / 2.0),
                ("tight", (asked + least) / 2.0),
            ];
            for (place, wide) in places {
                let laid = |value: f64| {
                    let content = Content::List(vec![Content::List(vec![content(value)])]);
                    let mut bound = Vec::new();
                    let built = crate::content::build(texts, &content, false, &mut bound);
                    Numbered::new(built, &bound, wide)
                };
                let (long, parts) = (laid(LONG_NUMBER), laid(LONG_NUMBER).parts());
                assert!(
                    long.holds(),
                    "{name}, {place}: {parts:?} in {:?}",
                    long.place
                );
                let inside = long.inside();
                let fits = place != "tight";
                assert_eq!(inside >= number, fits, "{name}, {place}: {inside}");
                if place == "narrow" {
                    let whole = [label, mm][cut];
                    let beside = parts[[0, 1][cut]].width();
                    assert!(beside < whole, "{name}: {beside} of {whole}");
                }
                let short = laid(2.0).parts();
                let field = short[short.len() - 2].width();
                assert_eq!(field, 44.0, "{name}, {place}");
            }
        }
    }

    /// a field that takes negative numbers holds the longest of its range, whatever it shows;
    /// one that takes none is as wide as with no range.
    #[test]
    fn a_field_holds_the_longest_number_of_its_range() {
        let mut bench = bench(Arc::new(Stub), 720, 400);
        let longest = widths(&mut bench, ["−180", "−180.0", "−180.00"]);
        let texts = bench.shell.texts();
        let laid = |within: Option<[f64; 2]>, places: u8| {
            let mut content = amount_of(2.0);
            if let Content::Amount {
                range, decimals, ..
            } = &mut content
            {
                (*range, *decimals) = (within, places);
            }
            let mut bound = Vec::new();
            let built = crate::content::build(texts, &content, false, &mut bound);
            Numbered::new(built, &bound, 400.0)
        };
        for (places, longest) in (0..).zip(longest) {
            let inside = laid(Some([-180.0, 180.0]), places).inside();
            assert!(inside >= longest, "{inside} for {longest}");
            let none = laid(None, places).parts();
            assert_eq!(laid(Some([0.0, 180.0]), places).parts(), none);
        }
        // A range with no end in practice leaves its label its place.
        let endless = laid(Some([f64::MIN, f64::MAX]), 0);
        assert!(endless.holds(), "{:?}", endless.parts());
    }

    /// a field grows under a long number typed into it, in the line it has: neither its
    /// unit leaves the place nor a short form its line, which would take the field away.
    #[test]
    fn a_field_grows_with_what_is_typed() {
        let mut bench = bench(Arc::new(Stub), 720, 400);
        let shown = LONG_NUMBER.to_string();
        let [number, mm, dots, label, color] =
            widths(&mut bench, [&shown, "mm", "…", LONGER_SIDE, "Color"]);
        let texts = bench.shell.texts();
        let mut bound = Vec::new();
        let built = crate::content::build(texts, &amount_of(2.0), false, &mut bound);
        let narrow = (number + 14.0).ceil() + 14.0 + mm + (dots + label) / 2.0;
        let mut laid = Numbered::new(built, &bound, narrow);
        assert!(laid.inside() < number);
        laid.typed(&shown);
        assert!(laid.inside() >= number, "{} for {number}", laid.inside());
        assert!(laid.holds(), "{:?}", laid.parts());

        // The short form of a bar's item: with 2 it just fits its place.
        let line = Content::Line(
            Box::new(Content::Label(plain("Color"))),
            Box::new(amount_of(2.0)),
        );
        let mut bound = Vec::new();
        let built = crate::content::short(texts, &line, &mut bound).expect("a short form");
        let wide = (color + 4.0 + 44.0 + 6.0 + mm).ceil();
        let mut laid = Numbered::new(built, &bound, wide);
        let before = laid.parts();
        // Beside the first, not under it.
        assert!(before[0].x0 > color, "{before:?}");
        laid.typed(&shown);
        let after = laid.parts();
        assert_eq!(after[0].origin(), before[0].origin(), "on its line");
        // Whole; the boxes stand on whole pixels.
        assert!(after[1].width() > mm - 1.0, "{after:?} for {mm}");
        assert!(laid.holds(), "{after:?} in {:?}", laid.place);
    }

    /// `test.names`: two groups, one's name longer than the side panel, and a warned block of facts
    /// with a long name.
    struct Names;

    impl Names {
        const LONG: &'static str =
            "CUT, the second layer from the top, CONTINUOUS ACROSS THE SHEET";
        const SHORT: &'static str = "CREASE";
        const WARNED: &'static str =
            "Garamond Premier Pro Semibold Condensed Italic Display Subset";
    }

    impl Panel for Names {
        fn spec(&self) -> PanelSpec {
            PanelSpec::side("test.names")
        }

        fn content(&self, _: &PanelView<'_>) -> Content {
            let group = |name: &str| Content::Group {
                title: plain(name),
                folded: false,
                run: count(),
                side: None,
                content: Box::new(Content::Label(plain("Inside"))),
            };
            Content::List(vec![
                group(Names::LONG),
                group(Names::SHORT),
                Content::Facts {
                    lead: ifpdf_view_commands::Lead::Bare,
                    name: plain(Names::WARNED),
                    warn: true,
                    right: None,
                    lines: Vec::new(),
                },
            ])
        }
    }

    impl Extension for Names {
        fn name(&self) -> &'static str {
            "names"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.panel(Box::new(Names))?;
            r.texts(Language::ENGLISH, "panel-test-names = Names\n")
        }
    }

    /// a group's name and a warned block's, longer than the panel, end in "…" inside
    /// it and a resting pointer tells the whole; a group's name wholly in sight is not repeated.
    #[test]
    fn a_long_name_is_told_whole() {
        use crate::widgets::elided::Elided;

        let mut bench = bench_with(Arc::new(Stub), 1200, 750, &[&Names]);
        for (name, cut) in [
            (Names::LONG, true),
            (Names::SHORT, false),
            (Names::WARNED, true),
        ] {
            let root = bench.harness.get_widget(SIDE_SCROLL).id();
            let mut labels = under::<Elided>(&bench, root).into_iter();
            let label = labels
                .find(|id| {
                    label_text(&bench.harness.get_widget_with_id(*id)).as_deref() == Some(name)
                })
                .unwrap_or_else(|| panic!("no label that can be cut: {name}"));
            let [whole] = widths(&mut bench, [name]);
            let place = rect(&bench, label);
            let drawn = bench.harness.get_widget_with_id(label);
            let drawn = drawn.downcast::<Elided>().unwrap().inner().drawn_width();
            assert_eq!(drawn < whole, cut, "{name}: {drawn} of {whole}");
            let side = rect(&bench, root);
            assert!(place.x1 <= side.x1, "{name}: {place:?} in {side:?}");
            assert!(drawn <= place.width() + 0.5, "{name}: {drawn} in {place:?}");
            rest_on(&mut bench, label);
            let tip = tooltip(&mut bench, label).map(|(text, _)| text);
            assert_eq!(tip.as_deref(), cut.then_some(name));
            bench.harness.mouse_move((600.0, 300.0));
        }
    }





    #[test]
    fn a_fields_list_by_its_key_and_by_a_screen_reader() {
        use masonry::accesskit::Action;

        use crate::testing::acme::{self, ask, listed, state, told};

        let (registrar, _) = acme::registrar();
        let mut bench =
            crate::testing::bench_at("Acme", registrar, Arc::new(Stub), (1200, 750), 1.0, None);
        let file = File::new("a-list", &ifpdf_view_document::testing::info_pdf());
        let path = file.path().to_str().expect("a Unicode path");
        run(&mut bench, "file.open", json!({ "path": path }));
        run(&mut bench, "tool.pick", json!({ "id": acme::TOOL }));
        let row = listed(false);
        let of_acme = bench.with_list(&row.id, &row.settings);
        let [tools, panels] = of_acme[..] else {
            panic!("the tool's and the panel's: {of_acme:?}");
        };
        let in_use = |bench: &mut Bench, area: WidgetId| {
            assert!(bench.harness.focus_text(area), "{area:?} takes no focus");
            bench.harness.keyboard_type_chars("5");
            pump(bench);
            bench.state.field.get().expect("the field in use")
        };
        let key = |bench: &mut Bench, code: Code, named: NamedKey, modifiers: Modifiers| {
            let event = KeyboardEvent {
                code,
                key: Logical::Named(named),
                modifiers,
                ..KeyboardEvent::default()
            };
            bench.key_event(event);
        };
        let none = Modifiers::empty();
        let down = (Code::ArrowDown, NamedKey::ArrowDown);
        let area_of = |bench: &Bench, id: WidgetId| {
            let field = bench.harness.get_widget_with_id(id);
            (field.downcast::<ZoomField>().unwrap().inner().text_area()).expect("a text area")
        };
        let zoom = area_of(&bench, bench.state.zoom);
        ran(&mut bench);
        for (area, picks) in [
            (zoom, None),
            (tools.widget(), Some(&row)),
            (panels.widget(), Some(&row)),
        ] {
            let field = in_use(&mut bench, area);
            assert_eq!(state(&bench.harness, field), (false, true));
            key(&mut bench, down.0, down.1, Modifiers::ALT);
            assert_eq!(state(&bench.harness, field), (true, false), "it opens");
            key(&mut bench, down.0, down.1, none);
            key(&mut bench, Code::Enter, NamedKey::Enter, none);
            assert!(!state(&bench.harness, field).0);
            let ran_now = ran(&mut bench);
            assert_eq!(ran_now.len(), 1, "a row: {ran_now:?}");
            assert!(
                picks.is_none_or(|row| ran_now == [row.clone()]),
                "{ran_now:?}"
            );

            in_use(&mut bench, area);
            key(&mut bench, down.0, down.1, Modifiers::ALT);
            key(&mut bench, Code::Escape, NamedKey::Escape, none);
            assert_eq!(state(&bench.harness, field), (false, false));
            for (action, open) in [
                (Action::Expand, true),
                (Action::Collapse, false),
                (Action::Click, true),
                (Action::Click, false),
            ] {
                ask(&mut bench.harness, field, action);
                let takes = [!open, open, true];
                assert_eq!(
                    told(&mut bench.harness, field),
                    (Some(open), takes),
                    "{action:?}"
                );
            }
            pump(&mut bench);
            assert_eq!(ran(&mut bench), []);
        }

        // The page field, and the tool's second field, whose list is empty.
        let entries: Vec<WidgetId> = (bench.state.bound.iter())
            .filter(|(_, _, bound)| matches!(bound, Bound::Entry { .. }))
            .map(|(_, id, _)| *id)
            .collect();
        let bare = (entries.into_iter()).find(|id| told(&mut bench.harness, *id).0.is_none());
        for field in [bench.state.page, bare.expect("the tool's second")] {
            let area = area_of(&bench, field);
            in_use(&mut bench, area);
            key(&mut bench, down.0, down.1, Modifiers::ALT);
            assert_eq!(
                state(&bench.harness, field),
                (false, true),
                "the text stays"
            );
            assert_eq!(told(&mut bench.harness, field), (None, [false; 3]));
            key(&mut bench, Code::Escape, NamedKey::Escape, none);
        }

        let split = (bench.state.bound.iter())
            .find_map(|(_, id, bound)| matches!(bound, Bound::Split(_)).then_some(*id))
            .expect("a button with an arrow");
        for (action, open) in [
            (Action::Click, false),
            (Action::Expand, true),
            (Action::Click, true),
            (Action::Collapse, false),
        ] {
            ask(&mut bench.harness, split, action);
            assert_eq!(
                told(&mut bench.harness, split),
                (Some(open), [!open, open, false])
            );
        }
        pump(&mut bench);
        assert_eq!(ran(&mut bench), []);
    }

    /// why an extension is stopped, with the longest reason there can be, stays inside a
    /// window 1200 wide. Beside a document's status the line is cut, and a resting pointer shows the
    /// whole of it; a line that fits shows no tooltip. With no document the message wraps and "Open…"
    /// stays under it. Catches a text past the edge, a tooltip that never comes, or shows a line that
    /// is whole, or the message before, and a button pushed out.
    #[test]
    fn a_stop_with_a_long_reason_stays_in_the_window() {
        let words = "the index of a row is out of its table. ".repeat(7);
        let reason = &words[..ifpdf_view_extension::REASON_MAX];
        let stopped = Error::new("extension.stopped")
            .arg("id", "view.tape")
            .arg("reason", reason);
        let tell = |bench: &mut Bench, error: Error| {
            bench.shell.refuse(bench.window, error);
            pump(bench);
        };
        let file = File::new("stopped", &three_pages());
        let mut bench = bench(Arc::new(Stub), 1200, 750);
        tell(&mut bench, stopped.clone());
        let message = rect(&bench, bench.harness.get_widget(view::MESSAGE).id());
        let button = rect(&bench, bench.harness.get_widget(view::OPEN_BUTTON).id());
        assert!(message.y1 <= button.y0, "{message:?} over {button:?}");
        for at in [message, button] {
            let inside = at.x0 >= 0.0 && at.x1 <= 1200.0 && at.y0 >= 0.0 && at.y1 <= 750.0;
            assert!(inside, "{at:?}");
        }

        open(&mut bench, &file);
        let line = bench.harness.get_widget(STATUS_LINE).id();
        let mut told = |error: Error| {
            tell(&mut bench, error);
            let ends = bench.harness.get_widget(STATUS_LINE).inner().drawn_width();
            let at = rect(&bench, line);
            assert!(ends <= at.width(), "it ends at {ends} in {at:?}");
            rest_on(&mut bench, line);
            let tip = tooltip(&mut bench, line).map(|(text, _)| text);
            bench.harness.mouse_move((600.0, 300.0));
            tip
        };
        let tip = told(stopped).expect("the whole line");
        assert!(tip.contains(reason), "{tip}");
        assert_eq!(told(Error::new("barcodes.outside")), None, "it fits");
    }

    /// the keys of the view's places and of the inks, from the keyboard to their
    /// commands with their settings: a held digit runs once; a field in use types it, an open
    /// color picker keeps it from the picture behind; a pointer resting on an ink's name tells
    /// its digit.
    #[test]
    fn the_keys_of_places_and_inks() {
        let (mut bench, _file) = inks_bench(1200, 750);
        ran(&mut bench);
        let none = Modifiers::default();
        let third = |state, repeat| KeyboardEvent {
            state,
            code: Code::Digit3,
            key: Logical::Character("3".into()),
            repeat,
            ..KeyboardEvent::default()
        };
        for event in [
            third(KeyState::Down, false),
            third(KeyState::Down, true),
            third(KeyState::Up, false),
        ] {
            bench.key_event(event);
        }
        let alone = invocation(INK_ALONE.as_str(), json!({ "place": 3 }));
        assert_eq!(ran(&mut bench), [alone]);

        chord(&mut bench, Code::Period, ".", none);
        chord(&mut bench, Code::BracketLeft, "[", primary());
        let left = KeyboardEvent {
            state: KeyState::Down,
            code: Code::ArrowLeft,
            key: Logical::Named(NamedKey::ArrowLeft),
            modifiers: Modifiers::ALT,
            ..KeyboardEvent::default()
        };
        bench.key_event(left);
        let back = Invocation::bare(PLACE_PREVIOUS.as_str());
        let next = Invocation::bare(INK_ALONE_NEXT.as_str());
        assert_eq!(ran(&mut bench), [next, back.clone(), back]);

        let name = label_id(&bench, SIDE, "Magenta");
        rest_on(&mut bench, name);
        let (text, at) = tooltip(&mut bench, name).expect("the name's tooltip");
        let text = text.replace(['\u{2068}', '\u{2069}'], "");
        assert_eq!(text, "Magenta · key 2: alone");
        assert!(
            at.x0 >= 0.0 && at.x1 <= 1200.0 && at.y0 >= 0.0 && at.y1 <= 750.0,
            "the tooltip in the window: {at:?}"
        );

        let field = into_field(&bench);
        click_at(&mut bench, field);
        chord(&mut bench, Code::Digit3, "3", none);
        assert_eq!(field_text(&bench), "3", "the field types it");
        named(&mut bench, NamedKey::Escape);
        assert_eq!(ran(&mut bench), []);

        let swatch = rect(&bench, swatch_of(&bench, "Magenta")).center();
        press_at(&mut bench, swatch, PointerButton::Primary, false);
        in_picker(&mut bench, 100.0, 100.0);
        let picker = bench.state.picker.widget();
        assert_eq!(bench.harness.focused_widget_id(), picker, "the box's focus");
        ran(&mut bench);
        chord(&mut bench, Code::Digit5, "5", none);
        assert_eq!(ran(&mut bench), [], "the picker is open");

        // Whatever row holds the digit, and any other key without a chord's
        // modifier; a chord runs.
        let to_hand = json!({ "row": { "tool": "view.hand" }, "keys": "Digit5", "take": true });
        run(&mut bench, KEYS_GIVE.as_str(), to_hand);
        ran(&mut bench);
        let picks = |tool: &str| invocation(TOOL_PICK.as_str(), json!({ "id": tool }));
        chord(&mut bench, Code::Digit5, "5", none);
        assert_eq!(ran(&mut bench), [], "Hand's digit, the picker open");
        chord(&mut bench, Code::KeyZ, "z", none);
        key(&mut bench, Code::PageDown);
        assert_eq!(ran(&mut bench), [], "the picker open");
        let mirror = Invocation::bare(MIRROR.as_str());
        chord(&mut bench, Code::KeyM, "M", primary() | Modifiers::SHIFT);
        assert_eq!(ran(&mut bench), std::slice::from_ref(&mirror));
        // From a field of the picker too, which keeps what is typed.
        let picker = bench.state.picker.widget().expect("open");
        let field = {
            let picker = bench.harness.get_widget_with_id(picker);
            let picker = picker.downcast::<Picker>().expect("a picker");
            picker.inner().first_field().expect("a field")
        };
        assert!(bench.harness.render_root().focus_on(Some(field)));
        (bench.harness).edit_widget_with_id(field, |mut area| {
            crate::view::select_all(area.downcast());
        });
        type_text(&mut bench, "5");
        ran(&mut bench);
        chord(&mut bench, Code::KeyM, "M", primary() | Modifiers::SHIFT);
        assert_eq!(ran(&mut bench), [mirror], "from the field");
        assert_eq!(area_text(&bench, field), "5");
        assert_eq!(bench.state.picker.widget(), Some(picker), "still open");
        named(&mut bench, NamedKey::Escape);
        assert_eq!(bench.state.picker.widget(), None, "closed");
        ran(&mut bench);
        chord(&mut bench, Code::Digit5, "5", none);
        assert_eq!(ran(&mut bench), [picks("view.hand")]);
    }

    /// Whether [`takes_key`] takes Primary+O now.
    fn takes_open(bench: &Bench) -> bool {
        let event = KeyboardEvent {
            state: KeyState::Down,
            code: Code::KeyO,
            key: Logical::Character("o".into()),
            modifiers: primary(),
            ..KeyboardEvent::default()
        };
        takes_key(&bench.state, &event, |chord| {
            bound_chord(&bench.shell, chord)
        })
        .is_some()
    }

    /// The View menu's Smooth Edges (its chord and check), the modes of its submenu Edge
    /// Smoothing (title, invocation, check) and whether the toolbar's entry is current.
    type SmoothingShown = (
        (Option<Chord>, Option<bool>),
        Vec<(String, Invocation, Option<bool>)>,
        bool,
    );

    fn smoothing_shown(bench: &Bench) -> SmoothingShown {
        let menus = model(&bench.shell, bench.window, Platform::Linux);
        let view = menus
            .into_iter()
            .find(|menu| menu.id == MenuId::View)
            .expect("the View menu");
        let (mut switch, mut modes) = (None, None);
        for item in view.items {
            match item {
                Item::Run {
                    title,
                    chord,
                    checked,
                    ..
                } if title == "Smooth Edges" => switch = Some((chord, checked)),
                Item::Submenu { title, items } if title == "Edge Smoothing" => {
                    modes = Some(
                        items
                            .into_iter()
                            .map(|item| match item {
                                Item::Run {
                                    title,
                                    run,
                                    checked,
                                    ..
                                } => (title, run, checked),
                                other => panic!("a mode: {other:?}"),
                            })
                            .collect(),
                    );
                }
                _ => {}
            }
        }
        let current = data(bench)
            .toolbar
            .iter()
            .find_map(|(_, entry)| match entry {
                ToolbarEntry::Button(item) if item.title == "Smooth Edges" => Some(item.current),
                _ => None,
            })
            .expect("the toolbar's Smooth Edges");
        (
            switch.expect("Smooth Edges"),
            modes.expect("Edge Smoothing"),
            current,
        )
    }

    /// a document window's View menu holds Smooth Edges, checked, with
    /// its chord, and Edge Smoothing's three modes, the window's checked, each running
    /// `view.smoothing.set`; the toolbar's entry is current. The chord pressed as the
    /// application takes it switches the window off: the menu, the submenu and the toolbar
    /// follow the window; the stored setting stays 2 × 2.
    #[test]
    fn the_smoothing_menu_follows_the_window() {
        let (mut bench, _file) = zoom_bench("smoothing-menu");
        let modes = |checked: &str| -> Vec<(String, Invocation, Option<bool>)> {
            [("Off", "off"), ("2 × 2", "2x2"), ("4 × 4", "4x4")]
                .into_iter()
                .map(|(title, mode)| {
                    let run = Invocation {
                        id: "view.smoothing.set".to_string(),
                        settings: json!({ "mode": mode }),
                    };
                    (title.to_string(), run, Some(mode == checked))
                })
                .collect()
        };
        let chord_a = Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::A);
        assert_eq!(
            smoothing_shown(&bench),
            ((Some(chord_a), Some(true)), modes("2x2"), true)
        );
        chord(&mut bench, Code::KeyA, "A", primary() | Modifiers::SHIFT);
        assert_eq!(
            smoothing_shown(&bench),
            ((Some(chord_a), Some(false)), modes("off"), false)
        );
        let start = bench.shell.session().start_arrangement();
        assert_eq!((start.smoothing, start.smoothing_grid), (true, 2));
    }

    /// the toolbar's Smooth Edges tooltip names the window's mode in the menu's
    /// words, with its hot key, for each mode, in English and Russian (catches: the mode not
    /// shown).
    #[test]
    fn the_smoothing_tooltip_names_the_mode() {
        let mut bench = bench(Arc::new(EngineRender), 1200, 750);
        let chord = Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::A);
        let chord = chord_text(chord, Platform::Linux);
        let tip = |bench: &Bench| {
            (data(bench).toolbar.iter())
                .find_map(|(_, entry)| match entry {
                    ToolbarEntry::Button(item) if item.run.id == "view.smoothing" => {
                        Some(item.tooltip.clone())
                    }
                    _ => None,
                })
                .expect("the toolbar's Smooth Edges")
        };
        for (language, name, modes) in [
            ("en", "Edge Smoothing", ["Off", "2 × 2", "4 × 4"]),
            ("ru", "Сглаживание краёв", ["Выкл", "2 × 2", "4 × 4"]),
        ] {
            run(&mut bench, "app.language", json!({ "language": language }));
            for (mode, shown) in ["off", "2x2", "4x4"].into_iter().zip(modes) {
                run(&mut bench, "view.smoothing.set", json!({ "mode": mode }));
                let expected = format!("{name}: {shown} ({chord})");
                assert_eq!(tip(&bench), expected, "{language}, {mode}");
            }
        }
    }

    /// Primary+Z in the zoom field, in a section's field and in a field of
    /// Settings leaves the text as it was and runs nothing, by its character and, with every chord
    /// bound, by its key under a Russian layout. Defects: the letter typed; an undo of the page
    /// from a field.
    #[test]
    fn an_undo_in_a_field_does_nothing() {
        use crate::testing::acme;

        let (mut bench, _file) = zoom_bench("undo");
        click_on(&mut bench, into_field);
        type_text(&mut bench, "3");
        chord(&mut bench, Code::KeyZ, "z", primary());
        assert_eq!(field_text(&bench), "3", "the zoom field");
        assert_eq!(ran(&mut bench), []);

        let probing = Probing(Arc::default());
        let mut bench = bench_with(Arc::new(Stub), 1200, 750, &[&probing]);
        let probe = json!({ "id": "test.probe" });
        run(&mut bench, TOOL_PICK.as_str(), probe);
        ran(&mut bench);
        let mut bound = bench.state.bound.iter();
        let field = bound.find(|(part, _, bound)| {
            *part == Part::Sections && matches!(bound, Bound::Field { .. })
        });
        let field = field.expect("the section's field").1;
        let typed = bench.harness.get_widget_with_id(field);
        let area = typed
            .downcast::<crate::widgets::amount::Typed>()
            .expect("a form's field")
            .inner()
            .area();
        assert!(bench.harness.render_root().focus_on(Some(area)));
        typed_in(&mut bench, "3");
        let text = area_text(&bench, area);
        assert!(text.contains('3'), "{text}");
        chord(&mut bench, Code::KeyZ, "z", primary());
        assert_eq!(area_text(&bench, area), text, "a section's field");
        assert_eq!(ran(&mut bench), []);

        run(&mut bench, "app.settings", json!({ "tab": "view" }));
        ran(&mut bench);
        let mut settings = bench.settings().expect("Settings is open");
        // The field stands below the window's edge.
        let over = settings.find("app.changed", &json!({ "do": "reload" }))[0];
        settings.wheel(over, [0.0, -820.0]);
        let field = settings.find("meter.ppi", &json!({}))[0];
        settings.click(field);
        settings.type_text("5");
        let text = |settings: &mut crate::testing::SettingsBench<'_>| {
            let (harness, _) = settings.parts();
            let area = harness.focused_widget_id().expect("the field has the keys");
            let area = harness.get_widget_with_id(area);
            let area = area.downcast::<masonry::widgets::TextArea<true>>();
            let area = area.expect("a text area");
            area.inner().text().into_iter().collect::<String>()
        };
        let before = text(&mut settings);
        settings.key_event(acme::primary(Code::KeyZ, "z"));
        assert_eq!(text(&mut settings), before, "a field of Settings");
        assert_eq!(bench.ran(), []);

        let given = |text: &str| super::field_chord(&acme::primary(Code::KeyZ, text), |_| true);
        assert_eq!((given("z"), given("я")), (None, None));
        // On a Mac a person's own chord may have Control and no Command.
        let control = KeyboardEvent {
            code: Code::KeyK,
            key: Logical::Character("k".into()),
            modifiers: Modifiers::CONTROL,
            ..KeyboardEvent::default()
        };
        assert!(super::field_chord(&control, |_| true).is_some());
    }


    #[test]
    fn the_zoom_field_keys() {
        // 5: Primary+0 runs Fit to Window after the typed zoom; the field types
        // neither "3" nor "0".
        let (mut bench, _file) = zoom_bench("zoom-keys");
        click_on(&mut bench, into_field);
        type_text(&mut bench, "3");
        chord(&mut bench, Code::Digit0, "0", primary());
        let fit = Invocation::bare(ZOOM_FIT.as_str());
        assert_eq!(ran(&mut bench), [zoom_set(3.0), fit]);
        assert_eq!(field_text(&bench), "156 %");

        // 6: AZERTY's places: the physical Q types "a", the physical W types "z".
        let (mut bench, _file) = zoom_bench("zoom-keys");
        click_on(&mut bench, into_field);
        type_text(&mut bench, "3");
        chord(&mut bench, Code::KeyQ, "a", primary());
        let quit = Invocation::bare(QUIT.as_str());
        assert!(
            !ran(&mut bench).contains(&quit),
            "Primary+a stayed the field's"
        );
        type_text(&mut bench, "2");
        assert_eq!(field_text(&bench), "2", "select all stayed the field's");
        chord(&mut bench, Code::KeyW, "z", primary());
        let close = Invocation::bare(CLOSE_WINDOW.as_str());
        assert!(
            !ran(&mut bench).contains(&close),
            "Primary+z stayed the field's"
        );

        // Primary+Shift+A is Smooth Edges'.
        let (mut bench, _file) = zoom_bench("zoom-keys");
        click_on(&mut bench, into_field);
        chord(&mut bench, Code::KeyA, "A", primary() | Modifiers::SHIFT);
        assert_eq!(ran(&mut bench), [Invocation::bare("view.smoothing")]);

        // 8: the toolbar hidden: the stashed field reports its focus lost and takes nothing.
        //
        let (mut bench, _file) = zoom_bench("zoom-keys");
        click_on(&mut bench, into_field);
        assert!(takes_open(&bench), "the field focused takes Primary+O");
        type_text(&mut bench, "3");
        ran(&mut bench);
        run(&mut bench, "window.toolbar", json!({}));
        let hidden = invocation("window.toolbar", json!({}));
        assert_eq!(ran(&mut bench), [hidden], "the hidden field takes nothing");
        assert_eq!(bench.state.field.get(), None);
        assert!(!takes_open(&bench));

        // 9: a picker open: no chord is taken.
        let (mut bench, _file) = zoom_bench("zoom-keys");
        click_on(&mut bench, into_field);
        let open = PickerInput::Open {
            ink: "Cyan".to_string(),
            top: 100.0,
        };
        bench.shell.input(bench.window, Input::Picker(open));
        pump(&mut bench);
        assert!(bench.state.picker.widget().is_some(), "the picker is open");
        assert!(!takes_open(&bench));
        // The picker's opening cleared `field`, and a click into the field does not give
        // it the focus back while the picker is open; set as if it did, the picker check alone
        // answers.
        bench.state.field.set(Some(bench.state.zoom));
        assert!(!takes_open(&bench));
    }




    mod lent {
        use std::time::Instant;

        use ifpdf_view_commands::{
            GAUGE, HAND, MAGNIFIER, METER, Mark, PagePoint, PointerShape, Shape, Space, Style, TAPE,
        };
        use masonry::core::CursorIcon;

        use super::*;
        use crate::platform::alt_hold::{KEY_MENU, SYSTEM_COMMAND};
        use crate::pointer::Look;

        const HALF: f64 = 42.52 / 2.0;
        const MAGENTA: [f64; 2] = [62.0 + HALF, 145.9 + HALF];
        const DIE_CUT: [f64; 2] = [10.0 + HALF, 93.4 + HALF];
        const PANTONE: [f64; 2] = [62.0 + HALF, 93.4 + HALF];

        /// A key of `code` down or up with `modifiers` and `repeat`, then the driver's round.
        pub(super) fn key_event(
            bench: &mut Bench,
            code: Code,
            modifiers: Modifiers,
            state: KeyState,
            repeat: bool,
        ) {
            let key = match code {
                Code::Space => Logical::Character(" ".into()),
                Code::KeyZ => Logical::Character("z".into()),
                _ => Logical::Named(NamedKey::Unidentified),
            };
            let event = KeyboardEvent {
                state,
                code,
                key,
                modifiers,
                repeat,
                ..KeyboardEvent::default()
            };
            bench.harness.process_text_event(TextEvent::Keyboard(event));
            pump(bench);
        }

        /// Plain Space down or up.
        pub(super) fn space(bench: &mut Bench, down: bool) {
            let state = if down { KeyState::Down } else { KeyState::Up };
            key_event(bench, Code::Space, Modifiers::empty(), state, false);
        }

        /// A point of the surface in the window.
        pub(super) fn on_window(bench: &Bench, [x, y]: [f64; 2]) -> Point {
            let surface = bench.harness.get_widget(view::SURFACE);
            surface.ctx().window_transform() * Point::new(x, y)
        }

        /// A user point of page 1 on the surface, by the view.
        pub(super) fn surface_of(bench: &Bench, [x, y]: [f64; 2]) -> [f64; 2] {
            let view = bench.shell.session().view(bench.window).expect("a view");
            view.shown_point(x, y)
                .and_then(|shown| view.area_point(shown))
                .expect("on the page")
        }

        std::thread_local! {
            /// The pointer's place in the window, as the harness keeps it.
            static AT: std::cell::Cell<Point> = const { std::cell::Cell::new(Point::ZERO) };
        }

        /// The pointer moved to a window point, with whatever buttons are held.
        pub(super) fn move_to(bench: &mut Bench, at: Point) {
            AT.set(at);
            bench.harness.mouse_move(at);
        }

        pub(super) fn press(bench: &mut Bench, button: PointerButton, at: Point) {
            move_to(bench, at);
            bench.harness.mouse_button_press(Some(button));
            pump(bench);
        }

        pub(super) fn release(bench: &mut Bench, button: PointerButton) {
            bench.harness.mouse_button_release(Some(button));
            pump(bench);
        }

        /// The pointer moved by (dx, dy) in two steps, with whatever buttons are held.
        pub(super) fn glide(bench: &mut Bench, dx: f64, dy: f64) {
            let at = AT.get();
            move_to(bench, at + (dx / 2.0, dy / 2.0));
            move_to(bench, at + (dx, dy));
            pump(bench);
        }

        /// A press of `button` at `from`, a move by (dx, dy), its release.
        pub(super) fn drag_with(
            bench: &mut Bench,
            button: PointerButton,
            from: Point,
            d: (f64, f64),
        ) {
            press(bench, button, from);
            glide(bench, d.0, d.1);
            release(bench, button);
        }

        fn ids(list: &[Invocation]) -> Vec<&str> {
            list.iter().map(|run| run.id.as_str()).collect()
        }

        /// The sum of a list of pans; every one is a pan, and there is one.
        fn pans(list: &[Invocation]) -> (f64, f64) {
            assert!(!list.is_empty(), "pans ran");
            list.iter().fold((0.0, 0.0), |(x, y), run| {
                assert_eq!(run.id, "view.pan", "only pans: {:?}", ids(list));
                let get = |key: &str| run.settings[key].as_f64().expect("a number");
                (x + get("dx"), y + get("dy"))
            })
        }

        fn only(list: &[Invocation], id: &str) {
            assert_eq!(ids(list), [id], "{list:?}");
        }

        fn current(bench: &Bench) -> Option<String> {
            bench.shell.session().tool(bench.window).map(str::to_string)
        }

        /// A bench of 1200 × 750 on `inks.pdf` in a folder named by `folder`: tests run side by
        /// side, and one's file must not be another's (as `zoom_bench`).
        fn inks_in(folder: &str) -> (Bench, File) {
            let file = File::in_folder(folder, "inks", &ifpdf_view_document::testing::inks_pdf());
            let mut bench = bench(Arc::new(Stub), 1200, 750);
            open(&mut bench, &file);
            (bench, file)
        }

        fn picked(folder: &str, tool: &str) -> (Bench, File) {
            let (mut bench, file) = inks_in(folder);
            run(&mut bench, TOOL_PICK.as_str(), json!({ "id": tool }));
            ran(&mut bench);
            (bench, file)
        }

        /// The view's origin and scale.
        fn place(bench: &Bench) -> ([f64; 2], f64) {
            let view = bench.shell.session().view(bench.window).expect("a view");
            (view.origin(), view.scale())
        }

        /// every tool lends the Hand under Space and to the middle button, and works on
        /// after it as alone.
        #[test]
        fn every_tool_lends_the_hand() {
            let start = Instant::now();
            let tools: Vec<&'static str> = {
                let (bench, _file) = inks_in("lent-h1");
                bench
                    .shell
                    .registrar()
                    .tools()
                    .map(|(_, spec)| spec.id)
                    .collect()
            };
            assert!(tools.len() >= 4, "{tools:?}");
            let d = (120.0, 80.0);
            for tool in tools {
                let (mut a, _fa) = picked("lent-h1-a", tool);
                let (mut b, _fb) = picked("lent-h1-b", tool);
                let from = on_window(&a, surface_of(&a, MAGENTA));
                let before = place(&a);
                space(&mut a, true);
                drag_with(&mut a, PointerButton::Primary, from, d);
                assert_eq!(current(&a).as_deref(), Some(tool), "{tool} under Space");
                space(&mut a, false);
                drag_with(&mut a, PointerButton::Auxiliary, from, d);
                assert_eq!(
                    current(&a).as_deref(),
                    Some(tool),
                    "{tool} after the middle drag"
                );
                assert_eq!(place(&a), before, "{tool}: the pans move nothing at Fit");
                assert_eq!(pans(&ran(&mut a)), (240.0, 160.0), "{tool}");
                drag_with(&mut a, PointerButton::Primary, from, d);
                drag_with(&mut b, PointerButton::Primary, from, d);
                let (rest, alone) = (ran(&mut a), ran(&mut b));
                assert!(!alone.is_empty(), "{tool} works alone");
                assert_eq!(rest, alone, "{tool} works after the Hand as alone");
                assert_eq!(current(&a).as_deref(), Some(tool));
            }
            let took = start.elapsed();
            println!("the pans under every tool took {took:?}");
        }

        /// when the deeper zoom shows: by the tool's switch, or while Alt is held,
        /// with no event of the pointer between; and that only a hold that showed it keeps the
        /// menu bar of Windows closed, once.
        #[test]
        fn the_deeper_zoom_shows() {
            let shown = |b: &Bench| b.shell.session().deeper(b.window).is_some();
            let held = |alt: bool, shift: bool, primary: bool| Mods {
                primary,
                shift,
                alt,
                control: false,
            };
            let (none, alt) = (Mods::NONE, held(true, false, false));
            // The menu's message after a hold of Alt: whether the window keeps it from the system.
            let menu = |b: &mut Bench| {
                let hold = b.shell.alt_hold(b.window);
                hold.takes(SYSTEM_COMMAND, KEY_MENU, 0)
            };
            let (mut bench, _file) = picked("deeper-a2", TAPE);
            let b = &mut bench;
            let window = b.window;
            let area = b.shell.session().view(window).expect("a view").area();
            let middle = on_window(b, [area.width / 2.0, area.height / 2.0]);
            press(b, PointerButton::Primary, middle);
            release(b, PointerButton::Primary);
            glide(b, 0.0, 0.0);
            assert!(!shown(b), "off at first");

            assert!(b.shell.modifiers(window, alt), "Alt opens it at rest");
            assert!(shown(b));
            assert!(
                b.shell.modifiers(window, held(true, true, false)),
                "Shift besides: the tool's line may turn"
            );
            assert!(shown(b));
            assert!(b.shell.modifiers(window, none), "let go, it closes");
            assert!(!shown(b));
            assert!(menu(b), "the hold showed it: the menu stays closed");
            b.shell.modifiers(window, held(true, false, true));
            assert!(!shown(b), "a shortcut, or AltGr");
            b.shell.modifiers(window, none);

            b.shell.modifiers(window, alt);
            assert!(b.shell.focus_lost(window), "the focus lost closes it");
            pump(b);
            assert!(!shown(b));
            // Let go elsewhere: no message of this hold ever comes.
            b.shell.modifiers(window, none);

            run(b, "tool.deeper", json!({}));
            assert!(shown(b), "the switch, at rest");
            b.shell.modifiers(window, alt);
            b.shell.modifiers(window, none);
            assert!(shown(b), "Alt is nothing to a switch that is on");
            assert!(!menu(b), "this hold showed nothing: the menu opens");
            space(b, true);
            assert!(!shown(b), "the Hand is lent");
            space(b, false);
            assert!(shown(b));
            glide(b, -5000.0, 0.0);
            assert!(!shown(b), "off the document");
            glide(b, 5000.0, 0.0);
            assert!(shown(b));
            run(b, TOOL_PICK.as_str(), json!({ "id": HAND }));
            b.shell.modifiers(window, alt);
            assert!(!shown(b), "the Hand has no point");
            b.shell.modifiers(window, none);
            run(b, TOOL_PICK.as_str(), json!({ "id": TAPE }));
            assert!(shown(b), "its own switch is remembered");
            press(b, PointerButton::Primary, middle);
            glide(b, -5000.0, 0.0);
            assert!(
                shown(b),
                "a drag past the area's edge, its end kept at the page's"
            );
            release(b, PointerButton::Primary);
            assert!(!shown(b), "off the document, and no drag");
            glide(b, 5000.0, 0.0);

            // Where not even twice fits there is none; under it the largest that does.
            let times = |b: &Bench| b.shell.session().deeper(window).map(|shown| shown.times);
            assert_eq!(times(b), Some(4));
            run(b, "view.zoom.set", json!({ "scale": 32.0 }));
            assert_eq!(times(b), Some(2));
            run(b, "view.zoom.set", json!({ "scale": 32.1 }));
            assert_eq!(times(b), None);
            run(b, ZOOM_FIT.as_str(), json!({}));
            run(b, "tool.deeper", json!({ "on": false }));
            assert!(!shown(b));
        }

        /// the deeper zoom shows the pixels the view itself shows zoomed in there,
        /// byte for byte, its reticle left out: turned and mirrored; from the back on a colored
        /// substrate; with the inks apart, one hidden, read from cells the box does not touch.
        #[test]
        fn the_box_is_the_view_closer() {
            let file = File::in_folder(
                "deeper-p1",
                "inks",
                &ifpdf_view_document::testing::inks_pdf(),
            );
            let rows: [(&str, &[(&str, Value)]); 4] = [
                ("plain", &[]),
                (
                    "turned and mirrored",
                    &[
                        // This way: mirrored after a clockwise turn, the sheet's sides do not matter.
                        ("view.turn.counterclockwise", json!({})),
                        ("view.mirror", json!({})),
                    ],
                ),
                (
                    "the back on a colored substrate",
                    &[
                        ("substrate.kind", json!({ "kind": "clear" })),
                        (
                            "substrate.color.rgb",
                            json!({ "r": 250, "g": 230, "b": 170 }),
                        ),
                        ("view.back", json!({})),
                    ],
                ),
                (
                    "the inks apart, one hidden",
                    &[
                        ("check.pick", json!({ "id": MISREGISTRATION, "on": true })),
                        ("misregistration.apart", json!({ "apart": 1.5 })),
                        ("misregistration.again", json!({ "seed": 3 })),
                        ("ink.visible", json!({ "ink": "Magenta", "on": false })),
                    ],
                ),
            ];
            // The box then ends at the edge of a cell, at the right and below: an ink that stands apart
            // is read there from the next one, which the box does not touch.
            // Within its pixel it stands where the page's sides and the raster's, whole, tell two pixels.
            let on_raster = Point::new(844.9, 844.2);
            let [x, y] = [on_raster.x / 8.0, on_raster.y / 8.0];
            let aim = [x, 198.43 - y];
            // So wide that the tool's options stand on one row, over none of the page's pixels.
            let mut bench = bench_at(Arc::new(EngineRender), (1000, 400), 2.0, &[]);
            let b = &mut bench;
            open(b, &file);
            run(b, TOOL_PICK.as_str(), json!({ "id": TAPE }));
            // The aim, half a pixel from a square's edge, is the pointer's own.
            run(b, "tape.snap", json!({ "on": false }));
            run(b, "view.smoothing", json!({ "on": false }));
            bare(b, true);
            for (what, commands) in rows {
                run(b, ZOOM_SET.as_str(), json!({ "scale": 1.0 }));
                run(b, "view.orientation.reset", json!({}));
                run(b, "substrate.reset", json!({}));
                for (id, settings) in commands {
                    run(b, id, settings.clone());
                }
                run(b, "tool.deeper", json!({ "on": true }));
                let at = on_window(b, surface_of(b, aim));
                move_to(b, at);
                pump(b);
                let shown = (b.shell.session().deeper(b.window)).expect("the box is open");
                assert_eq!((shown.ppi, shown.times), (576, 4), "{what}");
                // Its middle is the pixel of the page's raster the tool's point is in.
                let sheet = shown.pictures.first().expect("a picture").sheet;
                let view = b.shell.session().view(b.window).expect("a view");
                let turned = view.orientation().affine([sheet.0, sheet.1].map(f64::from));
                let pixel = masonry::kurbo::Affine::new(turned) * on_raster;
                let middle = [0, 1].map(|side| shown.aim[side] - shown.corner[side] as f64);
                let pixel = [pixel.x, pixel.y].map(|at| at.floor() + 0.5);
                assert_eq!(middle, pixel, "{what}: the point");
                let own = shown.pictures.iter().map(|own| (own.ppi, own.k()));
                let own: std::collections::HashSet<_> = own.collect();
                let boxed = b.harness.render();
                let surface = b.harness.get_widget(view::SURFACE);
                let corner = surface.inner().lens().expect("the box is drawn");
                let corner = surface.ctx().window_transform() * corner;

                run(b, "tool.deeper", json!({ "on": false }));
                run(b, ZOOM_SET.as_str(), json!({ "scale": 4.0 }));
                let [x, y] = surface_of(b, aim);
                let area = b.shell.session().view(b.window).expect("a view").area();
                let pan = json!({ "dx": area.width / 2.0 - x, "dy": area.height / 2.0 - y });
                run(b, "view.pan", pan);
                move_to(b, Point::new(690.0, 390.0));
                pump(b);
                assert!(b.shell.shown(b.window).deeper.is_none());
                let view = b.shell.session().view(b.window).expect("a view");
                let picture = view.shown().expect("a picture");
                assert_eq!(own, [(picture.ppi, picture.k())].into(), "{what}: sharp");
                let origin = on_window(b, place(b).0);
                let closer = b.harness.render();

                // From the box's pixels to the window's: both rasters stand on whole ones.
                let device = |v: f64| (v * 2.0).round() as i64;
                let off = [
                    device(origin.x) - device(corner.x) - shown.corner[0],
                    device(origin.y) - device(corner.y) - shown.corner[1],
                ];
                let mut colors = std::collections::HashSet::new();
                let mut wrong = Vec::new();
                for (dx, dy) in (0..360_i64 * 360).map(|i| (i % 360, i / 360)) {
                    if (dx as f64 + 0.5 - 180.0).hypot(dy as f64 + 0.5 - 180.0) > 170.0 {
                        continue;
                    }
                    let (x, y) = (device(corner.x) + dx, device(corner.y) + dy);
                    let here = boxed.get_pixel(x as u32, y as u32).0;
                    let there = closer.get_pixel((x + off[0]) as u32, (y + off[1]) as u32).0;
                    colors.insert(there);
                    if here != there {
                        wrong.push((dx, dy, here, there));
                    }
                }
                assert!(colors.len() > 2, "{what}: {} colors", colors.len());
                let first = wrong.first();
                assert!(
                    wrong.is_empty(),
                    "{what}: {} pixels, {first:?}",
                    wrong.len()
                );
            }
        }

        /// The deeper zoom drawn without its reticle, or with it again.
        fn bare(b: &mut Bench, bare: bool) {
            b.harness.edit_widget(view::SURFACE, |mut surface| {
                surface.widget.bare = bare;
                surface.ctx.request_render();
            });
        }

        /// The page the reticle is read on, 200 × 200 points, white, its shapes black, the aim in the
        /// middle: a die line of 0.25 through it; bars of 0.2 mm with their middles 5 mm from it, two
        /// upright above and two lying to the right, upright once the page is turned; and an "H"
        /// as high as a capital of 8 points by 0.716, its foot on the curve's base line at 80 %.
        fn reticle_page() -> Vec<u8> {
            let mm = |mm: f64| mm * 72.0 / 25.4;
            let mut content = String::from("0 g 0 G 0.25 w 100 0 m 100 200 l S\n");
            let mut rect = |x: f64, y: f64, width: f64, height: f64| {
                content += &format!("{x:.4} {y:.4} {width:.4} {height:.4} re f\n");
            };
            for side in [-mm(5.0), mm(5.0)] {
                let from = 100.0 + side - mm(0.1);
                rect(from, 107.0, mm(0.2), 27.0);
                rect(107.0, from, 27.0, mm(0.2));
            }
            let (left, foot) = (100.0 - 13.44 - 2.6, 100.0 - 16.25);
            rect(left, foot, 0.75, 5.728);
            rect(left + 5.2 - 0.75, foot, 0.75, 5.728);
            rect(left, foot + 2.5, 5.2, 0.75);
            let pages = [("<< >>".to_string(), content.into_bytes())];
            ifpdf_view_document::testing::pages_pdf(200.0, 200.0, &pages)
        }

        /// A bench on that page with the deeper zoom open over its middle, at a zoom and after
        /// `commands`.
        fn on_reticle_page(
            folder: &str,
            tool: &str,
            (size, display): ((u32, u32), f64),
            zoom: f64,
            commands: &[(&str, Value)],
        ) -> (Bench, File) {
            let file = File::in_folder(folder, "reticle", &reticle_page());
            let mut bench = bench_at(Arc::new(EngineRender), size, display, &[]);
            let b = &mut bench;
            open(b, &file);
            run(b, TOOL_PICK.as_str(), json!({ "id": tool }));


            if tool == TAPE {
                run(b, "tape.snap", json!({ "on": false }));
            }
            run(b, "view.smoothing", json!({ "on": false }));
            run(b, "tool.deeper", json!({ "on": true }));
            run(b, ZOOM_SET.as_str(), json!({ "scale": zoom }));
            for (id, settings) in commands {
                run(b, id, settings.clone());
            }
            to_middle(b);
            (bench, file)
        }

        /// The page's middle brought to the area's, and the pointer on it.
        fn to_middle(b: &mut Bench) {
            let [x, y] = surface_of(b, [100.0, 100.0]);
            let area = b.shell.session().view(b.window).expect("a view").area();
            let pan = json!({ "dx": area.width / 2.0 - x, "dy": area.height / 2.0 - y });
            run(b, "view.pan", pan);
            let at = on_window(b, surface_of(b, [100.0, 100.0]));
            move_to(b, at);
            pump(b);
        }

        /// the reticle is true to the artwork and upright, at display scale 2 and at
        /// 1 with the page turned and mirrored: its long ticks stand as far from the aim as the
        /// page's bars 5 mm from it, and say 5; its curve has the size 8 as high as the page's
        /// capital of 8 points; and the target is seen as without it.
        #[test]
        fn the_reticle_is_true() {
            let turned = [
                ("view.turn.counterclockwise", json!({})),
                ("view.mirror", json!({})),
            ];
            for (display, commands) in [(2.0, &[][..]), (1.0, &turned[..])] {
                let what = format!("at display scale {display}");
                let on = ((700, 480), display);
                let (mut bench, _file) = on_reticle_page("reticle-r3", TAPE, on, 0.8, commands);
                let b = &mut bench;
                let shown = (b.shell.session().deeper(b.window)).expect("the box is open");
                let picture = b.harness.render();
                let surface = b.harness.get_widget(view::SURFACE);
                let corner = surface.inner().lens().expect("the box is drawn");
                let corner = surface.ctx().window_transform() * corner;
                let texts: Vec<(String, Point)> = (surface.inner().reticle())
                    .expect("a reticle")
                    .shown()
                    .into_iter()
                    .map(|(text, at)| (text.to_string(), at))
                    .collect();
                bare(b, true);
                let without = b.harness.render();

                // The middle of the aim's pixel, device pixels of the picture.
                let aim = [
                    (corner.x * display).round() + shown.aim[0],
                    (corner.y * display).round() + shown.aim[1],
                ];
                // How dark a pixel is, its place in logical pixels from the aim; the marks' blue and
                // the page's black have no red.
                let dark = |x: f64, y: f64| {
                    let [x, y] = [aim[0] + x * display, aim[1] + y * display];
                    255.0 - f64::from(picture.get_pixel(x as u32, y as u32).0[0])
                };
                // The pixels of a stretch and the middle of what is dark there.
                let pixels = |from: f64, to: f64| {
                    let [from, to] = [from, to].map(|at| (at * display).round() as i32);
                    (from..=to).map(move |at| f64::from(at) / display)
                };
                let middle = |from: f64, to: f64, dark: &dyn Fn(f64) -> f64| {
                    let (sum, all) = pixels(from, to).fold((0.0, 0.0), |(sum, all), at| {
                        (sum + at * dark(at), all + dark(at))
                    });
                    assert!(all > 100.0, "{what}: something dark from {from} to {to}");
                    sum / all
                };
                for (from, to) in [(36.0, 55.0), (-55.0, -36.0)] {
                    let tick = middle(from, to, &|x| dark(x, -5.5));
                    let bar = middle(from, to, &|x| dark(x, -40.0));
                    println!("{what}: the long tick at {tick:.2}, the bar at {bar:.2}");
                    assert!((tick - bar).abs() * display <= 1.0, "{what}: {tick}, {bar}");
                    let number = (texts.iter())
                        .find(|(_, at)| at.y < 0.0 && (at.x - tick).abs() < 0.5)
                        .map(|(text, _)| text.as_str());
                    assert_eq!(number, Some("5"), "{what}: {texts:?}");
                }
                if commands.is_empty() {
                    // Down the left stem, from under the curve; the curve at both sides of its mark.
                    let stem = -50.13;
                    let black = dark(stem, 44.0);
                    let stands: f64 = pixels(32.5, 44.0).map(|y| dark(stem, y) / black).sum();
                    let top = 44.0 + 0.5 / display - stands / display;
                    let curve = [-46.0, -40.0].map(|x| middle(29.5, 39.0, &|y| dark(x, y)));
                    let curve = (curve[0] + curve[1]) / 2.0;
                    println!("{what}: the capital's top at {top:.2}, the curve at {curve:.2}");
                    assert!((top - curve).abs() <= 1.0, "{what}: {top}, {curve}");
                    let eight = texts.iter().find(|(text, _)| text == "8").expect("the 8").1;
                    assert!((eight.x + 43.0).abs() < 0.5, "{what}: {eight}");
                    assert!((curve - eight.y - 5.5).abs() <= 0.5, "{what}: {eight}");
                }
                let mut seen = 0;
                for (x, y) in (0..49).map(|n| (n % 7 - 3, n / 7 - 3)) {
                    let [far_x, far_y] = [x, y].map(|v: i32| (f64::from(v.abs()) + 0.5) / display);
                    if y > 0 || far_x.hypot(far_y) > 3.0 {
                        continue;
                    }
                    let at = [aim[0] + f64::from(x), aim[1] + f64::from(y)].map(|v| v as u32);
                    let [with, without] = [&picture, &without].map(|p| *p.get_pixel(at[0], at[1]));
                    assert_eq!(with, without, "{what}: {x}, {y} from the aim");
                    seen += 1;
                }
                assert!(seen >= 10, "{what}: {seen} pixels around the aim");

                if display == 2.0 {
                    // Near the top of the zoom the lens shows 2 times, where 4 are set.
                    run(b, ZOOM_SET.as_str(), json!({ "scale": 16.0 }));
                    to_middle(b);
                    let shown = (b.shell.session().deeper(b.window)).expect("the box is open");
                    assert_eq!((shown.ppi, shown.times), (64 * 72, 2));
                    let half = 0.5 / 25.4 * f64::from(shown.ppi) / display;
                    let surface = b.harness.get_widget(view::SURFACE);
                    let texts = surface.inner().reticle().expect("a reticle").shown();
                    let held = (texts.iter())
                        .any(|(text, at)| *text == "0.5" && (at.x - half).abs() < 0.01);
                    assert!(held, "0.5 at {half}: {texts:?}");

                    // The lens stays open over two changes. The sight's, its numbers 8 high and
                    // then 9: the halves of the number and of the unit grow by as much, the 2.5
                    // between them does not.
                    let halves = |b: &Bench, unit: &str| {
                        let surface = b.harness.get_widget(view::SURFACE);
                        let texts = surface.inner().reticle().expect("a reticle").shown();
                        let shown = texts.iter().find(|(text, _)| *text == unit);
                        shown.expect("the unit").1.x - half - 2.5
                    };
                    let small = halves(b, "mm");
                    run(b, "app.deeper.reticle", json!({ "reticle": "crosshair" }));
                    let large = halves(b, "mm");
                    assert!((large / small - 9.0 / 8.0).abs() < 0.01, "{small}, {large}");
                    // The language's: the marks alone ask for the paint. The bench takes a language
                    // within a round, after the view: the frame around is drawn in Russian first,
                    // and the next round changes the unit's word alone.
                    bare(b, false);
                    run(b, "app.language", json!({ "language": "ru" }));
                    halves(b, "mm");
                    b.harness.render();
                    pump(b);
                    halves(b, "мм");
                    let after = b.harness.render();
                    bare(b, false);
                    assert!(after == b.harness.render(), "the surface painted anew");
                }
            }
        }

        /// what numbers do not tell: the texts can be read, nothing lies on another,
        /// the target is seen. In inches at 100 % the unit has a line of its own and the third
        /// chevron does not fit. At display scale 1 the ticks are sharp, one pixel wide.
        #[test]
        fn the_reticle_pictures() {
            let crosshair = || ("app.deeper.reticle", json!({ "reticle": "crosshair" }));
            let line = |upright: bool| ("gauge.show", json!({ "upright": upright }));
            let inches = || ("view.units", json!({ "unit": "in" }));
            // the page's rule at the aim would catch the gauge's upright line; with the
            // catch off the scene is drawn as before it.
            let free = || ("gauge.snap", json!({ "on": false }));
            for (name, tool, zoom, commands) in [
                ("reticle_1_chevron", TAPE, 0.8, vec![]),
                ("reticle_2_crosshair", TAPE, 0.8, vec![crosshair()]),
                (
                    "reticle_3_line",
                    GAUGE,
                    0.8,
                    vec![crosshair(), free(), line(true)],
                ),
                ("reticle_4_level", GAUGE, 0.8, vec![line(false)]),
                ("reticle_5_inches", TAPE, 1.0, vec![inches()]),
                (
                    "reticle_6_angle",
                    GAUGE,
                    0.8,
                    vec![("gauge.show", json!({ "angle": 24.0 }))],
                ),
            ] {
                let on = ((900, 600), 2.0);
                let (mut bench, _file) = on_reticle_page(name, tool, on, zoom, &commands);
                assert_render_snapshot!(bench.harness, name);
            }
            // the first at display scale 1, its ticks on whole device pixels.
            let name = "reticle_1_chevron_display_1";
            let (mut bench, _file) = on_reticle_page(name, TAPE, ((900, 600), 1.0), 0.8, &[]);
            assert_render_snapshot!(bench.harness, name);
        }





        #[test]
        #[ignore = "a timing, run in a release build"]
        fn deeper_move_time() {
            const MOVES: usize = 200;
            let ms = |time: f64| time * 1000.0;
            let file = File::new("deeper-time", &three_pages());
            let mut bench = bench_at(Arc::new(Stub), (1200, 750), 2.0, &[]);
            let b = &mut bench;
            open(b, &file);
            run(b, TOOL_PICK.as_str(), json!({ "id": TAPE }));
            run(b, ZOOM_SET.as_str(), json!({ "scale": 0.8 }));
            let held = |on: bool| Mods {
                alt: on,
                ..Mods::NONE
            };
            // Aslant over the page, 1.6 pixels a move: the box leaves its cells now and then.
            let at = |b: &Bench, n: usize| {
                let [x, y] = surface_of(b, [15.0, 15.0]);
                on_window(b, [x + n as f64, y - 1.3 * n as f64])
            };
            // The driver's round after the input: the frame's data, layout, paint.
            let round = |b: &mut Bench| {
                let shown = b.shell.shown(b.window);
                view::refresh(&mut b.harness, &shown, b.shell.texts());
                let data = data(b);
                refresh(&mut b.harness, b.shell.texts(), &data, &mut b.state);
                let _ = b.harness.redraw();
                shown.deeper.map(|shown| shown.pictures)
            };
            let (mut pictures, mut times) = (0, [Vec::new(), Vec::new()]);
            let mut came = Vec::new();
            for n in 1..=MOVES {
                for on in [n % 2 == 0, n % 2 == 1] {
                    let from = at(b, n - 1);
                    move_to(b, from);
                    b.shell.modifiers(b.window, held(on));
                    pump(b);
                    let _ = b.harness.redraw();
                    let to = at(b, n);
                    let start = Instant::now();
                    move_to(b, to);
                    while let Some((action, widget)) = b.harness.pop_action_erased() {
                        if let Some(input) = input_of(&b.state, widget, action) {
                            b.shell.input(b.window, input);
                        }
                    }
                    b.shell.poll();
                    b.shell.aimed(b.window);
                    let shown = round(b);
                    times[usize::from(on)].push(ms(start.elapsed().as_secs_f64()));
                    assert_eq!(shown.is_some(), on, "move {n}");
                    let surface = b.harness.get_widget(view::SURFACE);
                    assert_eq!(surface.inner().lens().is_some(), on, "drawn, move {n}");
                    pictures += shown.as_ref().map_or(0, Vec::len);
                    // The pictures of new cells come in a round of their own, after their job.
                    b.shell.settle();
                    let start = Instant::now();
                    if round(b) != shown {
                        came.push(ms(start.elapsed().as_secs_f64()));
                    }
                }
            }
            let [without, with] = &times;
            let more: Vec<f64> = with.iter().zip(without).map(|(a, b)| a - b).collect();
            let [median, p95] = [50, 95].map(|share| {
                move |times: &[f64]| {
                    let mut times = times.to_vec();
                    times.sort_by(f64::total_cmp);
                    times[(times.len() * share).div_ceil(100) - 1]
                }
            });
            let rows = [
                ("without", without),
                ("with", with),
                ("more", &more),
                ("new pictures", &came),
            ];
            for (what, times) in rows {
                println!(
                    "{what}: median {:.3} ms, p95 {:.3} ms of {}",
                    median(times),
                    p95(times),
                    times.len()
                );
            }
            println!(
                "{:.1} pictures of the box a move",
                pictures as f64 / MOVES as f64
            );
            assert!(p95(&more) <= 1.0, "limit 1");
        }

        /// The deeper zoom by the Tape Measure's second end at 80 %: a line in progress, its end at
        /// the corner of two squares.
        #[test]
        fn the_deeper_zoom_picture() {
            let file = File::in_folder(
                "deeper-w1",
                "inks",
                &ifpdf_view_document::testing::inks_pdf(),
            );
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let b = &mut bench;
            open(b, &file);
            run(b, ZOOM_SET.as_str(), json!({ "scale": 0.8 }));
            run(b, TOOL_PICK.as_str(), json!({ "id": TAPE }));
            run(b, "tool.deeper", json!({ "on": true }));
            let from = on_window(b, surface_of(b, [10.0, 145.9]));
            press(b, PointerButton::Primary, from);
            release(b, PointerButton::Primary);
            let to = on_window(b, surface_of(b, [83.26, 93.4]));
            move_to(b, to);
            pump(b);
            assert_render_snapshot!(b.harness, "tape_2_deeper");
        }

        /// The Tape Measure's ends snapped: a line in progress from the
        /// crossing of the crease and an upright line, its moving end with Shift on the second one,
        /// 40 mm on; the pointer beside it.
        #[test]
        fn the_snapped_tape_picture() {
            use ifpdf_view_document::testing::{SNAPS_CREASE, SNAPS_UPRIGHT};
            let pdf = ifpdf_view_document::testing::snaps_pdf();
            let file = File::in_folder("tape-snapped", "snaps", &pdf);
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let b = &mut bench;
            open(b, &file);
            run(b, ZOOM_SET.as_str(), json!({ "scale": 3.0 }));
            run(b, TOOL_PICK.as_str(), json!({ "id": TAPE }));
            run(b, "tape.show", json!({ "sizes": true }));
            let ([one, two], _) = SNAPS_UPRIGHT;
            let beside = |b: &Bench, x: f64, by: [f64; 2]| {
                on_window(b, surface_of(b, [x, SNAPS_CREASE.1])) + Vec2::new(by[0], by[1])
            };
            let from = beside(b, one, [3.0, -4.0]);
            move_to(b, from);
            press(b, PointerButton::Primary, from);
            release(b, PointerButton::Primary);
            let to = beside(b, two, [-4.0, 5.0]);
            let surface = b.harness.get_widget(view::SURFACE).ctx().window_transform();
            let to = surface.inverse() * to;
            mouse(b, PointerKind::Move, false, [to.x, to.y], true);
            let said = labels(b, view::SURFACE);
            for line in ["Distance 40.00 mm", "Angle 0.00°"] {
                assert!(said.iter().any(|label| label == line), "{said:?}");
            }
            assert_render_snapshot!(b.harness, "tape_3_snapped");
        }


        fn reset(bench: &mut Bench) {
            run(bench, ZOOM_FIT.as_str(), json!({}));
            ran(bench);
        }

        fn rect_of(from: [f64; 2], to: [f64; 2]) -> Value {
            json!({
                "left": from[0].min(to[0]),
                "top": from[1].min(to[1]),
                "right": from[0].max(to[0]),
                "bottom": from[1].max(to[1]),
            })
        }

        /// The one invocation run is `want`, its numbers equal to 1e-9: `rect_of`'s corners come
        /// by the page's device matrix and the window's offset, whose sums differ from the
        /// tool's own in the last bits once the matrix's translation is no whole number.
        fn assert_ran_one(got: Vec<Invocation>, want: &Invocation, case: &str) {
            fn near(a: &Value, b: &Value) -> bool {
                match (a, b) {
                    (Value::Number(a), Value::Number(b)) => {
                        matches!((a.as_f64(), b.as_f64()), (Some(a), Some(b)) if (a - b).abs() <= 1e-9)
                    }
                    (Value::Object(a), Value::Object(b)) => {
                        a.len() == b.len()
                            && a.iter()
                                .all(|(key, a)| b.get(key).is_some_and(|b| near(a, b)))
                    }
                    _ => a == b,
                }
            }
            assert_eq!(got.len(), 1, "{case}: {got:?}");
            assert_eq!(got[0].id, want.id, "{case}");
            assert!(
                near(&got[0].settings, &want.settings),
                "{case}: {:?} is not {:?}",
                got[0],
                want
            );
        }

        /// the edges of the routing, the Magnifier picked at Fit, the Tape Measure where
        /// named.
        #[test]
        fn the_lent_hands_edges() {
            let (primary, middle, right) = (
                PointerButton::Primary,
                PointerButton::Auxiliary,
                PointerButton::Secondary,
            );
            let (mut bench, _file) = picked("lent-h2", MAGNIFIER);
            let b = &mut bench;
            let p = surface_of(b, MAGENTA);
            let from = on_window(b, p);
            let at = |dx: f64, dy: f64| [p[0] + dx, p[1] + dy];

            // 1. Space down mid-drag leaves the drag to the Magnifier.
            press(b, primary, from);
            glide(b, 60.0, 0.0);
            space(b, true);
            glide(b, 60.0, 0.0);
            release(b, primary);
            let zoom = invocation("view.zoom.rect", rect_of(p, at(120.0, 0.0)));
            assert_ran_one(ran(b), &zoom, "1");
            drag_with(b, primary, from, (50.0, 30.0));
            pans(&ran(b));
            space(b, false);
            reset(b);

            // 2. Space up mid-drag leaves the drag to the Hand.
            space(b, true);
            press(b, primary, from);
            glide(b, 30.0, 20.0);
            space(b, false);
            glide(b, 30.0, 20.0);
            release(b, primary);
            assert_eq!(pans(&ran(b)), (60.0, 40.0), "2");
            drag_with(b, primary, from, (50.0, 30.0));
            only(&ran(b), "view.zoom.rect");
            reset(b);

            // 3. Key repeats change nothing.
            space(b, true);
            press(b, primary, from);
            glide(b, 30.0, 0.0);
            for _ in 0..3 {
                key_event(b, Code::Space, Modifiers::empty(), KeyState::Down, true);
            }
            glide(b, 30.0, 0.0);
            release(b, primary);
            space(b, false);
            assert_eq!(pans(&ran(b)), (60.0, 0.0), "3");

            // 4. The focus lost ends the hold.
            space(b, true);
            b.shell.focus_lost(b.window);
            drag_with(b, primary, from, (50.0, 30.0));
            only(&ran(b), "view.zoom.rect");
            reset(b);

            // 5. The focus lost ends the Hand's drag.
            space(b, true);
            press(b, primary, from);
            glide(b, 30.0, 0.0);
            ran(b);
            b.shell.focus_lost(b.window);
            glide(b, 30.0, 0.0);
            release(b, primary);
            assert_eq!(ran(b), [], "5: no pan after the focus loss");
            drag_with(b, primary, on_window(b, at(0.0, 60.0)), (50.0, 30.0));
            only(&ran(b), "view.zoom.rect");
            reset(b);
            space(b, false);
            drag_with(b, primary, from, (50.0, 30.0));
            only(&ran(b), "view.zoom.rect");
            reset(b);

            // 6. No hold while the color picker is open.
            let swatch = swatch_of(b, "PANTONE 485 C");
            click(b, swatch);
            assert!(data(b).picker.is_some(), "the picker is open");
            // A part of the picker that takes no Space has the focus: Space reaches the root.
            b.harness.clear_focus();
            space(b, true);
            in_picker(b, CANCEL.0, CANCEL.1);
            assert!(data(b).picker.is_none(), "the picker is closed");
            ran(b);
            drag_with(b, primary, from, (50.0, 30.0));
            only(&ran(b), "view.zoom.rect");
            space(b, false);
            reset(b);

            // 7. The primary during a middle drag is dropped.
            press(b, middle, from);
            glide(b, 40.0, 0.0);
            b.harness.mouse_button_press(Some(primary));
            glide(b, 40.0, 0.0);
            release(b, primary);
            glide(b, 40.0, 0.0);
            release(b, middle);
            assert_eq!(pans(&ran(b)), (120.0, 0.0), "7");

            // 8. The middle during a tool's drag is dropped.
            press(b, primary, from);
            glide(b, 40.0, 0.0);
            b.harness.mouse_button_press(Some(middle));
            glide(b, 40.0, 0.0);
            release(b, middle);
            release(b, primary);
            let zoom = invocation("view.zoom.rect", rect_of(p, at(80.0, 0.0)));
            assert_ran_one(ran(b), &zoom, "8");
            reset(b);

            // 12. A middle release lost over the side panel ends the Hand's drag.
            press(b, middle, from);
            glide(b, 40.0, 0.0);
            b.harness.mouse_button_press(Some(primary));
            release(b, primary);
            move_to(b, Point::new(1000.0, 400.0));
            release(b, middle);
            ran(b);
            move_to(b, from);
            glide(b, 40.0, 0.0);
            assert_eq!(ran(b), [], "12: no pan after the middle release");
            drag_with(b, primary, from, (50.0, 30.0));
            only(&ran(b), "view.zoom.rect");
            reset(b);

            // 13. Masonry's cancel at a focus change drops the drag.
            press(b, primary, from);
            glide(b, 50.0, 30.0);
            assert!(!b.shell.shown(b.window).overlay.is_empty(), "the rectangle");
            b.harness
                .process_text_event(TextEvent::WindowFocusChange(false));
            pump(b);
            assert_eq!(b.shell.shown(b.window).overlay, [], "13: dropped");
            release(b, primary);
            assert_eq!(ran(b), [], "13: the release runs nothing");

            // The Tape Measure.
            run(b, TOOL_PICK.as_str(), json!({ "id": TAPE }));
            ran(b);

            // 9. The tape's own right press cancels its drag.
            press(b, primary, from);
            glide(b, 40.0, 0.0);
            press(b, right, on_window(b, at(40.0, 0.0)));
            release(b, right);
            release(b, primary);
            assert_eq!(ran(b), [], "9: no tape.set");

            // Masonry's cancel at a focus change drops the tape's drag; the next one sets a line.
            let line = |b: &Bench| {
                b.shell
                    .shown(b.window)
                    .overlay
                    .iter()
                    .any(|mark| matches!(mark.shape, ifpdf_view_commands::Shape::Line(..)))
            };
            press(b, primary, from);
            glide(b, 40.0, 0.0);
            assert!(line(b), "the line in progress");
            b.harness
                .process_text_event(TextEvent::WindowFocusChange(false));
            pump(b);
            assert!(!line(b), "the focus lost: dropped");
            release(b, primary);
            assert_eq!(ran(b), [], "the focus lost: no tape.set");
            drag_with(b, primary, from, (40.0, 0.0));
            only(&ran(b), "tape.set");
            run(b, "tape.clear", json!({}));
            ran(b);

            // 10. The right button is the tape's under Space too: it cancels the line.
            press(b, primary, from);
            release(b, primary);
            glide(b, 40.0, 0.0);
            assert!(line(b), "10: the line in progress follows");
            space(b, true);
            press(b, right, on_window(b, at(40.0, 0.0)));
            release(b, right);
            space(b, false);
            assert!(!line(b), "10: no line in progress");
            assert_eq!(ran(b), [], "10: nothing ran");

            // 11. A right press near a held end starts the tape's press: it moves the end.
            let user = |b: &Bench, at: [f64; 2]| {
                let view = b.shell.session().view(b.window).expect("a view");
                view.user_point(at).expect("on the page")
            };
            let (a, z) = (user(b, p), user(b, at(100.0, 0.0)));
            let set = json!({ "page": 1, "from_x": a.x, "from_y": a.y, "to_x": z.x, "to_y": z.y });
            run(b, "tape.set", set);
            ran(b);
            press(b, right, on_window(b, at(103.0, 0.0)));
            glide(b, 0.0, 50.0);
            release(b, right);
            let moved = user(b, at(103.0, 50.0));
            let runs = ran(b);
            only(&runs, "tape.set");
            let s = &runs[0].settings;
            let got = |key: &str| s[key].as_f64().expect("a number");
            assert!((got("from_x") - a.x).abs() < 1e-9 && (got("from_y") - a.y).abs() < 1e-9);
            assert!((got("to_x") - moved.x).abs() < 1e-6, "11: {s}");
            assert!((got("to_y") - moved.y).abs() < 1e-6, "11: {s}");
            run(b, "tape.clear", json!({}));

            // 14. A tool's key mid-press picks nothing.
            press(b, primary, from);
            glide(b, 40.0, 0.0);
            key_event(b, Code::KeyZ, Modifiers::empty(), KeyState::Down, false);
            key_event(b, Code::KeyZ, Modifiers::empty(), KeyState::Up, false);
            release(b, primary);
            let runs = ran(b);
            assert_eq!(ids(&runs).last(), Some(&"tape.set"), "14: {runs:?}");
            assert!(!ids(&runs).contains(&TOOL_PICK.as_str()), "14: {runs:?}");
            assert_eq!(current(b).as_deref(), Some(TAPE));
        }

        /// The left button pressed before the right one is up: the
        /// press is the left one's if the tool takes it, so its release holds what it read and
        /// nothing follows the pointer after; one the tool ignores leaves the right one its own.
        #[test]
        fn a_left_press_before_the_right_release() {
            let (left, right) = (PointerButton::Primary, PointerButton::Secondary);
            let (mut bench, _file) = picked("two-buttons", METER);
            let b = &mut bench;
            let from = on_window(b, surface_of(b, MAGENTA));
            for (mode, holds) in [("points", "meter.point"), ("area", "meter.area")] {
                run(b, "meter.mode", json!({ "mode": mode }));
                drag_with(b, left, from, (40.0, 30.0));
                ran(b);
                press(b, right, from);
                press(b, left, from);
                release(b, right);
                glide(b, 40.0, 30.0);
                release(b, left);
                let runs = ran(b);
                assert_eq!(ids(&runs).first(), Some(&"meter.clear"), "{mode}: {runs:?}");
                assert_eq!(ids(&runs).last(), Some(&holds), "{mode}: {runs:?}");
                glide(b, 10.0, 10.0);
                assert_eq!(ran(b), [], "{mode}: no button is down");
            }

            run(b, TOOL_PICK.as_str(), json!({ "id": MAGNIFIER }));
            ran(b);
            press(b, right, from);
            press(b, left, from);
            release(b, left);
            release(b, right);
            only(&ran(b), "view.zoom.set");
        }

        /// The first end `p` shown: the line in progress from it (the tape picked) or its handle
        /// centered on its place (set aside).
        fn first_end_shown(bench: &Bench, p: PagePoint) -> bool {
            let at = {
                let view = bench.shell.session().view(bench.window).expect("a view");
                view.shown_point(p.x, p.y)
                    .and_then(|shown| view.area_point(shown))
                    .expect("on the page")
            };
            bench
                .shell
                .shown(bench.window)
                .overlay
                .iter()
                .any(|mark| match mark {
                    Mark {
                        space: Space::Page(1),
                        shape: Shape::Line(from, _),
                        ..
                    } => *from == [p.x, p.y],
                    Mark {
                        space: Space::Surface,
                        shape:
                            Shape::Rectangle {
                                left,
                                bottom,
                                right,
                                top,
                            },
                        style: Style::Measure,
                    } => {
                        ((left + right) / 2.0 - at[0]).abs() < 1e-6
                            && ((top + bottom) / 2.0 - at[1]).abs() < 1e-6
                    }
                    _ => false,
                })
        }


        #[test]
        fn a_tape_line_across_the_hand_and_the_magnifier() {
            for by_space in [true, false] {
                let (mut bench, _file) = inks_in("lent-h3");
                let b = &mut bench;
                let fit = place(b).1;
                let die = surface_of(b, DIE_CUT);
                let settings = json!({ "scale": 2.0 * fit, "at": { "x": die[0], "y": die[1] } });
                run(b, ZOOM_SET.as_str(), settings);
                run(b, TOOL_PICK.as_str(), json!({ "id": TAPE }));
                // The second click is on the overprinting square's left side: the pointer's own is meant.
                run(b, "tape.snap", json!({ "on": false }));
                let die = surface_of(b, DIE_CUT);
                let first = {
                    let view = b.shell.session().view(b.window).expect("a view");
                    view.user_point(die).expect("on the page")
                };
                press(b, PointerButton::Primary, on_window(b, die));
                release(b, PointerButton::Primary);
                ran(b);
                let from = on_window(b, [die[0] + 200.0, die[1] + 100.0]);
                if by_space {
                    space(b, true);
                    drag_with(b, PointerButton::Primary, from, (-150.0, 0.0));
                    space(b, false);
                } else {
                    drag_with(b, PointerButton::Auxiliary, from, (-150.0, 0.0));
                }
                assert!(first_end_shown(b, first), "after the pan");
                key_event(b, Code::KeyZ, Modifiers::empty(), KeyState::Down, false);
                key_event(b, Code::KeyZ, Modifiers::empty(), KeyState::Up, false);
                assert!(first_end_shown(b, first), "after Z");
                let pantone = surface_of(b, PANTONE);
                let corner = on_window(b, [pantone[0] - 100.0, pantone[1] - 100.0]);
                drag_with(b, PointerButton::Primary, corner, (200.0, 200.0));
                assert!(first_end_shown(b, first), "after the zoom to the rectangle");
                let pantone = surface_of(b, PANTONE);
                press_at(b, on_window(b, pantone), PointerButton::Secondary, false);
                assert!(first_end_shown(b, first), "after the right click");
                run(b, TOOL_PICK.as_str(), json!({ "id": TAPE }));
                let pantone = surface_of(b, PANTONE);
                let second = {
                    let view = b.shell.session().view(b.window).expect("a view");
                    view.user_point(pantone).expect("on the page")
                };
                press(b, PointerButton::Primary, on_window(b, pantone));
                release(b, PointerButton::Primary);
                let runs = ran(b);
                let list = ids(&runs);
                let n = list.iter().take_while(|id| **id == "view.pan").count();
                assert!(n > 0, "{list:?}");
                assert_eq!(
                    list[n..],
                    [
                        TOOL_PICK.as_str(),
                        "view.zoom.rect",
                        "view.zoom.set",
                        TOOL_PICK.as_str(),
                        "tape.set"
                    ],
                    "space: {by_space}"
                );
                let s = &runs.last().expect("tape.set").settings;
                let got = |key: &str| s[key].as_f64().expect("a number");
                assert!((got("from_x") - first.x).abs() < 1e-9, "{s}");
                assert!((got("from_y") - first.y).abs() < 1e-9, "{s}");
                assert!((got("to_x") - second.x).abs() < 1e-6, "{s}");
                assert!((got("to_y") - second.y).abs() < 1e-6, "{s}");
                let pantone_user = [PANTONE[0], PANTONE[1]];
                assert!((second.x - pantone_user[0]).abs() < 1e-6, "{second:?}");
                assert!((second.y - pantone_user[1]).abs() < 1e-6, "{second:?}");
            }
        }

        /// the Magnifier's drag held from (60, 290) to (440, 440):
        /// the tinted rectangle with its stroke on whole pixels, the pressed button, the
        /// Magnifier's and the eyedropper's icons, the hint.
        #[test]
        fn the_magnifiers_drag_picture() {
            let (mut bench, _file) = picked("lent-w1", MAGNIFIER);
            let b = &mut bench;
            press(b, PointerButton::Primary, Point::new(60.0, 290.0));
            move_to(b, Point::new(250.0, 365.0));
            move_to(b, Point::new(440.0, 440.0));
            pump(b);
            let image = b.harness.render();
            let rgb = |x: u32| {
                let [r, g, b, _] = image.get_pixel(x, 365).0;
                [r, g, b]
            };
            assert_eq!(rgb(60), [0, 102, 204], "the blue on the left edge's column");
            assert_eq!(rgb(59), [255, 255, 255], "white outside it");
            assert_eq!(rgb(61), [255, 255, 255], "white inside it");
            assert_render_snapshot!(b.harness, "magnifier_1_drag");
        }

        /// The window's scene as the renderer gets it passes the library's validation.
        fn accepted(bench: &mut Bench, what: &str) {
            let (plan, _) = bench.harness.redraw();
            let (width, height) = (1200, 750);
            let scene = crate::renderer::composed(&plan, Color::BLACK, 1.0, width, height);
            scene
                .validate()
                .unwrap_or_else(|error| panic!("{what}: {error}"));
        }

        /// A frame dragged straight across or straight down, the Magnifier's and the
        /// Navigator's, leaves a scene the renderer takes.
        #[test]
        fn a_flat_frame_is_drawn() {
            let (mut bench, _file) = picked("lent-flat", MAGNIFIER);
            let b = &mut bench;
            let from = Point::new(300.0, 300.0);
            for (what, to) in [("across", (100.0, 0.0)), ("down", (0.0, 100.0))] {
                press(b, PointerButton::Primary, from);
                glide(b, to.0, to.1);
                accepted(b, what);
                release(b, PointerButton::Primary);
                run(b, ZOOM_FIT.as_str(), json!({}));
                pump(b);
            }
            let (mut bench, _file) = inks_bench(1200, 750);
            let b = &mut bench;
            run(b, ZOOM_SET.as_str(), json!({ "scale": 64.0 }));
            let box_ = rect(b, navigator(b)[0]);
            let corner = box_.center() + Vec2::new(-10.0, 10.0);
            for (what, to) in [("across", (30.0, 0.0)), ("down", (0.0, 20.0))] {
                press(b, PointerButton::Primary, corner);
                glide(b, to.0, to.1);
                accepted(b, &format!("the Navigator {what}"));
                release(b, PointerButton::Primary);
                run(b, ZOOM_SET.as_str(), json!({ "scale": 64.0 }));
                pump(b);
            }
        }

        /// The pointer over the surface: the system's icon, or for the marker our picture's
        /// shape as the shell shows it.
        fn shown_pointer(bench: &Bench) -> String {
            let icon = bench.harness.cursor_icon();
            match (icon, bench.shell.shown(bench.window).look) {
                (CursorIcon::Cell, Look::Ours(shape)) => format!("{shape:?}"),
                (CursorIcon::Cell, look) => format!("the marker with {look:?}"),
                (icon, _) => format!("{icon:?}"),
            }
        }

        /// A tool of an extension that declares the cross.
        struct Crossed;

        impl Tool for Crossed {
            fn spec(&self) -> ToolSpec {
                ToolSpec {
                    id: "test.crossed",
                    chord: None,
                    icon: Icon("M5 5H19V19H5Z"),
                    toolbar: None,
                    shape: PointerShape::Cross,
                }
            }

            fn pointer(&mut self, _: &mut ToolContext<'_>, _: &PointerEvent) -> Reply {
                Reply::Ignored
            }
        }

        struct Crossing;

        impl Extension for Crossing {
            fn name(&self) -> &'static str {
                "crossing"
            }

            fn register(&self, r: &mut Registrar) -> Result<(), Error> {
                r.tool(Box::new(|| Box::new(Crossed)))?;
                r.texts(Language::ENGLISH, "tool-test-crossed = Crossed\n")
            }
        }

        /// the pointer per tool, the lent Hand's, and their changes with no pointer move.
        #[test]
        fn the_pointers() {
            let (primary, middle, right) = (
                PointerButton::Primary,
                PointerButton::Auxiliary,
                PointerButton::Secondary,
            );
            let (mut bench, _file) = picked("lent-p1", HAND);
            let b = &mut bench;
            let p = surface_of(b, MAGENTA);
            let from = on_window(b, p);
            let at = |dx: f64, dy: f64| [p[0] + dx, p[1] + dy];
            move_to(b, from);
            pump(b);
            let is = |b: &Bench, expected: &str, case: &str| {
                assert_eq!(shown_pointer(b), expected, "{case}");
            };
            is(b, "Grab", "the Hand");
            press(b, primary, from);
            glide(b, 20.0, 0.0);
            is(b, "Grabbing", "the Hand's drag");
            release(b, primary);
            is(b, "Grab", "the Hand after its drag");

            let pick = |b: &mut Bench, id: &str| {
                run(b, TOOL_PICK.as_str(), json!({ "id": id }));
            };
            pick(b, MAGNIFIER);
            is(b, "Lens", "the Magnifier");
            space(b, true);
            is(b, "Grab", "Space down, no pointer event");
            space(b, false);
            is(b, "Lens", "Space up");
            press(b, primary, from);
            glide(b, 30.0, 20.0);
            is(b, "Lens", "the Magnifier's drag");
            release(b, primary);
            reset(b);
            press(b, right, from);
            is(b, "Lens", "the Magnifier's right press");
            release(b, right);
            reset(b);
            space(b, true);
            is(b, "Grab", "the lent Hand");
            press(b, primary, from);
            is(b, "Grabbing", "the lent Hand's press");
            release(b, primary);
            is(b, "Grab", "the lent Hand's release");
            space(b, false);
            is(b, "Lens", "the Magnifier again");
            press(b, primary, from);
            space(b, true);
            is(b, "Lens", "a Magnifier press, then Space");
            release(b, primary);
            is(b, "Grab", "its release under Space");
            space(b, false);
            reset(b);

            pick(b, METER);
            is(b, "Eyedropper", "the Ink Meter");
            run(b, "meter.mode", json!({ "mode": "area" }));
            is(b, "EyedropperArea", "the Ink Meter reading an area");
            run(b, "meter.mode", json!({ "mode": "points" }));
            is(b, "Eyedropper", "points again");

            pick(b, TAPE);
            is(b, "Crosshair", "the Tape Measure");
            let user = |b: &Bench, at: [f64; 2]| {
                let view = b.shell.session().view(b.window).expect("a view");
                view.user_point(at).expect("on the page")
            };
            let (a, z) = (user(b, p), user(b, at(100.0, 0.0)));
            let set = json!({ "page": 1, "from_x": a.x, "from_y": a.y, "to_x": z.x, "to_y": z.y });
            run(b, "tape.set", set);
            move_to(b, on_window(b, at(103.0, 0.0)));
            pump(b);
            is(b, "Move", "3 px from a held end");
            move_to(b, on_window(b, at(120.0, 0.0)));
            pump(b);
            is(b, "Crosshair", "20 px from it");
            let halfway = on_window(b, at(50.0, 0.0));
            move_to(b, halfway);
            pump(b);
            is(b, "Crosshair", "over the held line");
            press(b, PointerButton::Secondary, halfway);
            glide(b, 0.0, 30.0);
            is(b, "Move", "the held line carried by the right button");
            release(b, PointerButton::Secondary);
            is(b, "Crosshair", "over the line put");
            run(b, "tape.clear", json!({}));
            let start = on_window(b, at(0.0, 60.0));
            press(b, primary, start);
            release(b, primary);
            glide(b, 40.0, 0.0);
            is(b, "Crosshair", "a line in progress");
            move_to(b, start + (3.0, 0.0));
            pump(b);
            is(b, "Move", "3 px from the first end");
            named(b, NamedKey::Escape);
            press(b, middle, from);
            glide(b, 20.0, 0.0);
            is(b, "Grabbing", "the tape's middle drag");
            release(b, middle);
            is(b, "Crosshair", "after it");

            let (mut bench, _file) = {
                let file = File::in_folder(
                    "lent-p1-crossing",
                    "inks",
                    &ifpdf_view_document::testing::inks_pdf(),
                );
                let mut bench = bench_with(Arc::new(Stub), 1200, 750, &[&Crossing]);
                open(&mut bench, &file);
                (bench, file)
            };
            let b = &mut bench;
            run(b, TOOL_PICK.as_str(), json!({ "id": "test.crossed" }));
            let from = on_window(b, surface_of(b, MAGENTA));
            move_to(b, from);
            pump(b);
            is(b, "Crosshair", "an extension's declared cross");
        }
    }

    /// the window without a graphics card shows the stored pictures' own
    /// pixels, also after it grows: one renderer draws every size. and at
    /// a scale of 125 %, the ink's box open in a layer of its own.
    #[test]
    fn the_processor_draws_the_stored_picture() {
        let mut processor = Processor::default();
        let file = File::new("processor", &three_pages());
        let mut same = |bench: &mut Bench, scale: f64| {
            let stored = bench.harness.render();
            let (width, height) = stored.dimensions();
            let (plan, _) = bench.harness.redraw();
            let base = TestHarnessParams::DEFAULT_BACKGROUND_COLOR;
            let mut scene = composed(&plan, base, scale, width, height);
            let drawn = processor
                .draw(&mut scene, width, height)
                .expect("the frame is drawn");
            assert!(
                drawn == stored.as_raw().as_slice(),
                "{width} × {height} at {scale}: the pixels differ"
            );
            ((width, height), plan.layers.len())
        };
        for (width, height) in [(720, 480), (1200, 750)] {
            let mut bench = bench(Arc::new(Stub), width, height);
            open(&mut bench, &file);
            assert_eq!(same(&mut bench, 1.0).0, (width, height));
        }
        let inks = File::new("processor-inks", &ifpdf_view_document::testing::inks_pdf());
        let mut bench = bench_at(Arc::new(Stub), (960, 600), 1.25, &[]);
        open(&mut bench, &inks);
        let picker = PickerInput::Open {
            ink: "Cyan".to_string(),
            top: 100.0,
        };
        bench.shell.input(bench.window, Input::Picker(picker));
        pump(&mut bench);
        assert!(bench.state.picker.widget().is_some(), "the box is open");
        let (size, layers) = same(&mut bench, 1.25);
        assert_eq!(size, (1200, 750));
        assert!(layers > 1, "the box has a layer of its own");
    }

    /// what a window drawn past the toolkit takes for news, by the same
    /// redraws. For its assistive programs: the first tree and a changed text, not a redraw that
    /// changes nothing nor a pan, which only repaints the surface. For the window itself: a
    /// redraw that changes nothing repeats the frame before it, a pan and a changed text do not;
    /// asked again about one shown frame, it repeats nothing: the window may have lost it. What
    /// is kept after the widgets gone are forgotten is the tree as it describes itself anew.
    #[test]
    fn a_redraw_tells_only_what_is_new() {
        let file = File::new("news", &three_pages());
        let mut bench = bench(Arc::new(Stub), 1200, 750);
        open(&mut bench, &file);
        run(&mut bench, ZOOM_SET.as_str(), json!({ "scale": 2.0 }));
        let (mut told, mut echo) = (Told::default(), Echo::default());
        // Whether the window has something to tell, and whether its frame only repeats.
        let mut redraw = |bench: &mut Bench| {
            let (plan, update) = bench.harness.redraw();
            let base = TestHarnessParams::DEFAULT_BACKGROUND_COLOR;
            let frame = Frame {
                scene: composed(&plan, base, 1.0, 1200, 750),
                width: 1200,
                height: 750,
                scale: 1.0,
            };
            let repeats = echo.repeats(&frame);
            assert!(!echo.repeats(&frame), "asked twice about one shown frame");
            echo.shown(frame);
            (told.untold(update), repeats)
        };
        assert_eq!(redraw(&mut bench), (true, false), "the first");
        assert_eq!(redraw(&mut bench), (false, true), "nothing changed");
        let paints = |bench: &Bench| {
            let surface = bench.harness.get_widget(crate::view::SURFACE);
            surface.inner().paints()
        };
        let before = paints(&bench);
        run(&mut bench, "view.pan", json!({ "dx": 0.0, "dy": -10.0 }));
        assert_eq!(redraw(&mut bench), (false, false), "a pan");
        assert_eq!(paints(&bench), before + 1, "the pan repainted the surface");
        run(&mut bench, PAGE_GO.as_str(), json!({ "page": 2 }));
        assert!(data(&bench).status.contains("Page 2 of 3"));
        assert_eq!(redraw(&mut bench), (true, false), "another text");

        told.forget_gone();
        (bench.harness).process_window_event(WindowEvent::EnableAccessTree);
        let (_, whole) = bench.harness.redraw();
        assert_eq!(told.len(), whole.nodes.len(), "only what is gone is gone");
        assert!(!told.untold(whole), "the tree as it is");
    }

    /// the surface paints only for what changed: none for a round of the
    /// driver, a wake with no result and moves over the gray beside the page; one for a pan, and
    /// one where it moves in the window and keeps its size, the center at its least width.
    #[test]
    fn a_round_that_changes_nothing_paints_nothing() {
        /// The surface's paints so far, after a frame.
        fn paints(bench: &mut Bench) -> u64 {
            let _ = bench.harness.render();
            let surface = bench.harness.get_widget(crate::view::SURFACE);
            surface.inner().paints()
        }
        let file = File::new("rounds", &three_pages());
        let settled = |width: u32, height: u32| {
            let mut bench = bench(Arc::new(Stub), width, height);
            open(&mut bench, &file);
            // Taller than the area and, in the wide window, narrower.
            run(&mut bench, ZOOM_SET.as_str(), json!({ "scale": 2.0 }));
            let hand = json!({ "id": ifpdf_view_commands::HAND });
            run(&mut bench, TOOL_PICK.as_str(), hand);
            bench
        };

        let mut bench = settled(1200, 750);
        let first = paints(&mut bench);
        pump(&mut bench);
        assert_eq!(paints(&mut bench), first, "the driver's round alone");
        bench.shell.poll();
        pump(&mut bench);
        assert_eq!(paints(&mut bench), first, "a wake with no result");
        let surface = rect(&bench, bench.harness.get_widget(crate::view::SURFACE).id());
        let view = bench.shell.session().view(bench.window).expect("a view");
        assert!(view.origin()[0] > 40.0, "gray beside the page");
        for step in 1..=5 {
            let at = surface.origin() + (4.0 * f64::from(step), 100.0);
            bench.harness.mouse_move(at);
            pump(&mut bench);
            assert_eq!(paints(&mut bench), first, "a move over the gray");
        }
        run(&mut bench, "view.pan", json!({ "dx": 0.0, "dy": -10.0 }));
        assert_eq!(paints(&mut bench), first + 1, "a pan");

        // nor does any widget ask for a frame for moves over the page with
        // no button held, whatever the tool; the first move may, for the pointer has come. The
        // gauge alone draws a line under the pointer: one frame a move, no more.
        let center = surface.center();
        for tool in bench.shell.session().tools().to_vec() {
            run(&mut bench, TOOL_PICK.as_str(), json!({ "id": tool }));
            bench.harness.mouse_move(center);
            pump(&mut bench);
            // The scroll bars' fade, begun with the window, runs out.
            for _ in 0..20 {
                bench.harness.animate_ms(100);
            }
            let first = paints(&mut bench);
            let follows = tool == ifpdf_view_commands::GAUGE;
            for step in 1..=5_u32 {
                let by = f64::from(step);
                bench.harness.mouse_move(center + (7.0 * by, 5.0 * by));
                pump(&mut bench);
                let root = bench.harness.render_root();
                let asked = (root.needs_accessibility(), root.needs_anim());
                assert_eq!(asked, (follows, false), "{tool}: a frame asked for");
                let _ = bench.harness.redraw();
                let surface = bench.harness.get_widget(crate::view::SURFACE);
                let paints = first + if follows { u64::from(step) } else { 0 };
                assert_eq!(surface.inner().paints(), paints, "{tool}: the surface");
            }
        }

        let mut bench = settled(720, 480);
        let pages = json!({ "id": "view.pages" });
        run(&mut bench, WINDOW_DRAWER.as_str(), pages);
        let mut place = |width: u32| {
            let settings = json!({ "place": "drawer", "width": width });
            run(&mut bench, WINDOW_WIDTH.as_str(), settings);
            let count = paints(&mut bench);
            let center = rect(&bench, bench.harness.get_widget(CENTER).id());
            (count, center.x0, center.width())
        };
        let (before, x, least) = place(200);
        assert_eq!(least, super::CENTER_MIN);
        let moved = place(201);
        assert_eq!(moved, (before + 1, x + 1.0, least), "the surface moved");
    }

    /// The adapter a window would get, with our own textures for the toolkit's.
    struct Screen {
        device: wgpu::Device,
        queue: wgpu::Queue,
        blitter: wgpu::util::TextureBlitter,
        /// The window's texture, as the toolkit makes it (masonry_winit 0.5, `create_targets`),
        /// and the swap chain's, which can be read back.
        target: wgpu::Texture,
        shown: wgpu::Texture,
    }

    impl Screen {
        fn new(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32) -> Screen {
            let texture = |usage: wgpu::TextureUsages| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage,
                    view_formats: &[],
                })
            };
            Screen {
                device: device.clone(),
                queue: queue.clone(),
                blitter: wgpu::util::TextureBlitter::new(device, wgpu::TextureFormat::Rgba8Unorm),
                target: texture(
                    wgpu::TextureUsages::STORAGE_BINDING
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                ),
                shown: texture(
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                ),
            }
        }

        fn wait(&self) {
            self.device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("the device ends its work");
        }

        /// The toolkit's copy to the swap chain and its wait (`present_surface`).
        fn present(&self) {
            let view = |texture: &wgpu::Texture| texture.create_view(&Default::default());
            let mut encoder = self.device.create_command_encoder(&Default::default());
            self.blitter.copy(
                &self.device,
                &mut encoder,
                &view(&self.target),
                &view(&self.shown),
            );
            self.queue.submit([encoder.finish()]);
            self.wait();
        }

        /// What the screen holds, RGBA rows with no padding.
        fn read(&self) -> Vec<u8> {
            let (width, height) = (self.shown.width(), self.shown.height());
            let stride = (4 * width).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(stride) * u64::from(height),
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut encoder = self.device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                self.shown.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(stride),
                        rows_per_image: None,
                    },
                },
                self.shown.size(),
            );
            self.queue.submit([encoder.finish()]);
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, |mapped| mapped.expect("mapped"));
            self.wait();
            let mapped = buffer.slice(..).get_mapped_range().expect("the bytes");
            mapped
                .chunks_exact(stride as usize)
                .flat_map(|row| &row[..4 * width as usize])
                .copied()
                .collect()
        }
    }

    /// The sizes and the cases of the frames timed.
    const SIZES: [(u32, u32); 2] = [(1000, 670), (1920, 1200)];
    const CASES: [&str; 3] = ["pan", "zoom", "bare"];

    fn zoom_to(scale: f64) -> Input {
        Input::Run(Invocation {
            id: ZOOM_SET.as_str().to_string(),
            settings: json!({ "scale": scale }),
        })
    }

    /// The bench of a case: the page larger than the area, none for `bare`.
    fn cost_bench(case: &str, width: u32, height: u32, file: &File) -> Bench {
        let mut bench = bench(Arc::new(Stub), width, height);
        if case != "bare" {
            open(&mut bench, file);
            bench.shell.input(bench.window, zoom_to(8.0));
            pump(&mut bench);
            let view = bench.shell.session().view(bench.window).expect("a view");
            let page = view.page_size().expect("a page").map(|side| side * 8.0);
            let area = view.area();
            assert!(
                page[0] > area.width && page[1] > area.height,
                "the page is larger than the area"
            );
            let _ = bench.harness.redraw();
        }
        bench
    }

    /// What comes before the case's frame `n`.
    fn cost_step(case: &str, n: usize, bench: &mut Bench) {
        match case {
            // Drawn 1:1, 64 pixels there and back.
            "pan" => {
                let dx = if n.is_multiple_of(2) { 64.0 } else { -64.0 };
                run(bench, "view.pan", json!({ "dx": dx, "dy": 0.0 }));
            }
            // The driver's first round after a step to a level not seen before.
            "zoom" => {
                let scale = 8.8 + 0.02 * n as f64;
                bench.shell.input(bench.window, zoom_to(scale));
                let shown = bench.shell.shown(bench.window);
                view::refresh(&mut bench.harness, &shown, bench.shell.texts());
            }
            _ => {}
        }
        let ppi = (bench.shell.session())
            .view(bench.window)
            .map_or(0, |view| view.ppi());
        let pictures = bench.shell.shown(bench.window).pictures;
        // The top picture, over the ground: the settled one at the view's ppi.
        let sharp = pictures.last().is_some_and(|picture| picture.ppi == ppi);
        assert_eq!(sharp, case == "pan", "{case}: drawn 1:1");
        assert_eq!(pictures.is_empty(), case == "bare", "{case}: the pictures");
    }

    /// The case back where the next frame starts.
    fn cost_back(case: &str, bench: &mut Bench) {
        if case == "zoom" {
            bench.shell.input(bench.window, zoom_to(8.0));
            pump(bench);
            let _ = bench.harness.redraw();
        }
    }

    /// The whole frame and its parts.
    const PARTS: [&str; 5] = ["frame", "scene", "draw", "write", "copy and wait"];

    /// The cost of a window's frame drawn by `by`: the passes and the
    /// scene, the drawing, the write, the copy to the screen with the wait for the device; the
    /// private bytes between them. At the end what the screen held is compared with the
    /// processor's pixels of the same scene.
    fn frame_cost(by: DrawnBy) {
        let ms = |time: std::time::Duration| time.as_secs_f64() * 1000.0;
        let memory = |at: &str| {
            let mib = |bytes: Option<u64>| match bytes {
                Some(bytes) => format!("{:.1} MiB", bytes as f64 / 1_048_576.0),
                None => "-".to_string(),
            };
            println!(
                "memory {at}: private {}, resident {}",
                mib(private_bytes()),
                mib(resident_bytes())
            );
        };
        println!(
            "{by:?}, {} processors by the program's count",
            std::thread::available_parallelism().map_or(0, usize::from)
        );
        memory("before the device");
        let (_one, headless) = crate::renderer::one_device();
        let info = headless.adapter.get_info();
        println!(
            "adapter {}, {:?}, {:?}",
            info.name, info.device_type, info.backend
        );
        memory("after the device");
        let (device, queue) = (headless.device.clone(), headless.queue.clone());
        let start = std::time::Instant::now();
        let mut renderer =
            WindowRenderer::of(by, headless.adapter, headless.device, headless.queue)
                .expect("the renderer");
        println!("the renderer made in {:.1} ms", ms(start.elapsed()));
        memory("after the renderer");
        let slow = by == DrawnBy::Card && info.device_type == wgpu::DeviceType::Cpu;
        let count = if slow { 20 } else { 100 };
        let base = Color::from_rgb8(0x29, 0x29, 0x29);
        let file = File::new("cost", &three_pages());
        let mut last = Vec::new();
        for (width, height) in SIZES {
            let screen = Screen::new(&device, &queue, width, height);
            for case in CASES {
                let mut bench = cost_bench(case, width, height, &file);
                let mut times = PARTS.map(|_| Vec::new());
                let mut scene = Scene::new();
                for n in 0..=count {
                    cost_step(case, n, &mut bench);

                    let mut marks = vec![std::time::Instant::now()];
                    let (plan, _) = bench.harness.redraw();
                    scene = composed(&plan, base, 1.0, width, height);
                    marks.push(std::time::Instant::now());
                    match &mut renderer {
                        WindowRenderer::Card(_) => {
                            let view = screen.target.create_view(&Default::default());
                            renderer
                                .render_source_into_texture(
                                    &mut scene,
                                    TextureViewTarget::new(&view, width, height),
                                )
                                .expect("the frame is drawn");
                            marks.push(std::time::Instant::now());
                        }
                        WindowRenderer::Processor(processor, queue) => {
                            processor
                                .draw(&mut scene, width, height)
                                .expect("the frame is drawn");
                            marks.push(std::time::Instant::now());
                            processor
                                .put(queue, &screen.target)
                                .expect("the frame is written");
                        }
                    }
                    marks.push(std::time::Instant::now());
                    screen.present();
                    marks.push(std::time::Instant::now());

                    let whole = marks[4] - marks[0];
                    if n == 0 {
                        println!(
                            "{width} x {height} {case}: the first frame {:.1} ms",
                            ms(whole)
                        );
                        memory(&format!("{width} x {height} {case}, after the first frame"));
                    } else {
                        times[0].push(whole);
                        for (part, pair) in times[1..].iter_mut().zip(marks.windows(2)) {
                            part.push(pair[1] - pair[0]);
                        }
                    }
                    cost_back(case, &mut bench);
                }
                for part in &mut times {
                    part.sort();
                }
                let medians: Vec<String> = PARTS
                    .iter()
                    .zip(&times)
                    .map(|(part, times)| format!("{part} {:.1}", ms(times[count / 2])))
                    .collect();
                println!(
                    "{width} x {height} {case}: {count} frames, median {} ms; p95 {:.1}, largest {:.1}",
                    medians.join(", "),
                    ms(times[0][count * 95 / 100 - 1]),
                    ms(times[0][count - 1]),
                );
                memory(&format!("{width} x {height} {case}, after the last frame"));
                let surface = rect(&bench, bench.harness.get_widget(crate::view::SURFACE).id());
                last.push((width, height, case, scene, screen.read(), surface));
            }
        }

        // Every picture of the screen against the processor's own of the same scene: the same
        // way gives the same bytes, the card's is counted, the document's area and the rest.
        let mut reference = Processor::default();
        for (width, height, case, scene, screen, surface) in &mut last {
            let drawn = reference
                .draw(scene, *width, *height)
                .expect("the frame is drawn");
            if by == DrawnBy::Processor {
                assert!(drawn == screen.as_slice(), "{width} x {height} {case}");
                continue;
            }
            // Differing pixels, the largest difference, all pixels.
            let mut counted = [(0_usize, 0_u8, 0_usize); 2];
            let (ours, card) = (drawn.as_chunks::<4>().0, screen.as_chunks::<4>().0);
            for (n, (ours, card)) in ours.iter().zip(card).enumerate() {
                let n = n as u32;
                let at = Point::new(f64::from(n % *width) + 0.5, f64::from(n / *width) + 0.5);
                let count = &mut counted[usize::from(!surface.contains(at))];
                let apart = ours.iter().zip(card).map(|(a, b)| a.abs_diff(*b)).max();
                let apart = apart.unwrap_or(0);
                count.0 += usize::from(apart > 0);
                count.1 = count.1.max(apart);
                count.2 += 1;
            }
            println!(
                "{width} x {height} {case}: (pixels that differ, the largest difference, pixels): document {:?}, the rest {:?}",
                counted[0], counted[1]
            );
        }
        if by == DrawnBy::Processor {
            // the swap chain out of date, the target made anew at a smaller size.
            let (width, height, _, scene, whole, _) = &mut last[0];
            let smaller = Screen::new(&device, &queue, *width - 10, *height - 10);
            let view = smaller.target.create_view(&Default::default());
            renderer
                .render_source_into_texture(scene, TextureViewTarget::new(&view, *width, *height))
                .expect("the common part is written");
            smaller.present();
            let part: Vec<u8> = whole
                .chunks_exact(4 * *width as usize)
                .take(*height as usize - 10)
                .flat_map(|row| &row[..4 * (*width as usize - 10)])
                .copied()
                .collect();
            assert!(smaller.read() == part, "the picture's upper left part");
        }
        println!("{by:?}: compared");
    }

    /// The frame by the toolkit's way; run alone in a release build, for the memory it prints.
    #[test]
    #[ignore = "a timing, run in a release build"]
    fn frame_cost_card() {
        frame_cost(DrawnBy::Card);
    }

    /// The frame by the processor; run alone in a release build, for the memory it prints.
    #[test]
    #[ignore = "a timing, run in a release build"]
    fn frame_cost_processor() {
        frame_cost(DrawnBy::Processor);
    }

    /// The frame by the processor straight to a window, no graphics device made:
    /// the scene, the drawing, the system's call into a window of the test's own.
    /// A service's session may give that window no visible area, and the call would return
    /// early, so every picture also goes into a picture in memory; the exchange of red and
    /// blue, a part of both, is timed on a copy. At the end of a case the window's colors are
    /// compared with the bytes sent to it, or the picture's in memory where it shows nothing.
    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "a timing, run in a release build"]
    fn frame_cost_window() {
        use crate::platform::window_dc::tests::{Bare, Memory};
        use crate::platform::window_dc::{Shown, exchange, show};
        use std::time::{Duration, Instant};

        const COUNT: usize = 100;
        const NAMES: [&str; 6] = [
            "scene, draw and the slower copy",
            "scene",
            "draw",
            "to the window",
            "into memory",
            "the exchange",
        ];
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        let colors = |bytes: &[u8]| -> Vec<[u8; 3]> {
            (bytes.as_chunks::<4>().0.iter())
                .map(|[blue, green, red, _]| [*blue, *green, *red])
                .collect()
        };
        println!(
            "{} processors by the program's count",
            std::thread::available_parallelism().map_or(0, usize::from)
        );
        let hidden = Bare::new(64, 64, false);
        let pair = hidden.answers(&mut [255; 4 * 64 * 64], 64, 64);
        println!(
            "a hidden window: the clip box {}, the call {}",
            pair.0, pair.1
        );

        let base = Color::from_rgb8(0x29, 0x29, 0x29);
        let file = File::new("cost", &three_pages());
        let mut processor = Processor::default();
        for (width, height) in SIZES {
            let window = Bare::new(width, height, true);
            let memory = Memory::new(width, height);
            let pair = window.answers(&mut vec![255; 4 * (width * height) as usize], width, height);
            println!(
                "{width} x {height}: the window's clip box {}, the call {}",
                pair.0, pair.1
            );
            for case in CASES {
                let mut bench = cost_bench(case, width, height, &file);
                let mut times = NAMES.map(|_| Vec::new());
                let mut sent = Vec::new();
                let mut drawn = 0;
                for n in 0..=COUNT {
                    cost_step(case, n, &mut bench);
                    let began = Instant::now();
                    let (plan, _) = bench.harness.redraw();
                    let mut scene = composed(&plan, base, 1.0, width, height);
                    let composed = Instant::now();
                    let pixels = (processor.draw(&mut scene, width, height)).expect("drawn");
                    let painted = Instant::now();

                    let mut copy = pixels.to_vec();
                    let mut other = pixels.to_vec();
                    let start = Instant::now();
                    let shown = show(window.hwnd, pixels, width, height);
                    let to_window = start.elapsed();
                    drawn += usize::from(matches!(shown, Shown::Drawn));
                    assert!(!matches!(shown, Shown::Failed(..)), "{shown:?}");
                    let start = Instant::now();
                    assert!(memory.put(&mut copy, width, height));
                    let into_memory = start.elapsed();
                    let start = Instant::now();
                    exchange(&mut other);
                    let exchanged = start.elapsed();

                    let (scene, draw) = (composed - began, painted - composed);
                    let whole = scene + draw + to_window.max(into_memory);
                    if n == 0 {
                        println!(
                            "{width} x {height} {case}: the first frame {:.1} ms",
                            ms(whole)
                        );
                    } else {
                        let parts = [whole, scene, draw, to_window, into_memory, exchanged];
                        for (part, time) in times.iter_mut().zip(parts) {
                            part.push(time);
                        }
                    }
                    sent = copy;
                    cost_back(case, &mut bench);
                }
                for part in &mut times {
                    part.sort();
                }
                let medians: Vec<String> = NAMES
                    .iter()
                    .zip(&times)
                    .map(|(name, times)| format!("{name} {:.2}", ms(times[COUNT / 2])))
                    .collect();
                println!(
                    "{width} x {height} {case}: {COUNT} frames, median {} ms; p95 {:.1}, largest {:.1}",
                    medians.join(", "),
                    ms(times[0][COUNT * 95 / 100 - 1]),
                    ms(times[0][COUNT - 1]),
                );
                // Sent in the system's order by `put`, which exchanged the copy in place.
                assert!(
                    colors(&memory.bytes()) == colors(&sent),
                    "{case}: in memory"
                );
                match window.read(width, height) {
                    Some(held) if drawn > 0 => {
                        let fourth: std::collections::BTreeSet<u8> =
                            held.iter().skip(3).step_by(4).copied().collect();
                        let same = colors(&held) == colors(&sent);
                        println!(
                            "{width} x {height} {case}: drawn {drawn} times, the window holds the picture: {same}; its fourth bytes {fourth:?}"
                        );
                        assert!(same, "{case}: in the window");
                    }
                    held => println!(
                        "{width} x {height} {case}: drawn {drawn} times, the window gives nothing back ({})",
                        held.is_some()
                    ),
                }
            }
        }
    }

    /// the list of barcodes while a frame waits, is read and fails, and the
    /// list of many codes, through the engine.
    mod barcodes {
        use std::sync::atomic::{AtomicBool, AtomicUsize};

        use ifpdf_view_commands::{
            BARCODES, BARCODES_POPUPS, BARCODES_ROWS, BARCODES_SHOW, Pressure,
        };
        use ifpdf_view_document::Document;
        use ifpdf_view_document::testing::{CodeDrawn, codes_page_pdf, codes_pdf};
        use ifpdf_view_drawing::{
            Composite, DrawError, PageBoxes, PlatesRequest, ShownInks, Tile, canceled,
        };

        use super::*;

        /// The engine: so many further calls of a frame go through, the next one waits for its
        /// stop; or they fail. A call is the frame's by its ppi.
        struct Steered {
            search: AtomicUsize,
            fails: AtomicBool,
        }

        impl Render for Steered {
            fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
                let search = [200, 300, 600, 1200].contains(&r.ppi);
                if search && self.fails.load(Ordering::SeqCst) {
                    return Err(DrawError::Refused {
                        code: "draw.region",
                        message: "a refusal of the test".to_string(),
                    });
                }
                let next = |left: usize| left.checked_sub(1);
                let through = || (self.search).try_update(Ordering::SeqCst, Ordering::SeqCst, next);
                while search && through().is_err() {
                    if canceled(&r.cancel) {
                        return Err(DrawError::Canceled);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                EngineRender.plates(d, r)
            }

            fn composite(
                &self,
                d: &Document,
                t: &Tile,
                s: &ShownInks,
            ) -> Result<Composite, DrawError> {
                EngineRender.composite(d, t, s)
            }

            fn swatch(&self, d: &Document, e: [u16; 4]) -> Result<[u8; 3], DrawError> {
                EngineRender.swatch(d, e)
            }

            fn from_lab(&self, d: &Document, lab: [f32; 3]) -> Result<[u8; 3], DrawError> {
                EngineRender.from_lab(d, lab)
            }

            fn to_lab(&self, d: &Document, rgb: [u8; 3]) -> Result<[f32; 3], DrawError> {
                EngineRender.to_lab(d, rgb)
            }

            fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
                EngineRender.size(d, page)
            }

            fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
                EngineRender.raster(d, page, ppi)
            }

            fn boxes(&self, d: &Document, page: usize) -> Result<PageBoxes, DrawError> {
                EngineRender.boxes(d, page)
            }
        }

        /// A window with the tool on and no document, every call let through.
        fn tool_on() -> (Bench, Arc<Steered>) {
            let render = Arc::new(Steered {
                search: AtomicUsize::new(usize::MAX),
                fails: AtomicBool::new(false),
            });
            let mut bench = bench(render.clone(), 1200, 750);
            run(&mut bench, "view.smoothing.set", json!({ "mode": "off" }));
            let icon = tool_icon(&bench, BARCODES, true);
            click(&mut bench, icon);
            (bench, render)
        }

        /// The texts of the tool in English: at the right of its heading, and under it but the
        /// tool's own lines (its button, the check box), which always stand.
        fn lines(bench: &Bench) -> Vec<String> {
            const TOOL: [&str; 2] = ["Frame", "Pop-ups"];
            let labels = labels_under(bench, quality_section(bench).0);
            let from = labels.iter().position(|label| label == "Barcodes");
            let mut out = labels[from.expect("the heading") + 1..].to_vec();
            let tool = out.iter().position(|label| label == TOOL[0]);
            let tool = tool.expect("the tool's lines");
            assert_eq!(out[tool..tool + TOOL.len()], TOOL);
            out.drain(tool..tool + TOOL.len());
            out
        }

        /// What the status line says of the codes read and of the frame.
        fn status(bench: &Bench) -> String {
            let line = bench.harness.get_widget(STATUS_LINE).inner().text();
            let mut said = line.split("   ").filter(|part| part.starts_with("Barcode"));
            said.next().unwrap_or_default().to_string()
        }

        /// What a wait of `until` waited for, with the lines and the status line: read only when a
        /// failure prints it (a section with no heading has no lines).
        struct Said<'a>(&'a Bench, &'a str);

        impl std::fmt::Display for Said<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}: {:?}, {}", self.1, lines(self.0), status(self.0))
            }
        }

        /// The rounds of the window's loop, with no wait for the end of the jobs, until `done`.
        /// It fails at once when nothing can bring it (`Wait::stalled`).
        fn until(bench: &mut Bench, what: &str, done: impl Fn(&Bench) -> bool) {
            let mut start = crate::hang_tests::start();
            loop {
                let began = std::time::Instant::now();
                bench.shell.poll();
                let acted = round(bench);
                if !acted && done(bench) {
                    return;
                }
                start.check(Said(bench, what));
                assert!(
                    !start.stalled(&mut bench.shell, began, acted),
                    "{what}: nothing runs and no wake is armed: {:?}, {}",
                    lines(bench),
                    status(bench)
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }

        /// The state comes, with these lines and this in the status line; nothing is outside the
        /// section in either language.
        fn comes(bench: &mut Bench, shows: &[&str], says: &str) {
            until(bench, says, |bench| {
                lines(bench) == shows && status(bench) == says
            });
            for (language, title) in [("ru", "Штрихкоды"), ("en", "Barcodes")] {
                let language = invocation("app.language", json!({ "language": language }));
                bench.shell.input(bench.window, Input::Run(language));
                let titled = |bench: &Bench| {
                    let labels = labels_under(bench, quality_section(bench).0);
                    labels.iter().any(|label| label == title)
                };
                until(bench, title, titled);
                inside_the_panel(bench);
            }
        }

        fn button(bench: &mut Bench, id: &str, settings: Value) {
            let button = bound(bench, Part::Sections, id, settings);
            press(bench, button);
        }

        fn load(bench: &mut Bench, file: &File) {
            let path = file.path().to_str().expect("a Unicode path");
            bench.shell.run(bench.window, Invocation::open_path(path));
        }

        /// The window's rectangle of a rectangle of `codes_pdf()`'s page in mm of its own space:
        /// left, bottom, right, top.
        fn on_window(bench: &Bench, rect: [f32; 4]) -> Rect {
            on_page(bench, rect, 2.0)
        }

        /// The window's rectangle of a rectangle of a page of `codes_page_pdf` in mm of its own
        /// space, its unit `unit` / 72 inch.
        fn on_page(bench: &Bench, [left, bottom, right, top]: [f32; 4], unit: f32) -> Rect {
            // The page's content draws in mm.
            let unit = f64::from(ifpdf_view_document::testing::mm(1.0) / unit);
            let [left, bottom, right, top] = [left, bottom, right, top].map(f64::from);
            let corners = [[left, bottom], [left, top], [right, top], [right, bottom]];
            user_on_window(bench, corners.map(|at| at.map(|x| x * unit)))
        }

        /// The bounds on the window of corners in the page's default user space.
        fn user_on_window(bench: &Bench, corners: [[f64; 2]; 4]) -> Rect {
            let view = bench.shell.session().view(bench.window).expect("a view");
            let boxes = view
                .page_boxes()
                .and_then(|boxes| boxes.as_ref().ok().copied());
            let [a, b, c, d, e, f] = boxes.expect("the page's boxes").device;
            let surface = rect(bench, bench.harness.get_widget(crate::view::SURFACE).id());
            let points = corners.map(|[x, y]| {
                let page = [a * x + c * y + e, b * x + d * y + f];
                let [x, y] = view.area_point(page).expect("a page shown");
                Point::new(surface.x0 + x, surface.y0 + y)
            });
            let first = Rect::from_points(points[0], points[0]);
            points
                .iter()
                .fold(first, |rect, point| rect.union_pt(*point))
        }

        /// The codes `which` of `CODES` and `more` mm around them, on the window.
        fn around(bench: &Bench, which: &[usize], more: f32) -> Rect {
            let codes = &ifpdf_view_document::testing::CODES;
            let rects = which.iter().map(|at| codes[*at].rect());
            let [l, b, r, t] = rects
                .reduce(|[l, b, r, t], [u, v, w, x]| [l.min(u), b.min(v), r.max(w), t.max(x)])
                .expect("a code");
            on_window(bench, [l - more, b - more, r + more, t + more])
        }

        /// A frame dragged by the pointer from one corner of `frame` to the other, then read.
        fn drag_frame(bench: &mut Bench, frame: Rect) {
            use ifpdf_view_commands::FrameState;
            bench.harness.mouse_move((frame.x0, frame.y0));
            (bench.harness).mouse_button_press(Some(PointerButton::Primary));
            bench.harness.mouse_move(frame.center());
            bench.harness.mouse_move((frame.x1, frame.y1));
            (bench.harness).mouse_button_release(Some(PointerButton::Primary));
            until(bench, "the frame read", |bench| {
                let frame = bench.shell.session().code_frame(bench.window);
                frame.is_some_and(|(frame, _)| matches!(frame.state, FrameState::Read))
            });
            pump(bench);
        }

        /// The boxes beside the codes on the surface, in the order they are built.
        fn tag_boxes(bench: &Bench) -> Vec<WidgetId> {
            let surface = bench.harness.get_widget(crate::view::SURFACE);
            let children = surface.children().into_iter();
            let boxes = children.filter(|child| child.short_type_name() == "TagBox");
            boxes.map(|child| child.id()).collect()
        }

        /// The widgets of a type under `root`, in the tree's order.
        fn of_type(bench: &Bench, root: WidgetId, name: &str) -> Vec<WidgetId> {
            fn walk(
                widget: masonry::core::WidgetRef<'_, dyn Widget>,
                name: &str,
                out: &mut Vec<WidgetId>,
            ) {
                if widget.short_type_name() == name {
                    out.push(widget.id());
                }
                for child in widget.children() {
                    walk(child, name, out);
                }
            }
            let mut out = Vec::new();
            walk(bench.harness.get_widget_with_id(root), name, &mut out);
            out
        }

        /// Whether the list's row of the code `text` is selected, and open.
        fn row_state(bench: &Bench, text: &str) -> Option<(bool, bool)> {
            fn find(content: &Content, text: &str) -> Option<(bool, bool)> {
                match content {
                    Content::Row {
                        items, selected, ..
                    } => {
                        let plain = |item: &Content| matches!(item, Content::Middle(ifpdf_view_commands::Text::Plain(t)) if t == text);
                        let open = |item: &Content| {
                            matches!(
                                item,
                                Content::Fold {
                                    folded: Some(false),
                                    ..
                                }
                            )
                        };
                        (items.iter().any(plain)).then(|| (*selected, items.iter().any(open)))
                    }
                    Content::List(items) => items.iter().find_map(|item| find(item, text)),
                    Content::Group { content, .. } => find(content, text),
                    _ => None,
                }
            }
            find(&quality(bench)?, text)
        }

        /// the lines of a code, in its hint and under its open row: their names share one
        /// column, wide enough for each name of View's own to stand on one line, in either language;
        /// and no value goes on in a second line for it, the 14 digits of a GTIN whole.
        #[test]
        fn the_names_of_a_code_stand_on_one_line() {
            use ifpdf_view_commands::BARCODE;
            let file = File::new("codes-names", &codes_pdf());
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            open(&mut bench, &file);
            run(&mut bench, "view.smoothing.set", json!({ "mode": "off" }));
            run(&mut bench, TOOL_PICK.as_str(), json!({ "id": BARCODE }));
            // An EAN-13 with a wrong check digit, then the GS1 Data Matrix with its parts.
            for (row, (code, picture)) in [(4, "digit"), (3, "parts")].into_iter().enumerate() {
                run(&mut bench, "app.language", json!({ "language": "en" }));
                run(&mut bench, ZOOM_FIT.as_str(), json!({}));
                run(&mut bench, "barcodes.clear", json!({}));
                let frame = around(&bench, &[code], 1.0);
                drag_frame(&mut bench, frame);
                run(&mut bench, "barcodes.show", json!({ "row": row + 1 }));
                pump(&mut bench);
                bench.harness.mouse_move(DOCUMENT);
                pump(&mut bench);
                for language in ["en", "ru"] {
                    run(&mut bench, "app.language", json!({ "language": language }));
                    // The driver's next round: the hint is made anew in the new language.
                    pump(&mut bench);
                    let hint = tag_boxes(&bench)[0];
                    let section = quality_section(&bench).0;
                    for (place, at) in [("the hint", hint), ("the row", section)] {
                        let lines = of_type(&bench, at, "Detail");
                        assert!(!lines.is_empty(), "{place}, {code}, {language}");
                        let mut columns = Vec::new();
                        for line in lines {
                            let labels = of_type(&bench, line, "Label");
                            let said = labels_under(&bench, line);
                            let [name, value] = [0, 1].map(|at| rect(&bench, labels[at]));
                            let one = 1.5 * masonry::theme::TEXT_SIZE_NORMAL as f64 * 1.2;
                            let part = said[0].starts_with('(');
                            assert!(part || name.height() < one, "{place}, {language}: {said:?}");
                            let digits = said[1].len() == 14;
                            assert!(!digits || value.height() < one, "{place}: {said:?}");
                            columns.push(value.x0);
                        }
                        let same = columns.iter().all(|x| (x - columns[0]).abs() < 0.01);
                        assert!(same, "{place}, {language}: {columns:?}");
                    }
                }
                assert_render_snapshot!(bench.harness, &format!("barcode_6_{picture}_russian"));
            }
        }

        /// the Barcode tool's pop-ups in the
        /// window, through the engine on `codes_pdf()`; nothing of them outside the surface, nor
        /// cut, in either language.
        #[test]
        fn the_pop_ups_of_a_frame() {
            use ifpdf_view_commands::{BARCODE, BARCODES_POPUPS, Shape};
            let file = File::new("codes-popups", &codes_pdf());
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            open(&mut bench, &file);
            run(&mut bench, "view.smoothing.set", json!({ "mode": "off" }));
            run(&mut bench, TOOL_PICK.as_str(), json!({ "id": BARCODE }));
            let window = bench.window;
            let words = |bench: &Bench, at: WidgetId| labels_under(bench, at);
            let surface = rect(&bench, bench.harness.get_widget(crate::view::SURFACE).id());
            let inside = |bench: &mut Bench, what: &str| {
                for language in ["ru", "en"] {
                    run(bench, "app.language", json!({ "language": language }));
                    for at in tag_boxes(bench) {
                        let place = rect(bench, at);
                        let seen = place.intersect(surface);
                        assert!(seen.area() <= 0.0 || seen == place, "{what}: {place:?}");
                        for label in of_type(bench, at, "Label") {
                            let line = rect(bench, label);
                            assert!(line.x1 <= place.x1 + 0.5, "{what}, {language}: {line:?}");
                        }
                    }
                }
            };

            // One code framed by the pointer: the words of its pop-up, Copy; the list shown, its
            // row selected and not open. The frame 1 mm around it: its code at 23 mm
            // ends 2 mm under the page's edge.
            let one = around(&bench, &[0], 1.0);
            drag_frame(&mut bench, one);
            let boxes = tag_boxes(&bench);
            assert_eq!(boxes.len(), 1, "one pop-up");
            let said = words(&bench, boxes[0]);
            assert_eq!(
                said.first().map(String::as_str),
                Some("EAN-13 4 006381 333931")
            );
            assert!(said.iter().any(|word| word == "Copy"), "{said:?}");
            assert_eq!(row_state(&bench, "4 006381 333931"), Some((true, false)));
            bench.harness.mouse_move(DOCUMENT);
            pump(&mut bench);
            assert_render_snapshot!(bench.harness, "barcode_1_frame");
            inside(&mut bench, "one");
            let copy = of_type(&bench, tag_boxes(&bench)[0], "Button");
            click(&mut bench, copy[0]);
            assert_eq!(bench.harness.clipboard_contents(), "4006381333931");

            // A press on the box begins no frame; the wheel over it moves the page, and the box by
            // as much.
            let held = |bench: &Bench| {
                let frame = bench.shell.session().code_frame(window);
                frame.map(|(frame, _)| frame.rect)
            };
            let before = held(&bench);
            let place = rect(&bench, tag_boxes(&bench)[0]);
            let on_box = Point::new(place.x0 + 8.0, place.y0 + 8.0);
            bench.harness.mouse_move(on_box);
            (bench.harness).mouse_button_press(Some(PointerButton::Primary));
            bench.harness.mouse_move((on_box.x + 80.0, on_box.y + 80.0));
            (bench.harness).mouse_button_release(Some(PointerButton::Primary));
            pump(&mut bench);
            assert_eq!(held(&bench), before, "no frame from the box");
            let page = |bench: &Bench| {
                let view = bench.shell.session().view(window).expect("a view");
                let [x, y] = view.area_point([0.0, 0.0]).expect("a page");
                Vec2::new(x, y)
            };
            // Zoomed in about the frame's top right corner, so that the page has room to move
            // and the code, at the surface's right edge, and its box stay in sight.
            let corner = Point::new(one.x1, one.y0) - surface.origin();
            let scale = bench.shell.session().view(window).expect("a view").scale() * 2.0;
            let at = json!({ "x": corner.x, "y": corner.y });
            run(
                &mut bench,
                ZOOM_SET.as_str(),
                json!({ "scale": scale, "at": at }),
            );
            let (page_was, box_was) = (page(&bench), rect(&bench, tag_boxes(&bench)[0]));
            assert!(
                box_was.intersect(surface) == box_was,
                "in sight: {box_was:?}"
            );
            bench.harness.mouse_move(box_was.center());
            bench.harness.mouse_wheel(Vec2::new(0.0, 60.0));
            pump(&mut bench);
            let moved = page(&bench) - page_was;
            assert!(moved.hypot() > 1.0, "the wheel moves the page: {moved:?}");
            let box_moved = rect(&bench, tag_boxes(&bench)[0]).origin() - box_was.origin();
            assert!(
                (box_moved - moved).hypot() <= 1.0,
                "{box_moved:?} by {moved:?}"
            );

            // Around three: short ones; a press opens one.
            run(&mut bench, ZOOM_FIT.as_str(), json!({}));
            run(&mut bench, "barcodes.clear", json!({}));
            let three = around(&bench, &[4, 5, 6], 1.0);
            drag_frame(&mut bench, three);
            let boxes = tag_boxes(&bench);
            assert_eq!(boxes.len(), 3, "three pop-ups");
            for at in &boxes {
                assert!(of_type(&bench, *at, "Button").is_empty(), "short");
            }
            click(&mut bench, boxes[1]);
            let opened: Vec<usize> = (tag_boxes(&bench).iter())
                .map(|at| of_type(&bench, *at, "Button").len())
                .collect();
            assert_eq!(
                opened.iter().filter(|copy| **copy == 1).count(),
                1,
                "{opened:?}"
            );
            bench.harness.mouse_move(DOCUMENT);
            pump(&mut bench);
            assert_render_snapshot!(bench.harness, "barcode_2_several");
            inside(&mut bench, "three");

            // The check box Pop-ups: the boxes go, the frames stay; on again, all is back.
            let frames = |bench: &Bench| {
                let marks = bench.shell.shown(window).overlay;
                let frame =
                    |mark: &&ifpdf_view_commands::Mark| matches!(mark.shape, Shape::Frame { .. });
                marks.iter().filter(frame).count()
            };
            let (count, framed) = (tag_boxes(&bench).len(), frames(&bench));
            let off = json!({ "on": false });
            let off = bound(&bench, Part::Sections, BARCODES_POPUPS.as_str(), off);
            click(&mut bench, off);
            assert!(tag_boxes(&bench).is_empty(), "the pop-ups off");
            assert_eq!(frames(&bench), framed, "the frames stay");
            let on = json!({ "on": true });
            let on = bound(&bench, Part::Sections, BARCODES_POPUPS.as_str(), on);
            click(&mut bench, on);
            assert_eq!(tag_boxes(&bench).len(), count, "the pop-ups back");

            // Nothing read: its pop-up; with the pop-ups off, the list and the status line say it,
            // and a session begun from the stored arrangement has them off.
            run(&mut bench, "barcodes.clear", json!({}));
            let empty = on_window(&bench, [70.0, 5.0, 95.0, 30.0]);
            drag_frame(&mut bench, empty);
            let boxes = tag_boxes(&bench);
            assert_eq!(boxes.len(), 1);
            let said = words(&bench, boxes[0]);
            let none = ["No barcode found"];
            assert_eq!(said, none, "nothing read");
            inside(&mut bench, "none");
            let off = json!({ "on": false });
            let off = bound(&bench, Part::Sections, BARCODES_POPUPS.as_str(), off);
            click(&mut bench, off);
            assert!(
                lines(&bench).iter().any(|line| line == none[0]),
                "{:?}",
                lines(&bench)
            );
            let line = bench
                .harness
                .get_widget(STATUS_LINE)
                .inner()
                .text()
                .to_string();
            assert!(line.contains("Barcode: none found"), "{line}");
            let name = format!("ifpdf-view-popups-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let store = crate::store::Store::at(&folder.join("arrangement"));
            let stored = bench.shell.session().start_arrangement();
            store.write(stored).expect("the arrangement is written");
            let mut registrar = Registrar::new();
            registrar
                .add(&ViewExtension)
                .expect("View's extension registers");
            let render = Arc::new(EngineRender);
            let again = Shell::new("ifPDF View", registrar, render, None, Some(store));
            let again = again.expect("the shell starts");
            let kept = &again.session().start_arrangement().extension_settings;
            assert_eq!(kept[BARCODES], json!({ "popups": false }), "kept off");
            std::fs::remove_dir_all(&folder).ok();
        }

        /// A sheet of 3 × 3 codes too close for their pop-ups in the middle of its page, all at
        /// 80 % (a module of 0.264 mm): the two EAN-8 of `ifpdf-view-barcodes/testdata/codes.txt` in
        /// turn, 15 mm tall, and in the middle an EAN-13 with a wrong digit, 18.5 mm tall; 3.5 mm
        /// apart across, over the EAN-13's left margin, 3 mm apart up; the rectangle around them,
        /// 3 mm wider.
        fn dense() -> (Vec<u8>, [f32; 4]) {
            const MODULE: f32 = 0.264;
            let (narrow, wide, tall) = (67.0 * MODULE, 95.0 * MODULE, 18.5);
            let columns = [66.0, 66.0 + narrow + 3.5, 66.0 + narrow + 3.5 + wide + 3.5];
            let rows = [73.0 + 15.0 + 3.0 + tall + 3.0, 73.0 + 15.0 + 3.0, 73.0];
            let places = (rows.iter().enumerate()).flat_map(|(row, bottom)| {
                (columns.iter().enumerate())
                    .map(move |(column, left)| (row, column, *left, *bottom))
            });
            let codes: Vec<CodeDrawn> = places
                .map(|(row, column, left, bottom)| {
                    let (text, width, height) = match (row, column) {
                        (1, 1) => ("4006381333937", wide, tall),
                        _ if (row + column) % 2 == 0 => ("40063812", narrow, 15.0),
                        _ => ("52790133", narrow, 15.0),
                    };
                    let x = if column == 1 {
                        left + (wide - width) / 2.0
                    } else {
                        left
                    };
                    let y = if row == 1 {
                        bottom + (tall - height) / 2.0
                    } else {
                        bottom
                    };
                    CodeDrawn {
                        text,
                        ink: "Black",
                        gaps: false,
                        at: [x, y],
                        module: MODULE,
                        height,
                        kind: "",
                        turn: 0.0,
                    }
                })
                .collect();
            let [l, b, r, t] = (codes.iter().map(CodeDrawn::rect))
                .reduce(|[l, b, r, t], [u, v, w, x]| [l.min(u), b.min(v), r.max(w), t.max(x)])
                .expect("a code");
            let pdf = codes_page_pdf(&codes, [200.0, 200.0], (1.0, ""));
            (pdf, [l - 3.0, b - 3.0, r + 3.0, t + 3.0])
        }

        /// The row of the list that runs `run`, a rebuilt list's too, and the middle of its words.
        fn row_at(bench: &Bench, run: &Invocation) -> (WidgetId, Point) {
            let row = bench.state.bound.iter().find_map(|(_, id, bound)| {
                matches!(bound, Bound::Row { run: Some(own), .. } if own == run).then_some(*id)
            });
            let row = row.expect("a row of the list");
            let at = rect(bench, row);
            (row, Point::new(at.x0 + 60.0, at.center().y))
        }

        /// Two equal codes, one row of the list, and a third, read: the bench, its file, the rectangles
        /// of the two in mm and the command of their row.
        fn two_equal_codes() -> (Bench, File, [[f32; 4]; 2], Invocation) {
            use ifpdf_view_commands::BARCODE;
            use ifpdf_view_document::testing::{CodeDrawn, codes_page_pdf};
            let page = [
                CodeDrawn::of("4006381333931", "ean13", [10.0, 100.0], (0.33, 15.0), 0.0),
                CodeDrawn::of("4006381333931", "ean13", [50.0, 60.0], (0.33, 15.0), 0.0),
                CodeDrawn::of("IFPDF VIEW 1", "qr", [10.0, 20.0], (0.5, 0.0), 0.0),
            ];
            let pdf = codes_page_pdf(&page, [100.0, 140.0], (1.0, ""));
            let file = File::new("codes-equal", &pdf);
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            open(&mut bench, &file);
            run(&mut bench, "view.smoothing.set", json!({ "mode": "off" }));
            run(&mut bench, TOOL_PICK.as_str(), json!({ "id": BARCODE }));
            run(&mut bench, "barcodes.frame", frame_of_the_page());
            bench.shell.set_reduced_motion(|| true);
            let codes = [page[0].rect(), page[1].rect()];
            let row = bench
                .state
                .bound
                .iter()
                .find_map(|(_, _, bound)| match bound {
                    Bound::Row { run: Some(run), .. } if run.id == BARCODES_SHOW.as_str() => {
                        Some(run.clone())
                    }
                    _ => None,
                });
            let row = row.expect("a row of the list");
            (bench, file, codes, row)
        }

        /// The frame of View's own, the last mark of all, on the window; `None` where there is none.
        fn own_frame(bench: &Bench) -> Option<Rect> {
            let overlay = bench.shell.shown(bench.window).overlay;
            let own = |mark: &ifpdf_view_commands::Mark| match (&mark.style, &mark.shape) {
                (
                    ifpdf_view_commands::Style::Sign(_),
                    ifpdf_view_commands::Shape::Frame { corners, .. },
                ) => Some(*corners),
                _ => None,
            };
            let last = overlay.last().and_then(own);
            let count = overlay.iter().filter_map(own).count();
            assert_eq!(count, usize::from(last.is_some()), "one, over all");
            Some(user_on_window(bench, last?))
        }

        /// a click on a row leaves the page where it is and frames its first code, over the
        /// frames of the extension; the second press of a double click brings that code to the middle,
        /// larger, though the list was made anew, and does not go to the next equal one; a slow second
        /// click does, the zoom unmoved; a press on the page takes the frame away.
        #[test]
        fn a_double_click_on_a_row_brings_its_place_nearer() {
            let at_code = |bench: &Bench, framed: Rect, code: [f32; 4]| {
                let (a, b, by) = (framed, on_page(bench, code, 1.0), 3.0);
                let same = a.inflate(by, by).contains_rect(b) && b.inflate(by, by).contains_rect(a);
                assert!(same, "{a:?}, not {b:?}");
            };
            for quick in [true, false] {
                let (mut bench, _file, codes, row) = two_equal_codes();
                let scale = |bench: &Bench| {
                    (bench.shell.session().view(bench.window).expect("a view")).scale()
                };
                let (fit, surface) = (
                    scale(&bench),
                    rect(&bench, bench.harness.get_widget(crate::view::SURFACE).id()),
                );
                let primary = PointerButton::Primary;
                let at = row_at(&bench, &row).1;
                press_counted(&mut bench, at, primary, false, 1);
                pump(&mut bench);
                assert_eq!(scale(&bench), fit, "a click keeps the zoom");
                let framed = own_frame(&bench).expect("the first code framed");
                at_code(&bench, framed, codes[0]);

                let at = row_at(&bench, &row).1;
                press_counted(&mut bench, at, primary, false, if quick { 2 } else { 1 });
                pump(&mut bench);
                let framed = own_frame(&bench).expect("a code framed");
                if quick {
                    assert!(scale(&bench) > fit, "nearer");
                    let off = framed.center() - surface.center();
                    assert!(off.hypot() < 1.0, "in the middle: {off:?}");
                    let part = framed.size() / surface.size().height;
                    assert!(part.width > 0.4, "{part:?}");
                    at_code(&bench, framed, codes[0]);
                } else {
                    assert_eq!(scale(&bench), fit, "a slow click keeps the zoom");
                    at_code(&bench, framed, codes[1]);
                }
                press_at(&mut bench, surface.center(), primary, false);
                assert_eq!(own_frame(&bench), None, "a press on the page");
            }
        }

        /// a double click on a row under an open one, whose details close at the first press: the
        /// second one, at the same point, is still of that row, not of what stands there now (Copy or
        /// another row). Its code comes nearer, and nothing runs but the row, once.
        #[test]
        fn a_double_click_under_an_open_row_is_of_the_row_pressed() {
            let (mut bench, _file, codes, open) = two_equal_codes();
            let below = bench
                .state
                .bound
                .iter()
                .rev()
                .find_map(|(_, _, bound)| match bound {
                    Bound::Row { run: Some(run), .. } if run.id == open.id => Some(run.clone()),
                    _ => None,
                });
            let below = below.expect("a second row");
            assert_ne!(below, open);
            let primary = PointerButton::Primary;
            let at = row_at(&bench, &open).1;
            press_at(&mut bench, at, primary, false);
            pump(&mut bench);
            let scale =
                |bench: &Bench| (bench.shell.session().view(bench.window).expect("a view")).scale();
            let (fit, at) = (scale(&bench), row_at(&bench, &below).1);
            super::ran(&mut bench);

            press_counted(&mut bench, at, primary, false, 1);
            pump(&mut bench);
            let (row, _) = row_at(&bench, &below);
            assert!(
                !rect(&bench, row).contains(at),
                "the row went from the pointer"
            );
            assert_eq!(scale(&bench), fit, "a click keeps the zoom");
            let framed = own_frame(&bench).expect("a code framed").center();
            press_counted(&mut bench, at, primary, false, 2);
            pump(&mut bench);
            assert_eq!(super::ran(&mut bench), [below]);
            assert!(scale(&bench) > fit, "nearer");
            let nearer = own_frame(&bench).expect("a code framed").center();
            let surface = rect(&bench, bench.harness.get_widget(crate::view::SURFACE).id());
            assert!((nearer - surface.center()).hypot() < 1.0, "{nearer:?}");
            let others = codes.map(|code| on_page(&bench, code, 1.0));
            assert!(others.iter().all(|other| !other.contains(nearer)));
            assert_ne!(framed, nearer);
        }

        /// Tab comes to a row; Enter and Space there do what a click does, the row keeping the
        /// focus though its list is made anew.
        #[test]
        fn a_row_is_pressed_by_the_keyboard() {
            let (mut bench, _file, codes, row) = two_equal_codes();
            let mut tabs = 0;
            while bench.harness.focused_widget().map(|widget| widget.id())
                != Some(row_at(&bench, &row).0)
            {
                tab(&mut bench, false);
                tabs += 1;
                assert!(tabs < 100, "Tab never comes to the row");
            }
            super::ran(&mut bench);
            for (key, code) in [NamedKey::Enter.into(), Logical::Character(" ".into())]
                .into_iter()
                .zip(codes)
            {
                for state in [KeyState::Down, KeyState::Up] {
                    let event = KeyboardEvent {
                        state,
                        key: Clone::clone(&key),
                        ..KeyboardEvent::default()
                    };
                    bench.harness.process_text_event(TextEvent::Keyboard(event));
                }
                pump(&mut bench);
                assert_eq!(
                    super::ran(&mut bench),
                    std::slice::from_ref(&row),
                    "{key:?}"
                );
                let framed = own_frame(&bench).expect("a code framed").center();
                let code = on_page(&bench, code, 1.0).center();
                assert!((framed - code).hypot() < 1.0, "{key:?}");
                let focused = bench.harness.focused_widget().map(|widget| widget.id());
                assert_eq!(focused, Some(row_at(&bench, &row).0), "{key:?}");
            }
        }





        #[test]
        fn a_turned_code_is_framed_along_it() {
            use ifpdf_view_commands::BARCODE;
            use ifpdf_view_document::testing::{CodeDrawn, codes_page_pdf};
            let page = [
                CodeDrawn::of("4006381333931", "ean13", [30.0, 10.0], (0.33, 23.0), 30.0),
                CodeDrawn::of("LOT-12345", "code128", [20.0, 120.0], (0.3, 15.0), 300.0),
                CodeDrawn::of("IFPDF VIEW 1", "qr", [65.0, 60.0], (0.5, 0.0), 20.0),
                CodeDrawn::of("ab1", "dm", [70.0, 115.0], (0.5, 0.0), 45.0),
                CodeDrawn::of("4006381333931", "ean13", [10.0, 60.0], (0.33, 15.0), 0.0),
            ];
            let file = File::new(
                "codes-turned",
                &codes_page_pdf(&page, [100.0, 140.0], (2.0, "/Rotate 90 /UserUnit 2")),
            );
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            open(&mut bench, &file);
            run(&mut bench, "view.smoothing.set", json!({ "mode": "off" }));
            run(&mut bench, TOOL_PICK.as_str(), json!({ "id": BARCODE }));
            let corners = page[0].corners();
            let [l, b, r, t] = corners.iter().fold(
                [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
                |[l, b, r, t], [x, y]| [l.min(*x), b.min(*y), r.max(*x), t.max(*y)],
            );
            let frame = on_page(&bench, [l - 3.0, b - 3.0, r + 3.0, t + 3.0], 2.0);
            drag_frame(&mut bench, frame);
            let boxes = tag_boxes(&bench);
            assert_eq!(boxes.len(), 1, "one pop-up");
            let said = labels_under(&bench, boxes[0]);
            let turned = said.iter().position(|word| word == "Turned");
            let degrees = turned.and_then(|at| said.get(at + 1));
            assert_eq!(degrees.map(String::as_str), Some("60°"), "{said:?}");
            bench.harness.mouse_move(DOCUMENT);
            pump(&mut bench);

            let at = corners.map(|[x, y]| on_page(&bench, [x, y, x, y], 2.0).origin());
            let drawn = bench.harness.render();
            let [p0, p1, p2, p3] = at;
            for (corner, [to, from]) in [
                (p0, [p1, p3]),
                (p1, [p2, p0]),
                (p2, [p3, p1]),
                (p3, [p0, p2]),
            ] {
                let out = -((to - corner).normalize() + (from - corner).normalize()) * 2.5;
                let pixel = corner + out;
                let [r, g, b, _] = drawn.get_pixel(pixel.x as u32, pixel.y as u32).0;
                assert!(
                    i32::from(b) - i32::from(r) > 80 && i32::from(b) - i32::from(g) > 40,
                    "the frame's blue at {pixel:?}: {:?}",
                    [r, g, b]
                );
            }
            assert_render_snapshot!(bench.harness, "barcode_4_turned");
        }





        #[test]
        fn a_pharmacode_s_pop_up_gives_its_two_readings() {
            use ifpdf_view_commands::BARCODE;
            use ifpdf_view_document::testing::{PHARMACODES, pharmacodes_pdf};
            let file = File::new("codes-pharmacode", &pharmacodes_pdf());
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            open(&mut bench, &file);
            run(&mut bench, "view.smoothing.set", json!({ "mode": "off" }));
            run(&mut bench, TOOL_PICK.as_str(), json!({ "id": BARCODE }));
            let corners = PHARMACODES[2].corners();
            let [l, b, r, t] = corners.iter().fold(
                [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
                |[l, b, r, t], [x, y]| [l.min(*x), b.min(*y), r.max(*x), t.max(*y)],
            );
            let frame = on_page(&bench, [l - 4.0, b - 4.0, r + 4.0, t + 4.0], 2.0);
            drag_frame(&mut bench, frame);
            let boxes = tag_boxes(&bench);
            assert_eq!(boxes.len(), 1, "one pop-up");
            let said = labels_under(&bench, boxes[0]);
            let line = "Pharmacode → 100000  ← 99680";
            assert!(said.iter().any(|label| label == line), "{said:?}");
            let turned = said.iter().position(|word| word == "Turned");
            let degrees = turned.and_then(|at| said.get(at + 1));
            assert_eq!(degrees.map(String::as_str), Some("30°"), "{said:?}");
            bench.harness.mouse_move(DOCUMENT);
            pump(&mut bench);
            assert_render_snapshot!(bench.harness, "barcode_5_pharmacode");
        }






        #[test]
        fn the_marks_of_a_dense_sheet() {
            use crate::surface::TagMark;
            use ifpdf_view_commands::{BARCODE, BARCODES_POPUPS, Shape};
            let (pdf, around) = dense();
            let file = File::new("codes-dense", &pdf);
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            open(&mut bench, &file);
            run(&mut bench, "view.smoothing.set", json!({ "mode": "off" }));
            run(&mut bench, TOOL_PICK.as_str(), json!({ "id": BARCODE }));
            let window = bench.window;
            let frame = on_page(&bench, around, 1.0);
            drag_frame(&mut bench, frame);
            let surface = rect(&bench, bench.harness.get_widget(crate::view::SURFACE).id());
            let marks = |bench: &Bench| {
                let surface = bench.harness.get_widget(crate::view::SURFACE);
                surface.inner().tag_marks().to_vec()
            };
            let hovered = |bench: &Bench| {
                let surface = bench.harness.get_widget(crate::view::SURFACE);
                surface.inner().hovered()
            };
            let frames = |bench: &Bench| {
                let marks = bench.shell.shown(window).overlay;
                let frame =
                    |mark: &&ifpdf_view_commands::Mark| matches!(mark.shape, Shape::Frame { .. });
                marks.iter().filter(frame).count()
            };
            let seen = marks(&bench);
            let joined = seen.iter().filter(|mark| mark.line.is_some());
            let joined: Vec<bool> = joined.map(|mark| mark.wrong).collect();
            assert_eq!(joined, [true], "the faulty code joined: {seen:?}");
            assert!(seen.len() > 1, "marks of the others: {seen:?}");
            let framed = frames(&bench);
            assert!(framed > 0, "the frames");

            // The check box Pop-ups: the marks and the lines go, the frames stay; on again, all
            // is back.
            let off = json!({ "on": false });
            let off = bound(&bench, Part::Sections, BARCODES_POPUPS.as_str(), off);
            click(&mut bench, off);
            assert!(marks(&bench).is_empty(), "the pop-ups off");
            assert_eq!(frames(&bench), framed, "the frames stay");
            let on = json!({ "on": true });
            let on = bound(&bench, Part::Sections, BARCODES_POPUPS.as_str(), on);
            click(&mut bench, on);
            assert_eq!(marks(&bench), seen, "the pop-ups back");

            // The pointer on a mark: its short pop-up beside it, the mark uncovered.
            let mark = seen
                .iter()
                .find(|mark| mark.line.is_none())
                .expect("a mark");
            bench
                .harness
                .mouse_move(surface.origin() + mark.at.to_vec2());
            pump(&mut bench);
            let shown = hovered(&bench).expect("a short pop-up");
            let said = labels_under(&bench, shown);
            assert!(
                said.first().is_some_and(|line| line.starts_with("EAN-8 ")),
                "{said:?}"
            );
            assert_render_snapshot!(bench.harness, "barcode_3_dense");

            // At the window's edge: zoomed in three times about the sheet, so that the page may
            // move, the rightmost mark in sight moved to 4 px from the surface's right edge.
            let middle = frame.center() - surface.origin();
            let scale = bench.shell.session().view(window).expect("a view").scale() * 3.0;
            let at = json!({ "x": middle.x, "y": middle.y });
            run(
                &mut bench,
                ZOOM_SET.as_str(),
                json!({ "scale": scale, "at": at }),
            );
            let height = surface.height();
            let in_sight = |mark: &&TagMark| mark.at.y > 20.0 && mark.at.y < height - 20.0;
            let last = (marks(&bench).iter().filter(in_sight))
                .max_by(|a, b| a.at.x.total_cmp(&b.at.x))
                .copied();
            let last = last.expect("a mark in sight");
            let dx = surface.width() - 4.0 - last.at.x;
            run(&mut bench, "view.pan", json!({ "dx": dx, "dy": 0.0 }));
            let edge = marks(&bench)
                .into_iter()
                .find(|mark| mark.index == last.index);
            let edge = edge.expect("the mark still there");
            assert!(
                (edge.at.x - (surface.width() - 4.0)).abs() <= 1.0,
                "{edge:?}"
            );
            let on_mark = surface.origin() + edge.at.to_vec2() - Vec2::new(2.0, 0.0);
            bench.harness.mouse_move(on_mark);
            pump(&mut bench);
            let shown = hovered(&bench).expect("the pop-up at the edge");
            let place = rect(&bench, shown);
            let disk = edge.disk() + surface.origin().to_vec2();
            assert!(place.intersect(surface) == place, "inside: {place:?}");
            assert!(
                place.intersect(disk).area() <= 0.0,
                "the mark uncovered: {place:?}"
            );
            let touch = place.inflate(1.0, 1.0).intersect(disk).area();
            assert!(touch > 0.0, "beside it: {place:?} {disk:?}");
            bench.harness.mouse_move(on_mark - Vec2::new(1.0, 0.0));
            pump(&mut bench);
            assert_eq!(hovered(&bench), Some(shown), "still there");
            assert_eq!(rect(&bench, shown), place);

            // A press there begins a frame.
            let before = bench.shell.session().code_frame(window);
            let before = before.map(|(frame, _)| frame.rect);
            (bench.harness).mouse_button_press(Some(PointerButton::Primary));
            bench.harness.mouse_move(on_mark - Vec2::new(80.0, -60.0));
            (bench.harness).mouse_button_release(Some(PointerButton::Primary));
            pump(&mut bench);
            let after = bench.shell.session().code_frame(window);
            let after = after.map(|(frame, _)| frame.rect);
            assert!(after.is_some() && after != before, "{before:?} {after:?}");
        }

        /// The states of a frame with the pop-ups off, when the list and the status line say what
        /// its pop-up would: it waits while the memory is short, it reads, its call held; a
        /// refusal of the engine; its codes; nothing read.
        #[test]
        fn the_states_of_a_frame() {
            let (mut bench, render) = tool_on();
            comes(&mut bench, &[], "");
            run(&mut bench, BARCODES_POPUPS.as_str(), json!({ "on": false }));
            render.search.store(0, Ordering::SeqCst);
            let file = File::new("codes-states", &codes_pdf());
            load(&mut bench, &file);
            // Nothing is read until a frame is drawn.
            comes(&mut bench, &[], "");
            bench.shell.on_pressure(Pressure::Warning);
            frame(&mut bench);
            comes(&mut bench, &["Waiting…"], "Barcode: waiting…");
            bench.shell.on_pressure(Pressure::Normal);
            comes(&mut bench, &["Reading…"], "Barcode: reading…");

            render.fails.store(true, Ordering::SeqCst);
            render.search.store(usize::MAX, Ordering::SeqCst);
            frame(&mut bench);
            let error = "The page cannot be drawn: a refusal of the test (draw.region).";
            comes(&mut bench, &[error], "");

            render.fails.store(false, Ordering::SeqCst);
            frame(&mut bench);
            pump(&mut bench);
            // The status line says of the codes what the section's heading says: a code may be wrong
            // by more than its check digit, a module's by its size.
            let says = lines(&bench)[0].clone();
            assert_eq!(says, "7 codes, 2 wrong");
            assert_eq!(status(&bench), format!("Barcodes: {says}"));
            for language in ["en", "ru"].map(Language::new) {
                let said = |id: &str| {
                    let (key, args) = (TextKey::message(id), [("n", "2".to_string())]);
                    (bench.shell.texts().get(&language, &key, &args)).unwrap()
                };
                let heading = said("codes-wrong");
                assert_eq!(said("status-codes-wrong"), heading, "{language:?}");
                let mark = said("code-fault").to_lowercase();
                assert!(heading.contains(&mark), "{language:?}: {mark}, {heading}");
            }

            let blank = File::new(
                "codes-blank",
                &codes_page_pdf(&[], [100.0, 100.0], (1.0, "")),
            );
            load(&mut bench, &blank);
            comes(&mut bench, &[], "");
            frame(&mut bench);
            comes(&mut bench, &["No barcode found"], "Barcode: none found");
        }

        /// The page under a frame over the whole of it; its reading is not waited for.
        fn frame(bench: &mut Bench) {
            let frame = invocation("barcodes.frame", frame_of_the_page());
            bench.shell.input(bench.window, Input::Run(frame));
        }

        /// A sheet: over its upper half a long code twice and eight others, at its foot one with a
        /// wrong digit.
        fn many() -> Vec<u8> {
            const LONG: &str = "0001020304050607080910111213141516171819202122232425262728293031323334\
                                353637383940414243444546474849";
            const OTHERS: [&str; 8] = [
                "1123456789011",
                "2987654321096",
                "3579135791352",
                "5246802468029",
                "6901234567892",
                "7612345098760",
                "8432109876545",
                "4006381333931",
            ];
            let code = |text, at, module| CodeDrawn {
                text,
                ink: "Black",
                gaps: false,
                at,
                module,
                height: if text.len() == 13 { 23.0 } else { 9.0 },
                kind: "",
                turn: 0.0,
            };
            let mut codes = vec![
                code(LONG, [5.0, 185.0], 0.264),
                code(LONG, [5.0, 172.0], 0.264),
                code("4006381333937", [8.0, 5.0], 0.33),
            ];
            codes.extend(OTHERS.iter().enumerate().map(|(index, text)| {
                let (column, row) = (index % 4, index / 4);
                let at = [8.0 + 40.0 * column as f32, 140.0 - 26.0 * row as f32];
                code(text, at, 0.33)
            }));
            codes_page_pdf(&codes, [200.0, 200.0], (1.0, ""))
        }

        /// A faulty code a later frame reads stands first, and the open row stays open; of more
        /// than eight rows eight are shown until all are asked for; a long content leaves the count
        /// whole.
        #[test]
        fn many_codes_in_the_list() {
            let (mut bench, _) = tool_on();
            // The list's last button in sight under the palette's second row of icons.
            let size = PhysicalSize::new(1200, 1200);
            (bench.harness).process_window_event(WindowEvent::Resize(size));
            let file = File::new("codes-many", &many());
            open(&mut bench, &file);
            let upper = on_page(&bench, [2.0, 100.0, 198.0, 198.0], 1.0);
            drag_frame(&mut bench, upper);
            assert_eq!(lines(&bench).last().map(String::as_str), Some("All 9"));
            let third = lines(&bench)[1 + 3 + 2..][..2].to_vec();
            button(
                &mut bench,
                BARCODES_SHOW.as_str(),
                json!({ "row": 3, "page": 1 }),
            );
            // The text of the open row: before the first of its details.
            let open = |bench: &Bench| {
                let lines = lines(bench);
                let at = lines.iter().position(|line| line == "Content")?;
                Some(lines[at - 2..at].to_vec())
            };
            until(&mut bench, "the open row", |bench| open(bench).is_some());
            assert_eq!(open(&bench), Some(third.clone()));

            run(&mut bench, ZOOM_FIT.as_str(), json!({}));
            let tool = json!({ "id": ifpdf_view_commands::BARCODE });
            run(&mut bench, TOOL_PICK.as_str(), tool);
            let foot = on_page(&bench, [2.0, 2.0, 60.0, 40.0], 1.0);
            drag_frame(&mut bench, foot);
            let shown = lines(&bench);
            assert_eq!(
                shown[..3],
                ["11 codes, 1 wrong", "EAN-13", "4 006381 333937"]
            );
            assert_eq!(open(&bench), Some(third), "the row open before");

            let rows = |bench: &Bench| lines(bench).iter().filter(|l| *l == "EAN-13").count();
            let (some, all) = (json!({ "all": false }), json!({ "all": true }));
            assert_eq!(
                (rows(&bench), shown.last().unwrap().as_str()),
                (7, "All 10")
            );
            button(&mut bench, BARCODES_ROWS.as_str(), all);
            pump(&mut bench);
            let last = lines(&bench).pop().unwrap();
            assert_eq!((rows(&bench), last.as_str()), (9, "First 8"));
            button(&mut bench, BARCODES_ROWS.as_str(), some);
            pump(&mut bench);
            assert_eq!(rows(&bench), 7);

            // The long code, its row open.
            button(
                &mut bench,
                BARCODES_SHOW.as_str(),
                json!({ "row": 2, "page": 1 }),
            );
            pump(&mut bench);
            for language in ["ru", "en"] {
                run(&mut bench, "app.language", json!({ "language": language }));
                for width in [280.0, 200.0] {
                    let place = json!({ "place": "side", "width": width });
                    run(&mut bench, WINDOW_WIDTH.as_str(), place);
                    inside_the_panel(&bench);
                    let count = label_id(&bench, SIDE, "×\u{a0}2");
                    let whole = whole_width("×\u{a0}2");
                    let given = rect(&bench, count).width();
                    assert!(
                        given + 0.01 >= whole,
                        "{language}, {width}: {given} of {whole}"
                    );
                }
            }
        }
    }

    /// Simulate Seamless Print where the surface's map, the widgets and the shell
    /// meet, through the engine.
    mod seamless {
        use std::sync::atomic::{AtomicBool, AtomicUsize};

        use ifpdf_view_commands::{PointerShape, REPEAT_LINES};
        use ifpdf_view_document::Document;
        use ifpdf_view_document::testing::{boxed_pages_pdf, seamless_pdf};
        use ifpdf_view_drawing::{
            Composite, DrawError, PageBoxes, PlatesRequest, ShownInks, Tile, canceled,
        };

        use super::*;
        use crate::widgets::zoom_field::ZoomField;

        /// The engine, its plates held while the first flag is up, its composites while the second
        /// is. A picture comes from plates already in memory by composites alone, so a test that
        /// needs the picture in the making to stay in the making holds both. The last: the
        /// calls that stand at each gate now.
        #[derive(Default)]
        struct Held(AtomicBool, AtomicBool, [AtomicUsize; 2]);

        impl Held {
            /// Stands at the gate `gate` while `shut`; whether it was let through, not canceled.
            fn stand(&self, gate: usize, shut: &AtomicBool, canceled: impl Fn() -> bool) -> bool {
                if !shut.load(Ordering::SeqCst) {
                    return true;
                }
                self.2[gate].fetch_add(1, Ordering::SeqCst);
                let through = loop {
                    if !shut.load(Ordering::SeqCst) {
                        break true;
                    }
                    if canceled() {
                        break false;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                };
                self.2[gate].fetch_sub(1, Ordering::SeqCst);
                through
            }

            /// Polls until a call stands at one of `gates`: the new picture is in the making.
            fn stands(&self, bench: &mut Bench, gates: &[usize]) {
                let start = crate::hang_tests::start();
                loop {
                    bench.shell.poll();
                    if (gates.iter()).any(|gate| self.2[*gate].load(Ordering::SeqCst) > 0) {
                        return;
                    }
                    start.check("a call stands at the gate");
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        }

        impl Render for Held {
            fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
                if !self.stand(0, &self.0, || canceled(&r.cancel)) {
                    return Err(DrawError::Canceled);
                }
                EngineRender.plates(d, r)
            }

            fn composite(
                &self,
                d: &Document,
                t: &Tile,
                s: &ShownInks,
            ) -> Result<Composite, DrawError> {
                self.stand(1, &self.1, || false);
                EngineRender.composite(d, t, s)
            }

            fn swatch(&self, d: &Document, e: [u16; 4]) -> Result<[u8; 3], DrawError> {
                EngineRender.swatch(d, e)
            }

            fn from_lab(&self, d: &Document, lab: [f32; 3]) -> Result<[u8; 3], DrawError> {
                EngineRender.from_lab(d, lab)
            }

            fn to_lab(&self, d: &Document, rgb: [u8; 3]) -> Result<[f32; 3], DrawError> {
                EngineRender.to_lab(d, rgb)
            }

            fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
                EngineRender.size(d, page)
            }

            fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
                EngineRender.raster(d, page, ppi)
            }

            fn boxes(&self, d: &Document, page: usize) -> Result<PageBoxes, DrawError> {
                EngineRender.boxes(d, page)
            }
        }

        /// A page of one solid ink, its trim box of 60 × 40 mm in a bleed box of 3 mm more.
        fn solid() -> File {
            let boxes = "/MediaBox [0 0 239.81 183.12] /BleedBox [26.37 26.4 213.46 156.79] \
                         /TrimBox [34.87 34.9 204.96 148.29]";
            let content = b"1 0 0 0 k 0 0 239.81 183.12 re f".to_vec();
            let page = (boxes.to_string(), "<< >>".to_string(), content);
            File::new("seamless-solid", &boxed_pages_pdf(&[page]))
        }

        fn view(bench: &Bench) -> &ifpdf_view_commands::View {
            bench.shell.session().view(bench.window).expect("a view")
        }

        fn surface(bench: &Bench) -> Rect {
            rect(bench, bench.harness.get_widget(crate::view::SURFACE).id())
        }

        /// A rectangle of the page (points from its top left) in the window, as the surface places the
        /// picture shown: its origin on a whole pixel, the page on its raster's bottom row.
        fn placed(bench: &Bench, [left, top, right, bottom]: [f64; 4]) -> Rect {
            let (view, at) = (view(bench), surface(bench).origin());
            let [x, y] = view.origin();
            let round = |origin: f64, at: f64| (origin + at).round() - origin;
            let (dx, dy) = (round(x, at.x), round(y, at.y));
            let height = view.page_size().expect("a page")[1];
            let by = (view.shown().filter(|image| image.ppi == view.ppi())).map_or(0.0, |image| {
                f64::from(image.sheet.1) * 72.0 / f64::from(image.ppi) - height
            });
            let [a, b] = [[left, top], [right, bottom]].map(|[x, y]| {
                let [x, y] = view.area_point([x, y + by]).expect("a page");
                Point::new(x + dx, y + dy)
            });
            Rect::from_points(a, b)
        }

        /// The own frame, the middle third of the stage.
        fn own(bench: &Bench) -> [f64; 4] {
            let [left, top, right, bottom] = view(bench).copies().expect("a repeat");
            let (wide, high) = ((right - left) / 3.0, (bottom - top) / 3.0);
            [left + wide, top + high, right - wide, bottom - high]
        }

        /// The whole pixels inside a rectangle.
        fn pixels(of: Rect) -> impl Iterator<Item = (u32, u32)> {
            let [x0, y0] = [of.x0, of.y0].map(|side| side.ceil() as u32);
            let [x1, y1] = [of.x1, of.y1].map(|side| side.floor() as u32);
            (y0..y1).flat_map(move |y| (x0..x1).map(move |x| (x, y)))
        }

        /// Every pixel of the stage in sight is the solid's, not the paper's nor the gray beside it.
        fn all_solid(bench: &mut Bench, what: &str) {
            let stage = placed(bench, view(bench).copies().expect("a repeat"));
            let seen = stage.intersect(surface(bench));
            let shot = bench.harness.render();
            let at = |(x, y): (u32, u32)| {
                let [r, g, b, _] = shot.get_pixel(x, y).0;
                [r, g, b]
            };
            let middle = seen.center();
            let solid = at((middle.x as u32, middle.y as u32));
            assert!(
                solid[2] > solid[0].saturating_add(60),
                "{what}: cyan, {solid:?}"
            );
            let all = pixels(seen).count();
            let off = pixels(seen).filter(|pixel| at(*pixel) != solid).count();
            assert!(all > 200_000, "{what}: {all} pixels in sight");
            assert_eq!(off, 0, "{what}: pixels that are not the solid's, of {all}");
        }

        /// Turned a quarter and mirrored, at Fit to Window, and zoomed by 1.37 while its plates are
        /// held, the former pictures scaled: the stage has no light anywhere.
        #[test]
        fn a_solid_fills_the_turned_stage() {
            let (render, file) = (Arc::new(Held::default()), solid());
            let mut bench = bench(render.clone(), 1200, 750);
            open(&mut bench, &file);
            // This way: mirrored after a clockwise turn, the sides of the sheet do not matter.
            run(&mut bench, "view.turn.counterclockwise", json!({}));
            run(&mut bench, MIRROR.as_str(), json!({}));
            run(&mut bench, "repeat.on", json!({}));
            run(&mut bench, REPEAT_LINES.as_str(), json!({ "on": false }));
            all_solid(&mut bench, "at Fit to Window");

            render.0.store(true, Ordering::SeqCst);
            let scale = view(&bench).scale() * 1.37;
            let zoom = invocation(ZOOM_SET.as_str(), json!({ "scale": scale }));
            bench.shell.input(bench.window, Input::Run(zoom));
            render.stands(&mut bench, &[0]);
            let shown = bench.shell.shown(bench.window);
            assert!(
                shown
                    .pictures
                    .iter()
                    .all(|picture| picture.ppi != shown.ppi)
            );
            view::refresh(&mut bench.harness, &shown, bench.shell.texts());
            all_solid(&mut bench, "the former pictures, scaled");
            render.0.store(false, Ordering::SeqCst);
            pump(&mut bench);
        }

        /// Primary+G: with the lines and without, the pictures differ within a pixel of the own
        /// frame's edges alone, and in the navigator; deep in as at Fit to Window.
        #[test]
        fn the_seam_lines_lie_on_the_seams() {
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let file = File::new("seamless-lines", &seamless_pdf());
            open(&mut bench, &file);
            run(&mut bench, "repeat.on", json!({}));
            for deep in [false, true] {
                if deep {
                    run(&mut bench, ZOOM_SET.as_str(), json!({ "scale": 64.0 }));
                    let [left, top, ..] = own(&bench);
                    bring(&mut bench, [left, top]);
                }
                ran(&mut bench);
                let with = bench.harness.render();
                chord(&mut bench, Code::KeyG, "g", primary());
                assert_eq!(ran(&mut bench), [Invocation::bare(REPEAT_LINES.as_str())]);
                let without = bench.harness.render();
                let edges = placed(&bench, own(&bench));
                let differs =
                    |(x, y): &(u32, u32)| with.get_pixel(*x, *y) != without.get_pixel(*x, *y);
                let near = |(x, y): &(u32, u32)| {
                    let (x, y) = (f64::from(*x) + 0.5, f64::from(*y) + 0.5);
                    let off = [x - edges.x0, x - edges.x1, y - edges.y0, y - edges.y1];
                    off.iter().any(|off| off.abs() <= 1.0)
                };
                let changed: Vec<_> = pixels(surface(&bench)).filter(differs).collect();
                assert!(changed.len() > 1000, "{deep}: {} pixels", changed.len());
                let far: Vec<_> = changed.iter().filter(|pixel| !near(pixel)).collect();
                assert!(
                    far.is_empty(),
                    "{deep}: {} off {edges:?}, {:?}",
                    far.len(),
                    far[0]
                );
                let small = rect(&bench, navigator(&bench)[0]);
                assert!(
                    pixels(small).filter(differs).count() > 100,
                    "{deep}: the navigator"
                );
                chord(&mut bench, Code::KeyG, "g", primary());
            }
        }








        #[test]
        fn the_lines_and_the_faults_with_overhang() {
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let file = File::new("seamless-overhang-lines", &seamless_pdf());
            open(&mut bench, &file);
            run(&mut bench, "repeat.on", json!({}));
            let lend = json!({ "on": true, "horizontal": 2.0, "vertical": 0.0 });
            run(&mut bench, "repeat.overhang", lend);
            pump(&mut bench);
            let session = bench.shell.session();
            let [upright, level] = session.seam_places(bench.window).expect("the lines");
            let fold = |all: &[f64], first: fn(f64, f64) -> f64| all.iter().copied().reduce(first);
            let (left, right) = (fold(&upright, f64::min), fold(&upright, f64::max));
            let (top, bottom) = (fold(&level, f64::min), fold(&level, f64::max));
            let [left, right, top, bottom] =
                [left, right, top, bottom].map(|side| side.expect("a line"));
            let lent = 2.0 * 72.0 / 25.4;
            let lines = [left, left + lent, right - lent, right];
            for (one, place) in lines.iter().zip(&upright) {
                assert!((one - place).abs() < 1e-6, "{upright:?}");
            }
            assert_eq!(upright.len(), 4, "{upright:?}");
            let (step, high) = (right - lent - left, bottom - top);
            let seen = placed(&bench, view(&bench).copies().expect("a stage"));
            let seen = seen.intersect(surface(&bench));
            // The overlap strips of the copies, each a copy's own, in the window.
            let strips: Vec<Rect> = (-3..=3)
                .flat_map(|i| (-3..=3).map(move |j| (f64::from(i), f64::from(j))))
                .map(|(i, j)| {
                    let at = left + (i + 1.0) * step;
                    placed(&bench, [at, top + j * high, at + lent, bottom + j * high])
                })
                .filter(|strip| strip.intersect(seen).area() > 0.0)
                .collect();
            assert!(strips.len() >= 2, "{} strips in sight", strips.len());
            let both = bench.harness.render();
            run(&mut bench, "repeat.faults", json!({ "on": false }));
            pump(&mut bench);
            let lines_alone = bench.harness.render();
            run(&mut bench, REPEAT_LINES.as_str(), json!({ "on": false }));
            pump(&mut bench);
            let neither = bench.harness.render();
            let middle = |(x, y): &(u32, u32)| Point::new(f64::from(*x) + 0.5, f64::from(*y) + 0.5);
            let levels = [top, bottom].map(|y| placed(&bench, [left, y, right, y]).y0);
            let uprights = lines.map(|x| placed(&bench, [x, top, x, bottom]).x0);

            // The faults: within the strips alone, and at every place deep in them.
            let marked =
                |(x, y): &(u32, u32)| both.get_pixel(*x, *y) != lines_alone.get_pixel(*x, *y);
            let changed: Vec<(u32, u32)> = pixels(seen).filter(marked).collect();
            let far: Vec<_> = (changed.iter())
                .filter(|pixel| {
                    let at = middle(pixel);
                    !(strips.iter()).any(|strip| strip.inflate(1.0, 1.0).contains(at))
                })
                .collect();
            assert!(
                far.is_empty(),
                "{} of {} off the strips: {:?}",
                far.len(),
                changed.len(),
                &far[..far.len().min(8)]
            );
            for strip in &strips {
                let deep = strip.inset(-3.0).intersect(seen);
                let bare = pixels(deep).filter(|pixel| !marked(pixel)).count();
                assert!(
                    pixels(deep).count() > 0 && bare == 0,
                    "{bare} unmarked in {deep:?}"
                );
            }

            // The lines: along each upright line's whole length, and only on the lines.
            let drawn =
                |(x, y): &(u32, u32)| lines_alone.get_pixel(*x, *y) != neither.get_pixel(*x, *y);
            let changed: Vec<(u32, u32)> = pixels(seen).filter(drawn).collect();
            let far: Vec<_> = (changed.iter())
                .filter(|pixel| {
                    let at = middle(pixel);
                    let upright = uprights.iter().any(|x| (at.x - x).abs() <= 1.0);
                    !upright && !levels.iter().any(|y| (at.y - y).abs() <= 1.0)
                })
                .collect();
            assert!(
                far.is_empty(),
                "{} of {} off the lines: {:?}",
                far.len(),
                changed.len(),
                &far[..far.len().min(8)]
            );
            for x in &uprights {
                let rows: Vec<u32> = (seen.y0.ceil() as u32..seen.y1.floor() as u32)
                    .filter(|y| {
                        let near = (x.floor() as u32).saturating_sub(1)..=(x.ceil() as u32 + 1);
                        !near.into_iter().any(|column| {
                            (middle(&(column, *y)).x - x).abs() <= 1.0 && drawn(&(column, *y))
                        })
                    })
                    .collect();
                assert!(rows.is_empty(), "the line at {x}: {} rows bare", rows.len());
            }
        }

        /// One axis: "Above and below" at Fit to Window, the pictures with the lines
        /// and without differ within a pixel of the two level lines alone.
        #[test]
        fn the_seam_lines_of_one_axis() {
            let mut bench = bench(Arc::new(EngineRender), 600, 375);
            let file = File::new("seamless-one-axis", &seamless_pdf());
            open(&mut bench, &file);
            run(&mut bench, "repeat.on", json!({}));
            run(&mut bench, "repeat.copies", json!({ "copies": "vertical" }));
            ran(&mut bench);
            let with = bench.harness.render();
            run(&mut bench, REPEAT_LINES.as_str(), json!({ "on": false }));
            let without = bench.harness.render();
            // Three frames along, the frame across.
            let [left, top, right, bottom] = view(&bench).copies().expect("a repeat");
            let high = (bottom - top) / 3.0;
            let edges = placed(&bench, [left, top + high, right, bottom - high]);
            let differs = |(x, y): &(u32, u32)| with.get_pixel(*x, *y) != without.get_pixel(*x, *y);
            let near = |(_, y): &(u32, u32)| {
                let y = f64::from(*y) + 0.5;
                [y - edges.y0, y - edges.y1]
                    .iter()
                    .any(|off| off.abs() <= 1.0)
            };
            let changed: Vec<_> = pixels(surface(&bench)).filter(differs).collect();
            assert!(changed.len() > 300, "{} pixels", changed.len());
            let far: Vec<_> = changed.iter().filter(|pixel| !near(pixel)).collect();
            assert!(
                far.is_empty(),
                "{} off {edges:?}, {:?}",
                far.len(),
                far.first()
            );
        }

        /// The line stands on its seam: on page 3 the frame's lower edge is where Magenta of the own
        /// copy meets Cyan of the next one.
        #[test]
        fn a_seam_line_stands_where_the_color_changes() {
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let file = File::new("seamless-tall", &seamless_pdf());
            open(&mut bench, &file);
            run(&mut bench, "view.page.go", json!({ "page": 3 }));
            run(&mut bench, "repeat.on", json!({}));
            run(&mut bench, ZOOM_SET.as_str(), json!({ "scale": 64.0 }));
            let [left, _, right, bottom] = own(&bench);
            bring(&mut bench, [(left + right) / 2.0, bottom]);
            assert_eq!(view(&bench).ppi(), 4608);
            let at = surface(&bench);
            let x = at.center().x as u32;
            let column = |bench: &mut Bench| -> Vec<[u8; 4]> {
                let shot = bench.harness.render();
                let rows = at.y0.ceil() as u32..at.y1.floor() as u32;
                rows.map(|y| shot.get_pixel(x, y).0).collect()
            };
            let lined = column(&mut bench);
            run(&mut bench, REPEAT_LINES.as_str(), json!({ "on": false }));
            let plain = column(&mut bench);
            let changes: Vec<usize> = (1..plain.len())
                .filter(|row| plain[*row] != plain[row - 1])
                .collect();
            let [seam] = changes[..] else {
                panic!("one change of color: {changes:?}");
            };
            let line: Vec<usize> = (0..plain.len())
                .filter(|row| lined[*row] != plain[*row])
                .collect();
            let [row] = line[..] else {
                panic!("a line of one pixel: {line:?}");
            };
            let off = row as f64 + 0.5 - seam as f64;
            assert!(off.abs() <= 1.0, "the line {off} from the seam");
        }

        /// The list opens by a click anywhere on the choice; a gray line runs nothing; "Bleed box"
        /// changes the frame; a click on the right neighbor in the navigator goes there.
        #[test]
        fn the_frame_is_chosen_from_the_list() {
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let file = solid();
            open(&mut bench, &file);
            run(&mut bench, "repeat.on", json!({}));
            let choice = |bench: &Bench| {
                let mut bound = bench.state.bound.iter();
                bound
                    .find(|(_, _, bound)| *bound == Bound::Pick)
                    .expect("the choice")
                    .1
            };
            let list = |bench: &Bench| {
                let choice = bench.harness.get_widget_with_id(choice(bench));
                choice
                    .downcast::<ZoomField>()
                    .expect("the field")
                    .inner()
                    .list()
            };
            let wide = |bench: &Bench| {
                let [left, _, right, _] = own(bench);
                right - left
            };
            let before = wide(&bench);
            let field = rect(&bench, choice(&bench));
            click_at(&mut bench, (field.x0 + 10.0, field.center().y));
            let row = |bench: &Bench, row: usize| {
                let list = list_box(bench, list(bench).expect("the list is open"));
                (list.x0 + 60.0, list.y0 + 4.0 + 24.0 * row as f64 + 12.0)
            };
            ran(&mut bench);
            let crop = row(&bench, 2);
            click_at(&mut bench, crop);
            assert_eq!(ran(&mut bench), [], "not in the file");
            let bleed = row(&bench, 1);
            click_at(&mut bench, bleed);
            assert_eq!(
                ran(&mut bench),
                [invocation("repeat.by", json!({ "frame": "bleed" }))]
            );
            assert_eq!(list(&bench), None, "the pick closes the list");
            let by = wide(&bench) - before;
            assert!((by - 17.0).abs() < 0.1, "3 mm more each side: {by} points");

            run(&mut bench, ZOOM_SET.as_str(), json!({ "scale": 20.0 }));
            let [left, top, right, bottom] = view(&bench).copies().expect("a repeat");
            let small = rect(&bench, navigator(&bench)[0]);
            let per = ((small.width() - 12.0) / (right - left))
                .min((small.height() - 12.0) / (bottom - top));
            let neighbor = small.center() + Vec2::new(wide(&bench) * per, 0.0);
            click_at(&mut bench, (neighbor.x, neighbor.y));
            let view = view(&bench);
            let area = view.area();
            let [x, y] = (view.page_point([area.width / 2.0, area.height / 2.0])).expect("a page");
            let [middle, level] = [(left + right) / 2.0 + wide(&bench), (top + bottom) / 2.0];
            let off = (x - middle).hypot(y - level) * per;
            assert!(
                off <= 1.5,
                "{off} pixels of the navigator from the neighbor's middle"
            );
        }

        /// A primary press, move or release straight to the shell at a point of the window.
        fn to_shell(bench: &mut Bench, kind: PointerKind, at: Point) {
            let origin = surface(bench).origin();
            let button = matches!(kind, PointerKind::Down | PointerKind::Up)
                .then_some(ifpdf_view_commands::Button::Primary);
            let event = PointerEvent {
                kind,
                button,
                mods: Mods::NONE,
                surface: ifpdf_view_commands::SurfacePoint {
                    x: at.x - origin.x,
                    y: at.y - origin.y,
                },
                page: None,
            };
            bench.shell.input(bench.window, Input::Pointer(event));
        }

        /// A point of the page, points from its top left, in the window.
        fn on_page(bench: &Bench, page: [f64; 2]) -> Point {
            let area = view(bench).area_point(page).expect("a page");
            super::lent::on_window(bench, area)
        }

        /// the own frame's sides, Custom chosen and the lines shown, at Fit.
        /// The pointer beside a side and at a corner; a drag with the plates held draws the side in
        /// the hand under the pointer while the former picture stands, and its release runs
        /// `repeat.own` once; Escape gives the frame back; with the lines hidden or a file's box
        /// the press is the Tape Measure's, under Space the Hand's.
        #[test]
        fn the_sides_are_dragged() {
            let render = Arc::new(Held::default());
            let mut bench = bench(render.clone(), 1200, 750);
            let file = File::new("seamless-sides", &seamless_pdf());
            open(&mut bench, &file);
            run(
                &mut bench,
                TOOL_PICK.as_str(),
                json!({ "id": ifpdf_view_commands::TAPE }),
            );
            run(&mut bench, "repeat.on", json!({}));
            run(&mut bench, "repeat.by", json!({ "frame": "custom" }));
            ran(&mut bench);
            let shape = |bench: &Bench| bench.shell.shape(bench.window);
            let [_, top, right, bottom] = own(&bench);
            let side = on_page(&bench, [right, (top + bottom) / 2.0]) + Vec2::new(3.0, 0.0);
            to_shell(&mut bench, PointerKind::Move, side);
            assert_eq!(shape(&bench), PointerShape::EdgeUpright);
            let corner = on_page(&bench, [right, top]);
            to_shell(&mut bench, PointerKind::Move, corner);
            assert_eq!(shape(&bench), PointerShape::Move);

            // The plates and the composites held: the next frame has the side under the pointer, the
            // former picture. Holding the plates alone left it to the clock: the new frame's
            // picture came from the plates in memory by composites, about 70 ms after the press on
            // an idle machine, before the check.
            let (before, per) = (
                bench.shell.shown(bench.window).pictures,
                view(&bench).scale(),
            );
            assert!(!before.is_empty(), "a picture");
            to_shell(&mut bench, PointerKind::Down, side);
            render.0.store(true, Ordering::SeqCst);
            render.1.store(true, Ordering::SeqCst);
            for dx in [10.0, 20.0, 30.0] {
                to_shell(&mut bench, PointerKind::Move, side + Vec2::new(dx, 0.0));
                bench.shell.poll();
            }
            render.stands(&mut bench, &[0, 1]);
            assert_eq!(shape(&bench), PointerShape::EdgeUpright, "in the hand");
            let shown = bench.shell.shown(bench.window);
            let stands =
                (shown.pictures.iter()).any(|now| before.iter().any(|was| Arc::ptr_eq(was, now)));
            assert!(stands, "the former picture stands");
            view::refresh(&mut bench.harness, &shown, bench.shell.texts());
            let image = bench.harness.render();
            let seam = bench.shell.session().seam_rgb();
            let at = side + Vec2::new(27.0, 0.0);
            let lined = (-2..=2).any(|dx| {
                let x = (at.x.floor() as i64 + dx) as u32;
                image.get_pixel(x, at.y as u32).0[..3] == seam
            });
            assert!(lined, "the side in the hand at {at:?}");
            render.0.store(false, Ordering::SeqCst);
            render.1.store(false, Ordering::SeqCst);
            to_shell(&mut bench, PointerKind::Up, side + Vec2::new(30.0, 0.0));
            pump(&mut bench);
            let own_run = ran(&mut bench);
            assert_eq!(own_run.len(), 1, "{own_run:?}");
            assert_eq!(own_run[0].id, "repeat.own");
            let moved = own(&bench)[2];
            assert!(
                (moved - right - 30.0 / per).abs() < 1e-3,
                "{moved} for {right} + 30 px at {per}"
            );

            // Escape: the frame as at the press, nothing run.
            let was = own(&bench);
            let side = on_page(&bench, [was[2], (top + bottom) / 2.0]) + Vec2::new(3.0, 0.0);
            to_shell(&mut bench, PointerKind::Down, side);
            to_shell(&mut bench, PointerKind::Move, side + Vec2::new(20.0, 0.0));
            pump(&mut bench);
            named(&mut bench, NamedKey::Escape);
            to_shell(&mut bench, PointerKind::Up, side + Vec2::new(20.0, 0.0));
            pump(&mut bench);
            assert_eq!(own(&bench), was, "the frame as at the press");
            assert_eq!(ran(&mut bench), [], "nothing run");

            // The lines hidden, then the trim box: the Tape Measure's line. Under Space: the Hand.
            // The held line as the Tape Measure draws it.
            let tape = |bench: &Bench| {
                let overlay = bench.shell.shown(bench.window).overlay;
                (overlay.iter())
                    .any(|mark| matches!(mark.shape, ifpdf_view_commands::Shape::Line(..)))
            };
            let drag = |bench: &mut Bench| {
                let [_, top, right, bottom] = own(bench);
                let side = on_page(bench, [right, (top + bottom) / 2.0]) + Vec2::new(3.0, 0.0);
                to_shell(bench, PointerKind::Down, side);
                to_shell(bench, PointerKind::Move, side + Vec2::new(40.0, 0.0));
                to_shell(bench, PointerKind::Up, side + Vec2::new(40.0, 0.0));
                pump(bench);
            };
            for (setting, value) in [
                (REPEAT_LINES.as_str(), json!({ "on": false })),
                ("repeat.by", json!({ "frame": "trim" })),
            ] {
                run(&mut bench, setting, value);
                run(&mut bench, "tape.clear", json!({}));
                ran(&mut bench);
                let was = own(&bench);
                drag(&mut bench);
                assert!(tape(&bench), "{setting}: the Tape Measure's line");
                assert_eq!(own(&bench), was, "{setting}: the frame stays");
                run(&mut bench, REPEAT_LINES.as_str(), json!({ "on": true }));
            }
            run(&mut bench, "repeat.by", json!({ "frame": "custom" }));
            run(&mut bench, "tape.clear", json!({}));
            let (was, origin) = (own(&bench), view(&bench).origin());
            super::lent::space(&mut bench, true);
            drag(&mut bench);
            super::lent::space(&mut bench, false);
            assert_eq!(own(&bench), was, "Space: the frame stays");
            assert!(!tape(&bench), "Space: no line");
            assert_ne!(view(&bench).origin(), origin, "Space: the page dragged");
        }

        /// The text area of the repeat's number field of `id` and the key `side`.
        fn amount_area(bench: &Bench, (id, side): (&str, &str)) -> WidgetId {
            let line = (bench.state.bound.iter()).find_map(|(_, widget, bound)| match bound {
                Bound::Amount { run, key, .. } if run.id == id && key == side => Some(*widget),
                _ => None,
            });
            count_area(bench, line.expect("the field"))
        }

        /// `text` typed into the repeat's number field of `field`, its command and
        /// its key, then Enter: what ran.
        fn edit_amount(bench: &mut Bench, field: (&str, &str), text: &str) -> Vec<Invocation> {
            ran(bench);
            let area = amount_area(bench, field);
            click(bench, area);
            type_text(bench, text);
            named(bench, NamedKey::Enter);
            ran(bench)
        }

        /// the repeat's lines in their order, top to bottom: the kinds
        /// of their widgets and the commands they run.
        fn repeat_lines(bench: &Bench) -> Vec<String> {
            let mut lines: Vec<(f64, f64, String)> = (bench.state.bound.iter())
                .filter(|(part, _, _)| *part == Part::Sections)
                .filter_map(|(_, widget, bound)| {
                    let name = match bound {
                        Bound::Pick => "pick".to_string(),
                        Bound::Run(run) if run.id == "repeat.by" => "file's box".to_string(),
                        Bound::Run(run) if run.id.starts_with("repeat.") => {
                            let skip = ["repeat.on", "repeat.color"].contains(&run.id.as_str());
                            (!skip).then(|| run.id.clone())?
                        }
                        Bound::Amount { run, key, .. } => format!("{} {key}", run.id),
                        _ => return None,
                    };
                    let at = rect(bench, *widget);
                    Some((at.y0, at.x0, name))
                })
                .collect();
            lines.sort_by(|a, b| a.partial_cmp(b).expect("numbers"));
            lines.into_iter().map(|(_, _, name)| name).collect()
        }






        #[test]
        fn the_side_under_the_pointer_is_lit() {
            let render = Arc::new(Held::default());
            let mut bench = bench(render, 1200, 750);
            let file = File::new("seamless-lit", &seamless_pdf());
            open(&mut bench, &file);
            run(&mut bench, "repeat.on", json!({}));
            run(&mut bench, "repeat.by", json!({ "frame": "custom" }));
            ran(&mut bench);
            let [left, top, right, bottom] = own(&bench);
            let level = (top + bottom) / 2.0;
            let line = on_page(&bench, [right, level]);
            let middle = on_page(&bench, [(left + right) / 2.0, level]);
            let long = on_page(&bench, [right, bottom]).y - on_page(&bench, [right, top]).y;
            // The places where the window's picture with the pointer at `at` differs from the one
            // with it in the frame's middle.
            let apart = |bench: &mut Bench, at: Point| {
                let mut picture = |at: Point| {
                    to_shell(bench, PointerKind::Move, at);
                    pump(bench);
                    let shown = bench.shell.shown(bench.window);
                    view::refresh(&mut bench.harness, &shown, bench.shell.texts());
                    bench.harness.render()
                };
                let (away, lit) = (picture(middle), picture(at));
                let width = away.width() as usize;
                let pairs = away.as_raw().chunks(4).zip(lit.as_raw().chunks(4));
                let places = pairs.enumerate().filter(|(_, (one, other))| one != other);
                (places.map(|(n, _)| ((n % width) as u32, (n / width) as u32))).collect::<Vec<_>>()
            };
            let beside = line + Vec2::new(2.0, 0.0);
            let lit = apart(&mut bench, beside);
            let off: Vec<_> = (lit.iter())
                .filter(|(x, _)| (f64::from(*x) + 0.5 - line.x).abs() > 2.0)
                .collect();
            assert!(
                off.is_empty(),
                "{} apart off the side: {:?}",
                off.len(),
                &off[..off.len().min(8)]
            );
            assert!(
                lit.len() as f64 > long,
                "{} apart, the side {long} long",
                lit.len()
            );
            run(&mut bench, "repeat.lines", json!({ "on": false }));
            assert_eq!(apart(&mut bench, beside), [], "the lines hidden");
        }

        /// the lines in their order; the four amounts are lengths, the
        /// key `units`; a gray one has its reason as its tip and takes no focus; File's Box changes
        /// the frame by a click; with Custom's own frame kept the plate trim's lines are gone;
        /// Custom's line fits the panel at its least width in Russian.
        #[test]
        fn the_repeat_panel() {
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let file = File::new("seamless-panel", &seamless_pdf());
            open(&mut bench, &file);
            run(&mut bench, "repeat.on", json!({}));
            run(&mut bench, "repeat.trim", json!({ "on": true }));
            run(&mut bench, "repeat.overhang", json!({ "on": true }));
            pump(&mut bench);
            let all = [
                "pick",
                "pick",
                "repeat.stagger",
                "repeat.trim",
                "repeat.trim horizontal",
                "repeat.trim vertical",
                "repeat.overhang",
                "repeat.overhang horizontal",
                "repeat.overhang vertical",
                "repeat.lines",
                "repeat.faults",
            ];
            assert_eq!(repeat_lines(&bench), all);
            let lengths: Vec<_> = (bench.state.bound.iter())
                .filter_map(|(_, _, bound)| match bound {
                    Bound::Amount { run, length, .. } if run.id.starts_with("repeat.") => {
                        Some(length.as_ref().map(|(field, _)| field.key.clone()))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(lengths, vec![Some("units".to_string()); 4], "lengths");

            // One axis: Overhang left and right is gray, its reason its tip, and takes no focus.
            run(&mut bench, "repeat.copies", json!({ "copies": "vertical" }));
            pump(&mut bench);
            let gray = (bench.state.bound.iter()).find_map(|(_, widget, bound)| match bound {
                Bound::Amount { run, key, .. }
                    if run.id == "repeat.overhang" && key == "horizontal" =>
                {
                    Some(*widget)
                }
                _ => None,
            });
            let gray = gray.expect("Overhang left and right");
            let line = rect(&bench, gray);
            let mark = (bench.state.bound.iter()).find(|(_, widget, bound)| {
                *bound == Bound::Tip
                    && (line.y0..=line.y1).contains(&rect(&bench, *widget).center().y)
            });
            let mark = mark.expect("the gray line's mark").1;
            rest_on(&mut bench, mark);
            let tip = tooltip(&mut bench, mark).map(|(text, _)| text);
            assert_eq!(tip.as_deref(), Some("The copies do not meet on this side."));
            let area = bench.harness.get_widget_with_id(gray);
            let area = area.downcast::<Amount>().expect("an amount").inner().area();
            click(&mut bench, area);
            assert_ne!(bench.harness.focused_widget_id(), Some(area), "no focus");
            run(&mut bench, "repeat.copies", json!({ "copies": "all" }));

            // Custom: its width and height, then the hint with File's Box; the plate trim's
            // lines while no own frame is kept, for Custom begins as the box with its trim; none
            // once one is.
            let trimmed = own(&bench);
            run(&mut bench, "repeat.by", json!({ "frame": "custom" }));
            pump(&mut bench);
            let sizes = [
                "pick",
                "repeat.size width",
                "repeat.size height",
                "file's box",
            ];
            let begun = [&sizes[..], &all[1..]].concat();
            assert_eq!(
                repeat_lines(&bench),
                begun,
                "the trim's lines, no own frame"
            );
            let [left, top, right, bottom] = trimmed;
            let user = |at: [f64; 2]| {
                let view = view(&bench);
                (view.area_point(at))
                    .and_then(|at| view.user_point(at))
                    .expect("on the stage")
            };
            let (a, b) = (
                user([left + 5.0, top + 5.0]),
                user([right - 5.0, bottom - 5.0]),
            );
            let page = json!({
                "page": 1,
                "left": a.x.min(b.x),
                "bottom": a.y.min(b.y),
                "right": a.x.max(b.x),
                "top": a.y.max(b.y),
            });
            run(&mut bench, "repeat.own", json!({ "rect": page }));
            ran(&mut bench);
            assert_ne!(own(&bench), trimmed, "the own frame");
            let custom = [
                "pick",
                "repeat.size width",
                "repeat.size height",
                "file's box",
                "pick",
                "repeat.stagger",
                "repeat.overhang",
                "repeat.overhang horizontal",
                "repeat.overhang vertical",
                "repeat.lines",
                "repeat.faults",
            ];
            assert_eq!(repeat_lines(&bench), custom, "the trim's lines gone");
            // editing Width runs `repeat.size`.
            let size = json!({ "width": 50, "units": "mm" });
            let edited = edit_amount(&mut bench, ("repeat.size", "width"), "50");
            assert_eq!(edited, [invocation("repeat.size", size)], "Width");
            let button = bound(
                &bench,
                Part::Sections,
                "repeat.by",
                json!({ "frame": "trim" }),
            );
            click(&mut bench, button);
            assert_eq!(
                ran(&mut bench),
                [invocation("repeat.by", json!({ "frame": "trim" }))]
            );
            assert_eq!(own(&bench), trimmed, "File's Box: the box, trimmed again");

            // Custom's size line and File's Box in Russian at the panel's least width.
            run(&mut bench, "repeat.by", json!({ "frame": "custom" }));
            run(&mut bench, "app.language", json!({ "language": "ru" }));
            fits_the_panel(&mut bench);
            assert_eq!(repeat_lines(&bench), custom, "in Russian");

            // the faults' line runs its own command, the lines hidden.
            run(&mut bench, "repeat.lines", json!({ "on": false }));
            pump(&mut bench);
            bound(
                &bench,
                Part::Sections,
                "repeat.faults",
                json!({ "on": false }),
            );
        }





        #[test]
        fn a_line_pressed_that_a_typed_width_takes_away() {
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let file = File::new("seamless-typed", &seamless_pdf());
            open(&mut bench, &file);
            run(&mut bench, "repeat.on", json!({}));
            run(&mut bench, "repeat.trim", json!({ "on": true }));
            run(&mut bench, "repeat.overhang", json!({ "on": true }));
            run(&mut bench, "repeat.by", json!({ "frame": "custom" }));
            pump(&mut bench);
            ran(&mut bench);
            let off = json!({ "on": false });
            let trim = bound(&bench, Part::Sections, "repeat.trim", off.clone());
            let area = amount_area(&bench, ("repeat.size", "width"));
            click(&mut bench, area);
            typed_in(&mut bench, "50");
            click_applied(&mut bench, trim);
            let size = json!({ "width": 50, "units": "mm" });
            let want = [
                invocation("repeat.size", size),
                invocation("repeat.trim", off),
            ];
            assert_eq!(ran(&mut bench), want);
            assert!(!repeat_lines(&bench).contains(&"repeat.trim".to_string()));
        }

        /// Staggered cut after Copies; while on, Die line in place of
        /// the plate trim's lines, Overhang's kept, and its note on page 3, where the cut is
        /// not in effect, in Russian at the panel's least width; with no technical ink the switch
        /// is gray. By ink…, the box: Ink and Frame, Staggered cut and Overhang, no
        /// plate trim; the shape: its step in place of both, gray on page 3, where it is open, at
        /// the panel's least width in both languages; Step height runs `repeat.step`.
        #[test]
        fn the_staggered_cut_in_the_panel() {
            use ifpdf_view_document::testing::staggered_pdf;
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let file = File::new("seamless-stagger-panel", &staggered_pdf());
            open(&mut bench, &file);
            run(&mut bench, "repeat.on", json!({}));
            run(&mut bench, "repeat.trim", json!({ "on": true }));
            run(&mut bench, "repeat.overhang", json!({ "on": true }));
            pump(&mut bench);
            let off = [
                "pick",
                "pick",
                "repeat.stagger",
                "repeat.trim",
                "repeat.trim horizontal",
                "repeat.trim vertical",
                "repeat.overhang",
                "repeat.overhang horizontal",
                "repeat.overhang vertical",
                "repeat.lines",
                "repeat.faults",
            ];
            assert_eq!(repeat_lines(&bench), off);
            ran(&mut bench);
            let on = json!({ "on": true });
            let switch = bound(&bench, Part::Sections, "repeat.stagger", on.clone());
            click(&mut bench, switch);
            assert_eq!(ran(&mut bench), [invocation("repeat.stagger", on.clone())]);
            pump(&mut bench);
            let cut = [
                "pick",
                "pick",
                "repeat.stagger",
                "pick",
                "repeat.overhang",
                "repeat.overhang horizontal",
                "repeat.overhang vertical",
                "repeat.lines",
                "repeat.faults",
            ];
            assert_eq!(repeat_lines(&bench), cut);
            // The cut alone marks its gaps and overlaps: the line stays with Overhang off.
            run(&mut bench, "repeat.overhang", json!({ "on": false }));
            pump(&mut bench);
            let alone: Vec<&str> = cut
                .iter()
                .copied()
                .filter(|line| !line.starts_with("repeat.overhang "))
                .collect();
            assert_eq!(repeat_lines(&bench), alone, "the cut, Overhang off");
            run(&mut bench, "repeat.overhang", json!({ "on": true }));
            pump(&mut bench);
            run(&mut bench, "view.page.go", json!({ "page": 3 }));
            run(&mut bench, "app.language", json!({ "language": "ru" }));
            fits_the_panel(&mut bench);
            assert_eq!(repeat_lines(&bench), cut, "in Russian");
            pump(&mut bench);
            let text = |id: &str, args: &[(&'static str, String)]| {
                let (ru, key) = (ifpdf_view_commands::Language::RUSSIAN, TextKey::message(id));
                bench.shell.texts().get(&ru, &key, args).expect("the text")
            };
            let (die, note) = (
                text("repeat-die", &[]),
                text("repeat-die-open", &[("ink", "Die cut".to_string())]),
            );
            let shown = labels(&bench, SIDE);
            let at = |text: &String| shown.iter().position(|one| one == text);
            let (die, note) = (at(&die), at(&note));
            assert!(
                die.is_some() && note > die,
                "the note after Die line: {shown:?}"
            );

            // By ink… by Die cut, the list's first: the box, then the shape.
            run(&mut bench, "app.language", json!({ "language": "en" }));
            run(&mut bench, "view.page.go", json!({ "page": 1 }));
            run(&mut bench, "repeat.by", json!({ "frame": "ink" }));
            pump(&mut bench);
            let boxed = [
                "pick",
                "pick",
                "pick",
                "pick",
                "repeat.stagger",
                "pick",
                "repeat.overhang",
                "repeat.overhang horizontal",
                "repeat.overhang vertical",
                "repeat.lines",
                "repeat.faults",
            ];
            assert_eq!(repeat_lines(&bench), boxed, "By ink…, the box");
            run(&mut bench, "repeat.ink", json!({ "shape": true }));
            pump(&mut bench);
            let shaped = [
                "pick",
                "pick",
                "pick",
                "repeat.step width",
                "repeat.step height",
                "pick",
                "repeat.lines",
                "repeat.faults",
            ];
            assert_eq!(repeat_lines(&bench), shaped, "By ink…, the shape");
            // under the shape its gaps are marked, Overhang off too.
            run(&mut bench, "repeat.overhang", json!({ "on": false }));
            pump(&mut bench);
            assert_eq!(repeat_lines(&bench), shaped, "the shape, Overhang off");
            run(&mut bench, "repeat.overhang", json!({ "on": true }));
            pump(&mut bench);
            fits_the_panel(&mut bench);
            let step = json!({ "height": 40, "units": "mm" });
            let edited = edit_amount(&mut bench, ("repeat.step", "height"), "40");
            assert_eq!(edited, [invocation("repeat.step", step)], "Step height");
            run(&mut bench, "view.page.go", json!({ "page": 3 }));
            run(&mut bench, "app.language", json!({ "language": "ru" }));
            fits_the_panel(&mut bench);
            assert_eq!(repeat_lines(&bench), shaped, "open, in Russian");
            run(&mut bench, "repeat.by", json!({ "frame": "trim" }));

            let plain = File::new("seamless-stagger-plain", &seamless_pdf());
            open(&mut bench, &plain);
            run(&mut bench, "repeat.stagger", json!({ "on": false }));
            pump(&mut bench);
            ran(&mut bench);
            let switch = bound(&bench, Part::Sections, "repeat.stagger", on);
            click(&mut bench, switch);
            assert_eq!(ran(&mut bench), [], "no technical ink: gray");
        }

        /// page 2 at Fit, its cut in effect, page 1's in three
        /// panels sharing edges: every pixel of the seam color lies within 1 logical pixel of
        /// page 1's outline in the own copy: none on the frame's edges, the window, the square or
        /// its two lines.
        #[test]
        fn the_seam_lines_follow_the_cut() {
            use ifpdf_view_document::testing::{STAGGERED_DIE, staggered_pdf};
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let file = File::new("seamless-stagger-lines", &staggered_pdf());
            open(&mut bench, &file);
            run(&mut bench, "view.page.go", json!({ "page": 2 }));
            run(&mut bench, "repeat.on", json!({}));
            run(
                &mut bench,
                "repeat.stagger",
                json!({ "on": true, "ink": "Die cut" }),
            );
            ran(&mut bench);
            pump(&mut bench);
            let cut = bench.shell.session().seam_cut(bench.window);
            assert!(cut.is_some(), "the cut");
            let pt = |mm: f64| mm * 72.0 / 25.4;
            let corners: Vec<Point> = (STAGGERED_DIE.iter())
                .map(|&[x, y]| placed(&bench, [pt(x), pt(y), pt(x), pt(y)]).origin())
                .collect();
            let distance = |p: Point| {
                let edges = corners.iter().zip(corners.iter().cycle().skip(1));
                let to = |(a, b): (&Point, &Point)| {
                    let (ab, ap) = (*b - *a, p - *a);
                    let t = (ap.dot(ab) / ab.hypot2()).clamp(0.0, 1.0);
                    (p - (*a + ab * t)).hypot()
                };
                edges.map(to).fold(f64::INFINITY, f64::min)
            };
            let image = bench.harness.render();
            let [r, g, b] = bench.shell.session().seam_rgb();
            let seam: Vec<(u32, u32)> = pixels(surface(&bench))
                .filter(|(x, y)| image.get_pixel(*x, *y).0[..3] == [r, g, b])
                .collect();
            let far: Vec<_> = (seam.iter())
                .map(|&(x, y)| {
                    (
                        x,
                        y,
                        distance(Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5)),
                    )
                })
                .filter(|(.., off)| *off > 1.0)
                .collect();
            assert!(
                seam.len() > 500 && far.is_empty(),
                "{} of {}: {:?}",
                far.len(),
                seam.len(),
                &far[..far.len().min(8)]
            );
        }

        /// the scene of the seam lines in the navigator: they lie on page 1's outline in
        /// the middle copy, along each of its edges, by the stage's corner and not the page's.
        #[test]
        fn the_navigators_lines_follow_the_cut() {
            use ifpdf_view_document::testing::{STAGGERED_DIE, staggered_pdf};
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let file = File::new("navigator-stagger-lines", &staggered_pdf());
            open(&mut bench, &file);
            run(&mut bench, "view.page.go", json!({ "page": 2 }));
            run(&mut bench, "repeat.on", json!({}));
            run(
                &mut bench,
                "repeat.stagger",
                json!({ "on": true, "ink": "Die cut" }),
            );
            ran(&mut bench);
            pump(&mut bench);
            assert!((bench.shell.session().seam_cut(bench.window)).is_some());
            let box_ = rect(&bench, navigator(&bench)[0]);
            let per = per_point(&bench);
            let [left, top, right, bottom] = view(&bench).stage().expect("a stage");
            let sides = Vec2::new(right - left, bottom - top) * per;
            assert!(sides.x <= box_.width() - 12.0, "as high as the box");
            let corner = box_.center() - sides / 2.0;
            let pt = |mm: f64| mm * 72.0 / 25.4;
            let corners: Vec<Point> = (STAGGERED_DIE.iter())
                .map(|&[x, y]| corner + Vec2::new(pt(x) - left, pt(y) - top) * per)
                .collect();
            let edges = || corners.iter().zip(corners.iter().cycle().skip(1));
            let off = |p: Point, (a, b): (&Point, &Point)| {
                let (ab, ap) = (*b - *a, p - *a);
                let t = (ap.dot(ab) / ab.hypot2()).clamp(0.0, 1.0);
                (p - (*a + ab * t)).hypot()
            };
            let image = bench.harness.render();
            let [r, g, b] = bench.shell.session().seam_rgb();
            let seam: Vec<Point> = pixels(box_)
                .filter(|(x, y)| image.get_pixel(*x, *y).0[..3] == [r, g, b])
                .map(|(x, y)| Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5))
                .collect();
            for p in &seam {
                let near = edges().any(|edge| off(*p, edge) <= 1.0);
                assert!(near, "{p:?} off the outline {corners:?}");
            }
            for edge in edges() {
                let drawn = seam.iter().any(|p| off(*p, edge) <= 1.0);
                assert!(drawn, "no line along {edge:?}, {} in all", seam.len());
            }
        }

        /// The window with the repeat on: its icon, the list, the colors, the lines, the copies in
        /// the navigator.
        #[test]
        fn the_repeat_in_the_frame() {
            let mut bench = bench(Arc::new(EngineRender), 1200, 750);
            let file = File::new("seamless", &seamless_pdf());
            open(&mut bench, &file);
            run(&mut bench, "repeat.on", json!({}));
            bench.harness.mouse_move(DOCUMENT);
            pump(&mut bench);
            assert_render_snapshot!(bench.harness, "repeat_1_on");
        }
    }

    /// the window of a program whose Document and Navigator cannot be used, on a page that
    /// has both: neither the strip nor the side panel has a trace of them.
    #[test]
    fn the_window_without_two_panels() {
        use crate::testing::acme::{Provider, Says};
        struct Program;
        impl Extension for Program {
            fn name(&self) -> &'static str {
                "program"
            }

            fn register(&self, r: &mut Registrar) -> Result<(), ifpdf_view_commands::Error> {
                let gone = ["view.document", "view.navigator"];
                r.availability(Provider::saying(Says {
                    built_in: gone.to_vec(),
                    unavailable: gone.to_vec(),
                    ..Default::default()
                }))
            }
        }
        let mut bench = bench_with(Arc::new(EngineRender), 1200, 750, &[&Program]);
        let file = File::new("two-gone", &three_pages());
        open(&mut bench, &file);
        assert_render_snapshot!(bench.harness, "unavailable_1_window");
    }

    /// a Braille cell, one in a red frame, and an empty one in a frame beside it.
    #[test]
    fn a_framed_braille_cell() {
        use ifpdf_view_commands::{BrailleCell, CellLook};
        let (bench, _file) = zoom_bench("framed cell");
        let cell = |dots, under: &str, framed| BrailleCell {
            dots,
            under: under.to_string(),
            look: CellLook::Letter,
            framed,
        };
        let content = Content::Braille {
            label: Text::Plain("ab".to_string()),
            cells: vec![cell(1, "a", false), cell(3, "b", true), cell(0, "", true)],
        };
        let line = crate::content::build(bench.shell.texts(), &content, false, &mut Vec::new());
        let mut params = TestHarnessParams::default();
        params.window_size = (56, 42).into();
        params.background_color = crate::panel_window::WINDOW;
        let line = masonry::core::NewWidget::new(masonry::widgets::SizedBox::new(line));
        let mut window = TestHarness::create_with(default_property_set(), line, params);
        assert_render_snapshot!(window, "braille_4_framed_cell");
    }

    /// what F1 and the "?" buttons ask the help for. The tool
    /// alone; a check on with the focus on the document: the check; the focus in a panel with a
    /// check on: the panel; no document window: Start. Each shown section's "?" asks for its panel,
    /// the options bar's for the tool, Quality Control's for the check that is on, else for itself.
    #[test]
    fn help_context() {
        use ifpdf_view_commands::HELP_SHOW;
        let (mut bench, _file) = zoom_bench("help context");
        let asks = |bench: &mut Bench| {
            let session = bench.shell.session();
            let check = session
                .view(bench.window)
                .and_then(ifpdf_view_commands::View::check);
            super::help_context(Some((&mut bench.harness, &bench.state)), check)
        };
        let help = |page: &str| json!({ "page": page });
        let tool = (bench.shell.session().tool(bench.window))
            .expect("a current tool")
            .to_string();
        assert_eq!(asks(&mut bench), format!("tool:{tool}"));
        bound(
            &bench,
            Part::Options,
            HELP_SHOW.as_str(),
            help(&format!("tool:{tool}")),
        );
        let sections = (bench.state.last.as_ref().expect("a frame shown").sections)
            .iter()
            .map(|section| section.id)
            .collect::<Vec<_>>();
        assert!(sections.contains(&QUALITY), "{sections:?}");
        for id in sections {
            bound(
                &bench,
                Part::Sections,
                HELP_SHOW.as_str(),
                help(&format!("panel:{id}")),
            );
        }

        run(
            &mut bench,
            CHECK_PICK.as_str(),
            json!({ "id": COVERAGE, "on": true }),
        );
        assert_eq!(asks(&mut bench), format!("check:{COVERAGE}"));
        let checked = help(&format!("check:{COVERAGE}"));
        bound(&bench, Part::Sections, HELP_SHOW.as_str(), checked);
        let (_, area) = amount(&bench);
        assert!(
            bench.harness.focus_text(area),
            "the limit's field takes the focus"
        );
        assert_eq!(asks(&mut bench), format!("panel:{QUALITY}"));

        let none = None::<(&mut TestHarness<FrameRoot>, &FrameState)>;
        assert_eq!(super::help_context(none, None), ifpdf_view_help::START);
    }

    /// The pages in small.
    mod thumbnails {
        use std::sync::Mutex;

        use ifpdf_view_document::Document;
        use ifpdf_view_document::testing::boxed_pages_pdf;
        use ifpdf_view_drawing::{
            Composite, DrawError, Kind, Omission, PageBoxes, PageNotes, PlatesRequest, ShownInks,
            Tile,
        };
        use masonry::accesskit::{Action, ActionRequest, TreeId};

        use super::*;

        /// The stub's pictures at the sizes the engine reads in the document; the pages asked for,
        /// each with its ppi.
        #[derive(Default)]
        struct Paged {
            asked: Mutex<Vec<(usize, u32)>>,
            /// The document drawn last.
            document: Mutex<Option<Document>>,
            /// The page that comes with an object left out.
            left_out: Option<usize>,
            /// Holds the reading of the shapes after those read at once.
            rest: Mutex<()>,
        }

        impl Render for Paged {
            fn plates_noted(
                &self,
                d: &Document,
                r: &PlatesRequest,
            ) -> Result<(Vec<Tile>, PageNotes), DrawError> {
                let fill = || Omission::new(Kind::Fill, "operands", "test.lost", "not drawn");
                let left_out = (self.left_out == Some(r.page)).then(fill);
                let notes = PageNotes::default().with_omissions(left_out, []);
                Ok((self.plates(d, r)?, notes))
            }

            fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
                let mut asked = self.asked.lock().expect("whole");
                asked.push((r.page, r.ppi));
                drop(asked);
                *self.document.lock().expect("whole") = Some(d.clone());
                let raster = self.raster(d, r.page, r.ppi)?;
                ifpdf_view_drawing::testing::plates(d.hash(), raster, r)
            }

            fn composite(
                &self,
                d: &Document,
                t: &Tile,
                s: &ShownInks,
            ) -> Result<Composite, DrawError> {
                Stub.composite(d, t, s)
            }

            fn swatch(&self, d: &Document, e: [u16; 4]) -> Result<[u8; 3], DrawError> {
                Stub.swatch(d, e)
            }

            fn from_lab(&self, d: &Document, lab: [f32; 3]) -> Result<[u8; 3], DrawError> {
                Stub.from_lab(d, lab)
            }

            fn to_lab(&self, d: &Document, rgb: [u8; 3]) -> Result<[f32; 3], DrawError> {
                Stub.to_lab(d, rgb)
            }

            fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
                let _rest = (page > 4096).then(|| self.rest.lock().expect("whole"));
                EngineRender.size(d, page)
            }

            fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
                EngineRender.raster(d, page, ppi)
            }

            fn boxes(&self, d: &Document, page: usize) -> Result<PageBoxes, DrawError> {
                EngineRender.boxes(d, page)
            }
        }

        /// A document with a page for each of `pages`, its boxes and turn as they are written.
        fn paged(name: &str, pages: impl IntoIterator<Item = String>) -> File {
            let page = |keys: String| (keys, "<< >>".to_string(), Vec::new());
            let pages: Vec<_> = pages.into_iter().map(page).collect();
            File::new(name, &boxed_pages_pdf(&pages))
        }

        /// 40 A4 pages, page 30 turned and with a bleed and a trim box.
        fn forty() -> File {
            let page = |page| match page {
                30 => "/MediaBox [0 0 595 842] /BleedBox [10 10 585 832] \
                       /TrimBox [20 20 575 822] /Rotate 90"
                    .to_string(),
                _ => "/MediaBox [0 0 595 842]".to_string(),
            };
            paged("thumbnails-forty", (1..=40).map(page))
        }

        /// The Pages drawer of the file, its pictures come.
        fn pages(render: Arc<dyn Render>, file: &File, height: u32) -> Bench {
            let mut bench = bench(render, 1200, height);
            open(&mut bench, file);
            let drawer = json!({ "id": "view.pages", "open": true });
            run(&mut bench, WINDOW_DRAWER.as_str(), drawer);
            rested(&mut bench);
            bench
        }

        /// The driver's rounds till no job runs.
        fn rested(bench: &mut Bench) {
            loop {
                bench.shell.poll();
                if !round(bench) && !bench.shell.session().busy() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }

        /// The part of the drawer in view, and a page's cell, in the window.
        fn stands(bench: &Bench, page: usize) -> (Rect, Rect) {
            let view = rect(bench, bench.harness.get_widget(DRAWER_SCROLL).id());
            (view, rect(bench, page_cell(bench, page)))
        }

        /// two in a row in the drawer as it opens; the page shown is brought into view when it
        /// changes and left alone else; a click leaves the cell under the pointer, though the rows
        /// above are others with another page.
        #[test]
        fn the_list_follows_the_page_and_keeps_its_place() {
            let mut bench = pages(Arc::new(Paged::default()), &forty(), 750);
            let grid_1 = grid(&bench);
            assert!(
                bench
                    .harness
                    .get_widget(DRAWER_SCROLL)
                    .inner()
                    .thumb()
                    .is_some()
            );
            let [one, two, three] = [1, 2, 3].map(|page| stands(&bench, page).1);
            assert!(one.y0 == two.y0 && one.x1 <= two.x0, "{one:?} {two:?}");
            assert!(three.y0 >= one.y1, "two in a row: {three:?}");

            run(&mut bench, "view.page.go", json!({ "page": 30 }));
            rested(&mut bench);
            let (view, cell) = stands(&bench, 30);
            assert!(
                view.y0 <= cell.y0 && cell.y1 <= view.y1,
                "{cell:?} in {view:?}"
            );

            // Scrolled away: the pictures come, the drawer stays.
            bench.harness.mouse_move(view.center());
            bench.harness.mouse_wheel(Vec2::new(0.0, 1500.0));
            let top = |bench: &Bench| rect(bench, bench.harness.get_widget(DRAWER).id()).y0;
            let away = top(&bench);
            assert!(away > view.y1 - cell.y1 - 1500.0);
            rested(&mut bench);
            assert_eq!(top(&bench), away, "left where it was scrolled to");

            run(&mut bench, "view.page.go", json!({ "page": 28 }));
            rested(&mut bench);
            bench.harness.mouse_move(view.center());
            bench.harness.mouse_wheel(Vec2::new(0.0, -200.0));
            rested(&mut bench);
            for page in [30, 28] {
                let (view, before) = stands(&bench, page);
                assert!(view.y0 <= before.y0 && before.y1 <= view.y1, "page {page}");
                let cell = page_cell(&bench, page);
                click(&mut bench, cell);
                rested(&mut bench);
                let shown = bench.shell.session().view(bench.window).expect("a view");
                assert_eq!(shown.page(), page);
                assert_eq!(grid(&bench), grid_1, "the same grid");
                let (_, after) = stands(&bench, page);
                assert!(
                    (after.y0 - before.y0).abs() <= 1.0,
                    "{before:?} to {after:?}"
                );
            }
        }

        /// the slider at All pages, dragged to its end in one drag: the same widget all
        /// along, no focus taken, no picture asked before the rest; by the keys and by a screen
        /// reader, in the focus, a step less.
        #[test]
        fn the_slider_sets_the_size() {
            let render = Arc::new(Paged::default());
            let mut bench = pages(render.clone(), &forty(), 750);
            let rest = std::time::Duration::from_secs(3600);
            bench.shell.session_mut().set_rest(rest);
            let slider = |bench: &Bench| {
                let mut bound = bench.state.drawer.all();
                let rail =
                    bound.find_map(|(id, bound)| matches!(bound, Bound::Rail(..)).then_some(id));
                rail.expect("a slider")
            };
            let size = |bench: &Bench| {
                let arrangement = bench.shell.session().arrangement(bench.window);
                arrangement.expect("an arrangement").thumbnail_size
            };
            let rail = slider(&bench);
            assert_eq!(size(&bench), 96.0);
            let focused = bench.harness.focused_widget_id();
            let asked = render.asked.lock().expect("whole").len();
            let at = rect(&bench, rail);
            bench.harness.mouse_move(at.center());
            bench
                .harness
                .mouse_button_press(Some(PointerButton::Primary));
            pump(&mut bench);
            let middle = size(&bench);
            assert!(
                (97.0..=99.0).contains(&middle),
                "the root of 48 × 202: {middle}"
            );
            for x in [at.x1 - 20.0, at.x1 - 10.0, at.x1 + 30.0] {
                bench.harness.mouse_move(Point::new(x, at.center().y));
                pump(&mut bench);
                assert_eq!(slider(&bench), rail, "the widget stays");
            }
            bench
                .harness
                .mouse_button_release(Some(PointerButton::Primary));
            pump(&mut bench);
            assert_eq!(size(&bench), 202.0);
            let [one, two] = [1, 2].map(|page| stands(&bench, page).1);
            assert!(two.y0 >= one.y1, "one in a row: {one:?} {two:?}");
            assert_eq!(
                render.asked.lock().expect("whole").len(),
                asked,
                "none asked"
            );
            assert_eq!(bench.harness.focused_widget_id(), focused, "no focus taken");

            for _ in 0..200 {
                if bench.harness.focused_widget_id() == Some(rail) {
                    break;
                }
                bench.harness.press_tab_key(false);
            }
            assert_eq!(
                bench.harness.focused_widget_id(),
                Some(rail),
                "Tab comes to it"
            );
            for state in [KeyState::Down, KeyState::Up] {
                let event = KeyboardEvent {
                    state,
                    code: Code::ArrowLeft,
                    key: Logical::Named(NamedKey::ArrowLeft),
                    ..KeyboardEvent::default()
                };
                (bench.harness).process_text_event(TextEvent::Keyboard(event));
            }
            pump(&mut bench);
            let by_key = size(&bench);
            assert!(by_key < 202.0, "Left: {by_key}");
            bench.harness.process_access_event(ActionRequest {
                action: Action::Decrement,
                target_tree: TreeId::ROOT,
                target_node: rail.into(),
                data: None,
            });
            pump(&mut bench);
            assert!(size(&bench) < by_key, "a screen reader's Decrement");
        }

        /// Five pages of other shapes, the second shown and left with a sign: the numbers on one
        /// line a row, the highlight around the picture, the number and the sign.
        #[test]
        fn mixed_pages() {
            let sides = [[595, 842], [842, 595], [200, 1000], [300, 300], [1200, 200]];
            let page = |[width, height]: [i32; 2]| format!("/MediaBox [0 0 {width} {height}]");
            let file = paged("thumbnails-mixed", sides.map(page));
            let render = Paged {
                left_out: Some(2),
                ..Paged::default()
            };
            let mut bench = pages(Arc::new(render), &file, 750);
            run(&mut bench, "view.page.go", json!({ "page": 2 }));
            rested(&mut bench);
            assert_render_snapshot!(bench.harness, "drawer_pages_mixed");
        }

        /// A PDF of `count` empty pages of three sizes in turn, a thousand to a node of the tree.
        fn long(count: usize) -> Vec<u8> {
            use std::io::Write as _;
            const NODE: usize = 1000;
            let nodes = count.div_ceil(NODE);
            let list = |objects: std::ops::Range<usize>| -> String {
                objects.map(|n| format!("{n} 0 R ")).collect()
            };
            let mut out = b"%PDF-1.7\n".to_vec();
            let mut places = Vec::with_capacity(count + nodes + 2);
            let mut object = |body: std::fmt::Arguments<'_>| {
                places.push(out.len());
                write!(out, "{} 0 obj\n<< {body} >>\nendobj\n", places.len()).expect("in memory");
            };
            object(format_args!("/Type /Catalog /Pages 2 0 R"));
            let kids = list(3..3 + nodes);
            object(format_args!("/Type /Pages /Kids [{kids}] /Count {count}"));
            let first = 3 + nodes;
            for node in 0..nodes {
                let pages = node * NODE..(node * NODE + NODE).min(count);
                let (count, kids) = (pages.len(), list(first + pages.start..first + pages.end));
                let node = "/Type /Pages /Parent 2 0 R";
                object(format_args!("{node} /Kids [{kids}] /Count {count}"));
            }
            for page in 0..count {
                let [width, height] = [[595, 842], [842, 595], [400, 600]][page % 3];
                let (parent, sides) = (3 + page / NODE, format!("[0 0 {width} {height}]"));
                let page = format!("/Type /Page /Parent {parent} 0 R");
                object(format_args!("{page} /MediaBox {sides} /Resources << >>"));
            }
            let (size, xref) = (places.len() + 1, out.len());
            write!(out, "xref\n0 {size}\n0000000000 65535 f \n").expect("in memory");
            for place in places {
                writeln!(out, "{place:010} 00000 n ").expect("in memory");
            }
            let end = format!("startxref\n{xref}\n%%EOF\n");
            write!(out, "trailer\n<< /Size {size} /Root 1 0 R >>\n{end}").expect("in memory");
            out
        }

        /// the shapes of a long document's later pages come while the end of the list is in
        /// view: the list stays there, the same grid with the pages' own shapes.
        #[test]
        fn the_true_shapes_leave_the_list_where_it_is() {
            const PAGES: usize = 5000;
            let file = File::new("thumbnails-later", &long(PAGES));
            let render = Arc::new(Paged::default());
            let held = render.rest.lock().expect("whole");
            let mut bench = bench(render.clone(), 1200, 750);
            let path = file.path().to_str().expect("a Unicode path");
            (bench.shell).run(bench.window, Invocation::open_path(path));
            let turn = |bench: &mut Bench| {
                bench.shell.poll();
                round(bench);
                std::thread::sleep(std::time::Duration::from_millis(1));
            };
            while (bench.shell.session().view(bench.window)).is_none_or(|v| v.shown().is_none()) {
                turn(&mut bench);
            }
            let open = Invocation {
                id: WINDOW_DRAWER.as_str().to_owned(),
                settings: json!({ "id": "view.pages", "open": true }),
            };
            bench.shell.input(bench.window, Input::Run(open));
            turn(&mut bench);
            let before = grid(&bench);
            let view = rect(&bench, bench.harness.get_widget(DRAWER_SCROLL).id());
            bench.harness.mouse_move(view.center());
            bench.harness.mouse_wheel(Vec2::new(0.0, -1e9));
            turn(&mut bench);
            // Taken to be as page 4,096, upright; it lies.
            let lies = |bench: &Bench| {
                let sheet = stands(bench, PAGES - 1);
                assert!(
                    sheet.1.y1 > sheet.0.y0 && sheet.1.y0 < sheet.0.y1,
                    "{sheet:?}"
                );
                let widget = bench.harness.get_widget_with_id(grid(bench));
                let [width, height] = widget
                    .downcast::<Grid>()
                    .expect("a grid")
                    .inner()
                    .shape(PAGES - 3);
                width > height
            };
            assert!(!lies(&bench));

            drop(held);
            rested(&mut bench);
            assert_eq!(grid(&bench), before, "the same grid");
            assert!(lies(&bench));
        }




        #[test]
        #[ignore = "a probe, run by hand with --release"]
        fn the_drawer_of_a_million_pages() {
            use std::time::{Duration, Instant};

            use crate::widgets::thumbnails::Geometry;

            let count = std::env::var("PAGES").map_or(1_000_000, |pages| pages.parse().unwrap());
            let load = std::process::Command::new("uptime").output().expect("run");
            let load = String::from_utf8_lossy(&load.stdout).trim().to_owned();
            println!("{count} pages; the load: {load}");
            let file = File::new("thumbnails-long", &long(count));
            let render = Arc::new(Paged::default());
            let mut bench = bench(render.clone(), 1200, 750);

            /// The rounds, each poll and frame over 16 ms told, with the longest of each.
            struct Rounds(Instant, [Duration; 2]);
            impl Rounds {
                fn round(&mut self, bench: &mut Bench) {
                    let began = Instant::now();
                    bench.shell.poll();
                    let polled = Instant::now();
                    round(bench);
                    let took = [polled - began, polled.elapsed()];
                    for (what, (took, most)) in ["poll", "frame"]
                        .into_iter()
                        .zip(took.into_iter().zip(&mut self.1))
                    {
                        *most = took.max(*most);
                        if took > Duration::from_millis(16) {
                            println!("  a {what} of {took:?} at {:?}", began - self.0);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            }

            let path = file.path().to_str().expect("a Unicode path");
            (bench.shell).run(bench.window, Invocation::open_path(path));
            let shown = |bench: &Bench| {
                let view = bench.shell.session().view(bench.window)?;
                view.document()
            };
            while shown(&bench).is_none() {
                bench.shell.poll();
                std::thread::sleep(Duration::from_millis(1));
            }
            let came = Instant::now();
            let id = shown(&bench).expect("a document");
            println!("the document's coming:");
            let mut rounds = Rounds(came, [Duration::ZERO; 2]);
            while (bench.shell.session().view(bench.window)).is_none_or(|v| v.shown().is_none()) {
                rounds.round(&mut bench);
            }
            println!("the page shown at {:?}; the drawer:", came.elapsed());
            let clicked = Instant::now();
            let drawer = json!({ "id": "view.pages", "open": true });
            // Not `run`: it goes on until the facts have come.
            let open = Invocation {
                id: WINDOW_DRAWER.as_str().to_owned(),
                settings: drawer,
            };
            bench.shell.input(bench.window, Input::Run(open));
            let ran = clicked.elapsed();
            round(&mut bench);
            println!(
                "the opening of the drawer: {:?}, the command {ran:?} of it",
                clicked.elapsed()
            );
            let mut rounds = Rounds(clicked, [Duration::ZERO; 2]);
            let (mut picture, mut facts) = (None, None);
            while picture.is_none() || facts.is_none() || bench.shell.session().busy() {
                rounds.round(&mut bench);
                let widget = bench.harness.get_widget_with_id(grid(&bench));
                let at_hand = widget
                    .downcast::<Grid>()
                    .expect("a grid")
                    .inner()
                    .pictures();
                if picture.is_none() && at_hand > 0 {
                    picture = Some(came.elapsed());
                }
                let info = bench.shell.session().file_info(id);
                if facts.is_none() && matches!(info, Some(ifpdf_view_commands::InfoState::Ready(_)))
                {
                    facts = Some(clicked.elapsed());
                }
            }
            let [poll, frame] = rounds.1;
            println!("the longest poll {poll:?}, the longest frame {frame:?}");
            println!(
                "the first picture {picture:?} after the coming; the facts {facts:?} after the click"
            );

            for (what, width) in [("a layout at another width", 300), ("and back", 240)] {
                let began = Instant::now();
                let settings = json!({ "place": "drawer", "width": width });
                run(&mut bench, WINDOW_WIDTH.as_str(), settings);
                println!("{what}: {:?}", began.elapsed());
            }
            let view = rect(&bench, bench.harness.get_widget(DRAWER_SCROLL).id());
            bench.harness.mouse_move(view.center());
            let began = Instant::now();
            bench.harness.mouse_wheel(Vec2::new(0.0, -1e12));
            pump(&mut bench);
            println!("the wheel to the end: {:?}", began.elapsed());
            page_cell(&bench, count);

            let document = render.document.lock().expect("whole").clone();
            let document = document.expect("drawn");
            let read = |threads: usize| {
                let per = count.div_ceil(threads);
                std::thread::scope(|scope| {
                    let parts: Vec<_> = (1..=count)
                        .step_by(per)
                        .map(|first| {
                            let document = &document;
                            let pages = first..=(first + per - 1).min(count);
                            let size = |page| EngineRender.size(document, page).expect("a size");
                            scope.spawn(move || pages.map(size).collect::<Vec<[f64; 2]>>())
                        })
                        .collect();
                    let parts = parts.into_iter();
                    let read = parts.flat_map(|part| part.join().expect("read"));
                    read.collect::<Vec<_>>()
                })
            };
            // In turn, three times: the least counts.
            let mut shapes = Vec::new();
            for threads in [1, 4, 8].repeat(3) {
                let began = Instant::now();
                shapes = read(threads);
                println!("all shapes on {threads} threads: {:?}", began.elapsed());
            }
            let began = Instant::now();
            let geometry = Geometry::new(&shapes, 96.0, 231.0);
            println!(
                "a geometry: {:?}, {} high",
                began.elapsed(),
                geometry.height()
            );
        }
    }

    /// A drawing in the window: its lines thin, smooth and bright.
    mod drawings {
        use std::collections::BTreeMap;

        use super::*;

        /// The side of the drawing and the margin of its page, points.
        const SIDE: f64 = 300.0;
        const MARGIN: f64 = SIDE / 20.0;
        /// Color numbers: these lines are of no other.
        const RED: u8 = 1;
        const YELLOW: u8 = 2;
        const BLUE: u8 = 5;
        const WHITE: u8 = 7;

        /// A line of a drawing: its color's number and its ends, points from the page's top left.
        type Line = (u8, [f64; 4]);

        /// The sides of the drawing, each its color: they keep the page at its size.
        const SIDES: [Line; 4] = {
            const FAR: f64 = MARGIN + SIDE;
            [
                (WHITE, [MARGIN, MARGIN, FAR, MARGIN]),
                (RED, [FAR, MARGIN, FAR, FAR]),
                (YELLOW, [MARGIN, FAR, FAR, FAR]),
                (BLUE, [MARGIN, MARGIN, MARGIN, FAR]),
            ]
        };

        /// Slanted lines, each alone by over 2 pixels at 18 ppi.
        const SLANTED: [Line; 4] = [
            (YELLOW, [24.0, 110.0, 100.0, 119.0]),
            (WHITE, [24.0, 200.0, 90.0, 162.0]),
            (BLUE, [24.0, 250.0, 100.0, 174.0]),
            (RED, [110.0, 250.0, 120.0, 194.0]),
        ];

        /// A circle: its color's number, its center as a line's end, its radius.
        type Circle = (u8, [f64; 2], f64);

        /// The DXF of these, in inches.
        fn dxf(lines: &[Line], (color, center, radius): Circle) -> Vec<u8> {
            let inches = |x: f64, y: f64| [x - MARGIN, SIDE + MARGIN - y].map(|at| at / 72.0);
            let mut text =
                "0 SECTION,2 HEADER,9 $INSUNITS,70 1,0 ENDSEC,0 SECTION,2 ENTITIES,".to_string();
            for (color, [x0, y0, x1, y1]) in lines {
                let ([x0, y0], [x1, y1]) = (inches(*x0, *y0), inches(*x1, *y1));
                text += &format!("0 LINE,8 0,62 {color},10 {x0},20 {y0},11 {x1},21 {y1},");
            }
            let ([x, y], radius) = (inches(center[0], center[1]), radius / 72.0);
            text += &format!("0 CIRCLE,8 0,62 {color},10 {x},20 {y},40 {radius},0 ENDSEC,0 EOF");
            let pairs = text.split(',').map(|pair| {
                let (code, value) = pair.split_once(' ').expect("a code and its value");
                format!("{code}\n{value}\n")
            });
            pairs.collect::<String>().into_bytes()
        }

        /// The page as the window draws it, whole in view: the device pixels of its rectangle.
        struct Page {
            /// Its sides and its pixels, row by row.
            size: [u32; 2],
            pixels: Vec<[u8; 3]>,
            /// Device pixels per point.
            level: f64,
            /// How far down the page stands on its raster, whose rows are a whole number and the last
            /// at the page's bottom, in device pixels.
            down: f64,
        }

        impl Page {
            fn of(bench: &mut Bench, scale: f64) -> Page {
                let image = bench.harness.render();
                let view = bench.shell.session().view(bench.window).expect("a view");
                let (level, [x, y]) = (view.level(), view.origin());
                let surface = bench.harness.get_widget(view::SURFACE);
                // Its top left stands on a whole device pixel (`Placement::new`).
                let corner = surface.ctx().window_transform() * Point::new(x, y);
                let corner = [corner.x, corner.y].map(|at| (at * scale).round() as u32);
                let size = view.page_size().expect("a page");
                let height = size[1];
                let size = size.map(|side| (side * level).floor() as u32);
                let pixels = (0..size[1])
                    .flat_map(|y| (0..size[0]).map(move |x| [corner[0] + x, corner[1] + y]))
                    .map(|[x, y]| {
                        let [red, green, blue, _] = image.get_pixel(x, y).0;
                        [red, green, blue]
                    });
                let pictures = bench.shell.session().pictures(bench.window);
                let picture = pictures.last().expect("the page's picture");
                let ppi = f64::from(picture.ppi);
                let rounding = f64::from(picture.raster.1) - height * ppi / 72.0;
                Page {
                    size,
                    pixels: pixels.collect(),
                    level,
                    down: rounding * level * 72.0 / ppi,
                }
            }

            /// A place of the page, points from its top left, among the device pixels.
            fn place(&self, [x, y]: [f64; 2]) -> [f64; 2] {
                [x * self.level, y * self.level + self.down]
            }

            fn at(&self, [x, y]: [i64; 2]) -> Option<[u8; 3]> {
                let [width, height] = self.size.map(i64::from);
                let inside = (0..width).contains(&x) && (0..height).contains(&y);
                inside.then(|| self.pixels[(y * width + x) as usize])
            }

            /// The pixels within one of the place, points from the page's top left.
            fn near(&self, place: [f64; 2]) -> impl Iterator<Item = [u8; 3]> {
                let [x, y] = self.place(place).map(|at| at.floor() as i64);
                (-1..=1)
                    .flat_map(move |dy| (-1..=1).map(move |dx| [x + dx, y + dy]))
                    .filter_map(|pixel| self.at(pixel))
            }

            /// The pixels but for the page's edge: its right and bottom ends may fall inside a pixel.
            fn inner(&self) -> impl Iterator<Item = ([i64; 2], [u8; 3])> {
                let [width, height] = self.size.map(i64::from);
                (1..height - 1)
                    .flat_map(move |y| (1..width - 1).map(move |x| [x, y]))
                    .filter_map(|at| Some((at, self.at(at)?)))
            }
        }

        /// How far the pixel is on the way from the ground to a line's own color; `None` more than 3
        /// levels off the way.
        fn part(pixel: [u8; 3], ground: [u8; 3], own: [u8; 3]) -> Option<f64> {
            let less = |a: [u8; 3]| [0, 1, 2].map(|at| f64::from(a[at]) - f64::from(ground[at]));
            let (way, at) = (less(own), less(pixel));
            let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let part = dot(way, at) / dot(way, way);
            let off = [0, 1, 2].map(|channel| (at[channel] - part * way[channel]).abs());
            (off.iter().all(|off| *off <= 3.0)).then_some(part)
        }

        /// The places along a line, half a device pixel apart, its ends among them.
        fn along([x0, y0, x1, y1]: [f64; 4], level: f64) -> impl Iterator<Item = [f64; 2]> {
            let steps = ((x1 - x0).hypot(y1 - y0) * level * 2.0).ceil().max(1.0);
            (0..=steps as u32).map(move |step| {
                let share = f64::from(step) / steps;
                [x0 + share * (x1 - x0), y0 + share * (y1 - y0)]
            })
        }

        /// at every zoom each line of a drawing stands whole, thin, smooth and bright.
        /// A level or an upright one has a pixel of its full color everywhere, a slanted one a pixel
        /// near it, and no pixel has a color that is not on the way from the ground to a line's. At
        /// 25 % on a display of scale 1 the ppi is whole, 18, and the page's height is not a whole
        /// number of pixels: there lie lines under a pixel and upright ones on the edges of pixels, and
        /// the slanted ones stand in their exact places. At 113.8 % on one of scale 2 the ppi is not
        /// whole, 163.872: a picture of 164 would lose a row and a column, on which two lines lie, and
        /// a mix of its pixels would weaken the rest. The limits are of the formula of the lines, over
        /// every place in a pixel.
        #[test]
        fn a_drawing_keeps_its_lines() {
            // The device pixel d shows the pixel of the picture under its middle, (d + 1/2) times
            // 164 / 163.872: the first one passed over is where the half and the share add up to one.
            let ratio = 164.0 / 163.872;
            let shows = |d: u32| ((f64::from(d) + 0.5) * ratio).floor();
            let lost = (0..)
                .map(|d| (d, shows(d)))
                .find(|(d, shown)| *shown > f64::from(*d));
            let (lost, _) = lost.expect("a column passed over");
            assert_eq!(lost, 640);
            let lost = (f64::from(lost) + 0.5) * 72.0 / 164.0;

            let mut lines = SIDES.to_vec();
            lines.extend([
                (BLUE, [lost, 24.0, lost, 306.0]),
                (RED, [24.0, lost, 306.0, lost]),
                // On the edges of pixels at 18 ppi, 4 points each.
                (WHITE, [24.0, 24.0, 24.0, 90.0]),
                (YELLOW, [40.0, 24.0, 40.0, 90.0]),
                (RED, [56.0, 24.0, 56.0, 90.0]),
                (BLUE, [72.0, 24.0, 72.0, 90.0]),
            ]);
            lines.extend(SLANTED);
            // Lines of 0.3 of a pixel at 18 ppi, each over 3 pixels from the next.
            let colors = [WHITE, YELLOW, RED, BLUE];
            for (at, color) in (0..60).zip(colors.into_iter().cycle()) {
                let [x, y] = [at % 10, at / 10].map(|at| 13.3 * f64::from(at));
                let (x, y) = (135.0 + x, 190.0 + y);
                let (sin, cos) = (f64::from(at) * 0.4).sin_cos();
                lines.push((color, [x, y, x + 1.2 * cos, y + 1.2 * sin]));
            }
            let circle = (WHITE, [180.0, 100.0], 60.0);
            let file = File::named("drawing", "lines.dxf", &dxf(&lines, circle));

            for (percent, scale, background, least, farthest) in [
                (25.0, 1.0, "black", 0.75, Some(0.25)),
                (113.8, 2.0, "black", 0.75, None),
                (25.0, 1.0, "white", 0.6, Some(0.1)),
            ] {
                let what = format!("{percent} % on {background}");
                let mut bench = bench_at(Arc::new(EngineRender), (1200, 750), scale, &[]);
                let chosen = json!({ "background": background });
                run(&mut bench, "dxf.background", chosen);
                open(&mut bench, &file);
                run(
                    &mut bench,
                    ZOOM_SET.as_str(),
                    json!({ "scale": percent / 100.0 }),
                );
                let page = Page::of(&mut bench, scale);
                let mut colors = BTreeMap::<[u8; 3], usize>::new();
                for (_, pixel) in page.inner() {
                    *colors.entry(pixel).or_default() += 1;
                }
                let ground = colors.iter().max_by_key(|(_, count)| **count);
                let ground = *ground.expect("the ground").0;

                // Each color by the side of the drawing it is alone on: the farthest from the ground.
                let own: BTreeMap<u8, [u8; 3]> = (SIDES.iter())
                    .map(|(color, [x0, y0, x1, y1])| {
                        let middle = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
                        let apart = |pixel: &[u8; 3]| {
                            let channels = pixel.iter().zip(ground);
                            channels.map(|(a, b)| u32::from(a.abs_diff(b))).sum::<u32>()
                        };
                        let found = page.near(middle).max_by_key(apart).expect("a pixel");
                        assert_ne!(found, ground, "{what}: side {color}");
                        (*color, found)
                    })
                    .collect();
                for (color, ends @ [x0, y0, x1, y1]) in &lines {
                    let straight = x0 == x1 || y0 == y1;
                    let short = (x1 - x0).hypot(y1 - y0) * page.level < 1.0;
                    let least = if short { 0.4 } else { least };
                    for place in along(*ends, page.level) {
                        let bright = page.near(place).any(|pixel| {
                            if straight {
                                pixel == own[color]
                            } else {
                                part(pixel, ground, own[color]).is_some_and(|part| part >= least)
                            }
                        });
                        assert!(bright, "{what}: the line {color} {ends:?} at {place:?}");
                    }
                }
                let (color, [x, y], radius) = circle;
                for step in 0..360 {
                    let (sin, cos) = f64::from(step).to_radians().sin_cos();
                    let place = [x + radius * cos, y + radius * sin];
                    let parts = page.near(place);
                    let mut parts = parts.filter_map(|pixel| part(pixel, ground, own[&color]));
                    assert!(
                        parts.any(|part| part >= least),
                        "{what}: the circle at {step} degrees"
                    );
                }
                for (at, pixel) in page.inner() {
                    let mut ways = own.values().map(|own| part(pixel, ground, *own));
                    assert!(
                        ways.any(|part| part.is_some_and(|part| part <= 1.02)),
                        "{what}: {pixel:?} at {at:?}"
                    );
                }

                let Some(farthest) = farthest else {
                    continue;
                };
                assert!(page.down.abs() > 0.4, "{what}: {} down", page.down);
                for (color, [x0, y0, x1, y1]) in &SLANTED {
                    let ends = [page.place([*x0, *y0]), page.place([*x1, *y1])];
                    // Across the line's longer axis, 3 pixels in from its ends.
                    let steep = (ends[1][1] - ends[0][1]).abs() > (ends[1][0] - ends[0][0]).abs();
                    let [p, q] = ends.map(|[x, y]| if steep { [y, x] } else { [x, y] });
                    let slope = (q[1] - p[1]) / (q[0] - p[0]);
                    let (from, to) = (p[0].min(q[0]) + 3.0, p[0].max(q[0]) - 3.0);
                    for step in from.ceil() as i64..to.floor() as i64 {
                        let exact = p[1] + (step as f64 + 0.5 - p[0]) * slope;
                        let (mut whole, mut moment) = (0.0, 0.0);
                        for across in exact.floor() as i64 - 2..=exact.floor() as i64 + 2 {
                            let at = if steep {
                                [across, step]
                            } else {
                                [step, across]
                            };
                            let pixel = page.at(at).expect("a pixel of the page");
                            let part = part(pixel, ground, own[color]);
                            let part =
                                part.unwrap_or_else(|| panic!("{what}: {pixel:?} at {at:?}"));
                            whole += part;
                            moment += part * (across as f64 + 0.5 - exact);
                        }
                        // Square to the line, not along the pixels' axis.
                        let off = moment / whole / slope.hypot(1.0);
                        assert!(
                            off.abs() <= farthest,
                            "{what}: the line {color} at {step} stands {off} off"
                        );
                    }
                }
            }
        }
    }
}
