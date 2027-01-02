//! Rows the user reorders by dragging: a column of rows of
//! 24, each named by its key. A primary press on a row (a Control-press goes on: on macOS it is a
//! right click) moved more than 4 px vertically drags it: the row follows the pointer at half
//! opacity, a 2-px line marks the gap nearest the pointer, above the first row the first gap,
//! below the last the last. The release says [`Sorted::Dropped`], the place the row takes after its
//! removal, and where it was let go; the section's [`DropArea`] lets it go on only when let go
//! inside the section, and the frame only inside the side panel. The same place says nothing.
//! While the pointer is within a row of an edge of the scroll around the list, or past it, and has
//! moved toward that edge since the press, the list scrolls under it as far as its own end.
//!
//! With the focus on a row the system's own keys for a list ([`moves_item`]) move it a place up or
//! down, a held key on and on, and say [`Sorted::Moved`]; at the list's end they say nothing.
//! Escape cancels a drag and goes no further; a drag's end gives the focus back. A press on a
//! swatch leaves it the pointer it captured, so its click still opens the picker; its moves and
//! a dragged release come here as they bubble.

use std::time::Duration;

use crate::look;
use crate::look::size::ROW;
use crate::press::{Platform, moves_item};
use masonry::accesskit::{Node, Role};
use masonry::core::keyboard::{Key, KeyState, NamedKey};
use masonry::core::{
    AccessCtx, ActionCtx, ChildrenIds, ErasedAction, EventCtx, LayoutCtx, MeasureCtx, NewWidget,
    NoAction, PaintCtx, PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx,
    TextEvent, Update, UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Rect, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use masonry::widgets::Flex;
use tracing::{Span, trace_span};

use super::icon::CURRENT;

use super::scroll::{PULL, PULL_MORE, PULL_STEP, Scroll};

/// The vertical move that makes a press a drag, logical pixels.
pub const THRESHOLD: f64 = look::size::DRAG;
/// The side panel's background at half opacity: laid over the dragged row.
const HALF: Color = look::color::FADE;

/// A row took a new place: its key and its place after its removal, 1-based.
#[derive(Clone, Debug, PartialEq)]
pub enum Sorted {
    /// Let go there by the pointer, at this point in the window.
    Dropped { key: String, to: usize, at: Point },
    /// Moved there by a key.
    Moved { key: String, to: usize },
}

/// A press on a row: the row, the pointer's distance from the row's top and its y in the window.
#[derive(Clone, Copy)]
struct Press {
    row: usize,
    grab: f64,
    window: f64,
}

pub struct Sortable {
    rows: Vec<WidgetPod<dyn Widget>>,
    keys: Vec<String>,
    /// Widgets that capture the pointer themselves (the swatches).
    capturing: Vec<WidgetId>,
    press: Option<Press>,
    /// The pointer's local y while a drag goes on.
    drag: Option<f64>,
    /// The pointer in the window, at its last move.
    pointer: Point,
    /// The scroll the list stands in; its box and the list's top in the window, as it told last
    /// of a drag.
    scroll: Option<WidgetId>,
    seen: Option<(Rect, f64)>,
    /// An Escape canceled a drag: its release is taken too.
    escaped: bool,
    /// Whose keys move a row.
    platform: Platform,
    /// What it is called for a screen reader, and what it says of its keys.
    name: String,
    about: String,
}

/// The place (1-based) a row taken from `from` (0-based) takes when let go at local `y` among
/// `count` rows: the gap nearest `y`, counted after the row's removal.
pub(crate) fn place(from: usize, y: f64, count: usize) -> usize {
    let gap = gap(y, count);
    if gap <= from { gap + 1 } else { gap }
}

/// The gap among `count` rows nearest the local `y`, from 0 above the first.
pub(crate) fn gap(y: f64, count: usize) -> usize {
    (y / ROW).round().clamp(0.0, count as f64) as usize
}

/// How fast a drag at `y` scrolls a list of `count` rows down, logical pixels a second, and how far at
/// most: until the list's first or last row is whole in the box `view`, its first at `top`. None away
/// from the edges, toward an edge the pointer has not moved to since the press at `pressed`, where the
/// press was in this list, and with no row left that way.
pub(crate) fn pull(
    view: Rect,
    top: f64,
    count: usize,
    pressed: Option<f64>,
    y: f64,
) -> Option<(f64, f64)> {
    let bottom = top + ROW * count as f64;
    let (above, below) = (view.y0 + ROW - y, y - (view.y1 - ROW));
    let speed = |past: f64| PULL + PULL_MORE * past;
    let left = |room: f64| room > 0.01;
    if above > 0.0 && pressed.is_none_or(|from| y < from) && left(view.y0 - top) {
        Some((-speed(above), view.y0 - top))
    } else if below > 0.0 && pressed.is_none_or(|from| y > from) && left(bottom - view.y1) {
        Some((speed(below), bottom - view.y1))
    } else {
        None
    }
}

/// How far a list goes in a frame of this `interval`, nanoseconds, by what [`pull`] says.
pub(crate) fn pulled((speed, most): (f64, f64), interval: u64) -> f64 {
    let by = speed * Duration::from_nanos(interval).as_secs_f64().min(PULL_STEP);
    if by.abs() < most.abs() { by } else { most }
}

/// Lays half opacity over a row.
pub(crate) fn fade(painter: &mut Painter<'_>, row: Rect) {
    painter.fill(row, HALF).draw();
}

/// The mark of the gap at `y` a dragged row would take, from `x0` to `x1`.
pub(crate) fn mark(painter: &mut Painter<'_>, [x0, x1]: [f64; 2], y: f64) {
    painter
        .fill(Rect::new(x0, y - 1.0, x1, y + 1.0), CURRENT)
        .draw();
}

impl Sortable {
    pub fn new(
        rows: Vec<NewWidget<dyn Widget>>,
        keys: Vec<String>,
        capturing: Vec<WidgetId>,
        platform: Platform,
        [name, about]: [String; 2],
    ) -> Self {
        Sortable {
            rows: rows.into_iter().map(NewWidget::to_pod).collect(),
            keys,
            capturing,
            press: None,
            drag: None,
            pointer: Point::ZERO,
            scroll: None,
            seen: None,
            escaped: false,
            platform,
            name,
            about,
        }
    }

    /// The press or the drag ended: every row back in its place; whether a drag ran.
    fn stop(&mut self, ctx: &mut EventCtx<'_>) -> bool {
        self.press = None;
        self.seen = None;
        let ran = self.drag.take().is_some();
        if ran {
            ctx.request_layout();
            let own = ctx.widget_id();
            if let Some(scroll) = self.scroll {
                ctx.mutate_later(scroll, move |mut scroll| {
                    Scroll::leave(&mut scroll.downcast::<Scroll<Flex>>(), own);
                });
            }
        }
        ran
    }

    /// The press or the drag ended; a drag gives back the focus it took.
    fn end(&mut self, ctx: &mut EventCtx<'_>) {
        if self.stop(ctx) && ctx.has_focus_target() {
            ctx.resign_focus();
        }
    }

    /// A key that moves the row with the focus, down or up: said, and taken at the list's end too.
    fn step(&mut self, ctx: &mut EventCtx<'_>, down: bool) {
        let row = (self.rows.iter()).position(|row| row.id() == ctx.target());
        let Some((from, key)) = row.and_then(|row| Some((row, self.keys.get(row)?))) else {
            return;
        };
        ctx.set_handled();
        // The places are counted from 1.
        let to = if down { from + 2 } else { from };
        if (1..=self.rows.len()).contains(&to) {
            let key = key.clone();
            ctx.submit_action::<Sorted>(Sorted::Moved { key, to });
        }
    }

    /// How the drag scrolls the list now ([`pull`]).
    fn pull(&self) -> Option<(f64, f64)> {
        let press = self.press.filter(|_| self.drag.is_some())?;
        let (view, top) = self.seen?;
        let (count, pressed) = (self.rows.len(), Some(press.window));
        pull(view, top, count, pressed, self.pointer.y)
    }

    /// Told by the scroll around it of its box: the row dragged stays under the pointer, whoever
    /// scrolled the list. Laid out again only when its place has changed, for a layout tells too.
    fn told(mut list: WidgetMut<'_, dyn Widget>, view: Rect, _offset: f64) {
        let mut list = list.downcast::<Sortable>();
        let Some(drag) = list.widget.drag else {
            return;
        };
        let pointer = list.widget.pointer;
        let y = list.ctx.to_local(pointer).y;
        list.widget.seen = Some((view, pointer.y - y));
        if (y - drag).abs() > 1e-6 {
            list.widget.drag = Some(y);
            list.ctx.request_layout();
        }
        if list.widget.pull().is_some() {
            list.ctx.request_anim_frame();
        }
    }
}

impl Widget for Sortable {
    type Action = Sorted;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(e)
                if e.button == Some(PointerButton::Primary) && !e.state.modifiers.ctrl() =>
            {
                self.end(ctx);
                let at = ctx.local_position(e.state.position);
                let row = (at.y / ROW).floor();
                if row >= 0.0 && (row as usize) < self.rows.len() {
                    self.press = Some(Press {
                        row: row as usize,
                        grab: at.y - row * ROW,
                        window: ctx.to_window(at).y,
                    });
                    if !self.capturing.contains(&ctx.target()) {
                        ctx.capture_pointer();
                    }
                }
                ctx.set_handled();
            }
            PointerEvent::Move(e) => {
                let Some(press) = self.press else {
                    return;
                };
                if !e.current.buttons.contains(PointerButton::Primary) {
                    self.end(ctx);
                    return;
                }
                let at = ctx.local_position(e.current.position);
                let y = at.y;
                // By the pointer's own way in the window: a list scrolled under it carries nothing.
                // The system tells a move with each turn of the wheel too.
                let gone = (ctx.to_window(at).y - press.window).abs() > THRESHOLD;
                if self.drag.is_none() && gone {
                    ctx.request_focus();
                    let own = ctx.widget_id();
                    if let Some(scroll) = self.scroll {
                        ctx.mutate_later(scroll, move |mut scroll| {
                            let mut scroll = scroll.downcast::<Scroll<Flex>>();
                            Scroll::follow(&mut scroll, own, Sortable::told);
                        });
                    }
                }
                if self.drag.is_some() || gone {
                    self.drag = Some(y);
                    self.pointer = ctx.to_window(at);
                    if self.pull().is_some() {
                        ctx.request_anim_frame();
                    }
                    ctx.request_layout();
                    ctx.set_handled();
                }
            }
            PointerEvent::Up(e) => {
                let (Some(press), Some(_)) = (self.press, self.drag) else {
                    self.press = None;
                    return;
                };
                let at = ctx.local_position(e.state.position);
                let to = place(press.row, at.y, self.rows.len());
                if to != press.row + 1
                    && let Some(key) = self.keys.get(press.row)
                {
                    ctx.submit_action::<Sorted>(Sorted::Dropped {
                        key: key.clone(),
                        to,
                        at: ctx.to_window(at),
                    });
                }
                self.end(ctx);
                ctx.set_handled();
            }
            PointerEvent::Cancel(_) => self.end(ctx),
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
        if let Some(down) = moves_item(key, self.platform) {
            match self.drag {
                // Its own while a row is dragged too, and nothing then.
                Some(_) => ctx.set_handled(),
                None => self.step(ctx, down),
            }
            return;
        }
        if key.key != Key::Named(NamedKey::Escape) {
            return;
        }
        // The drag canceled; Escape goes no further (no `view.draw.stop`), its release neither:
        // the focus is given back at the release.
        match key.state {
            KeyState::Down if self.drag.is_some() => {
                self.stop(ctx);
                self.escaped = true;
                ctx.set_handled();
            }
            KeyState::Up if self.escaped => {
                self.escaped = false;
                ctx.resign_focus();
                ctx.set_handled();
            }
            _ => {}
        }
    }

    fn on_anim_frame(
        &mut self,
        ctx: &mut UpdateCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        interval: u64,
    ) {
        let (Some(scroll), Some(pull)) = (self.scroll, self.pull()) else {
            return;
        };
        let by = pulled(pull, interval);
        ctx.mutate_later(scroll, move |mut scroll| {
            Scroll::by(&mut scroll.downcast::<Scroll<Flex>>(), by);
        });
        ctx.request_anim_frame();
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        // The one time the toolkit tells what a widget stands in.
        if let Update::WidgetAdded = event {
            self.scroll = ctx.nearest_ancestor::<Scroll<Flex>>().map(|(_, id)| id);
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for row in &mut self.rows {
            ctx.register_child(row);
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
            (Axis::Vertical, _) => (ROW * self.rows.len() as f64).px(),
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let dragged = self.press.filter(|_| self.drag.is_some());
        for (index, row) in self.rows.iter_mut().enumerate() {
            ctx.run_layout(row, Size::new(size.width, ROW));
            let y = match (dragged, self.drag) {
                (Some(press), Some(at)) if press.row == index => at - press.grab,
                _ => ROW * index as f64,
            };
            ctx.place_child(row, Point::new(0.0, y));
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn post_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let (Some(press), Some(at)) = (self.press, self.drag) else {
            return;
        };
        let width = ctx.content_box().width();
        let top = at - press.grab;
        fade(painter, Rect::new(0.0, top, width, top + ROW));
        let gap = gap(at, self.rows.len()) as f64 * ROW;
        mark(painter, [0.0, width], gap);
    }

    fn accessibility_role(&self) -> Role {
        Role::List
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        node.set_description(self.about.clone());
        node.set_size_of_set(self.rows.len());
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.extend(self.rows.iter().map(WidgetPod::id));
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Sortable", id = id.trace())
    }
}

/// The section around a sortable list: a
/// [`Sorted::Dropped`] outside it goes no further, so the drag is canceled with no command.
pub struct DropArea {
    child: WidgetPod<dyn Widget>,
}

impl DropArea {
    pub fn new(child: NewWidget<impl Widget + ?Sized>) -> Self {
        DropArea {
            child: child.erased().to_pod(),
        }
    }

    pub fn child_mut<'t>(this: &'t mut WidgetMut<'_, Self>) -> WidgetMut<'t, dyn Widget> {
        this.ctx.get_mut(&mut this.widget.child)
    }
}

impl Widget for DropArea {
    type Action = NoAction;

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        _source: WidgetId,
    ) {
        if let Some(Sorted::Dropped { at, .. }) = action.downcast_ref::<Sorted>()
            && !ctx.border_box().contains(ctx.to_local(*at))
        {
            ctx.set_handled();
        }
    }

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
        ctx.redirect_measurement(&mut self.child, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.child, size);
        ctx.place_child(&mut self.child, Point::ORIGIN);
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
        trace_span!("DropArea", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::properties;
    use masonry::core::keyboard::{Key, KeyState, NamedKey};
    use masonry::core::{
        ErasedAction, Handled, KeyboardEvent, Modifiers, NewWidget, PointerButton, TextEvent,
        WidgetTag,
    };
    use masonry::kurbo::{Point, Vec2};
    use masonry::layout::AsUnit;
    use masonry::widgets::{Flex, SizedBox};
    use masonry_testing::{ModularWidget, TestHarness, TestHarnessParams};

    use super::super::scroll::Scroll;
    use super::{Platform, ROW, Sortable, Sorted};

    const BOX: WidgetTag<Scroll<Flex>> = WidgetTag::named("scroll");
    const LIST: WidgetTag<Sortable> = WidgetTag::named("list");
    const ROWS: usize = 40;
    const TALL: f64 = 240.0;
    const UNDER: f64 = 300.0;

    type Harness = TestHarness<Scroll<Flex>>;

    /// The rows in a scroll [`TALL`] high, with something under them.
    fn harness() -> Harness {
        harness_on(Platform::Linux)
    }

    /// The same with the keys of `platform`; each row can take the focus.
    fn harness_on(platform: Platform) -> Harness {
        let row = |_| NewWidget::new(ModularWidget::new(()).accepts_focus(true)).erased();
        let keys = (0..ROWS).map(|n| n.to_string()).collect();
        let list = Sortable::new(
            (0..ROWS).map(row).collect(),
            keys,
            Vec::new(),
            platform,
            [String::new(), String::new()],
        );
        let under = SizedBox::empty().height(UNDER.px());
        let column = Flex::column()
            .with_fixed(NewWidget::new(list).with_tag(LIST))
            .with_fixed(NewWidget::new(under));
        let mut params = TestHarnessParams::default();
        params.window_size = (200, TALL as u32).into();
        let scroll = NewWidget::new(Scroll::new(NewWidget::new(column))).with_tag(BOX);
        TestHarness::create_with(properties(), scroll, params)
    }

    fn offset(harness: &Harness) -> f64 {
        harness.get_widget(BOX).inner().offset()
    }

    fn scroll_to(harness: &mut Harness, y: f64) {
        harness.edit_widget(BOX, |mut scroll| Scroll::to(&mut scroll, y));
    }

    /// Takes the row under `from` and moves it to `to`, both in the window.
    fn drag(harness: &mut Harness, from: f64, to: f64) {
        harness.mouse_move(Point::new(50.0, from));
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_move(Point::new(50.0, to));
    }

    fn step(harness: &mut Harness, frames: usize) {
        for _ in 0..frames {
            harness.animate_ms(50);
        }
    }

    /// The dragged row and the mark are laid out by the pointer's place in the list: it is
    /// `y` in the window.
    fn under(harness: &Harness, y: f64) {
        let list = harness.get_widget(LIST);
        let at = list.ctx().to_local(Point::new(50.0, y)).y;
        let drag = list.inner().drag.expect("a drag");
        assert!((drag - at).abs() < 1e-6, "{drag}, the pointer at {at}");
        let press = list.inner().press.expect("a press");
        let row = list.children()[press.row].ctx().bounding_box().y0;
        assert!((row - (y - press.grab)).abs() < 1e-6, "the row at {row}");
    }

    fn dropped(harness: &mut Harness) -> Option<(String, usize)> {
        harness.mouse_button_release(Some(PointerButton::Primary));
        match said(harness)? {
            Sorted::Dropped { key, to, .. } => Some((key, to)),
            moved => panic!("{moved:?}"),
        }
    }

    fn said(harness: &mut Harness) -> Option<Sorted> {
        let (action, _): (ErasedAction, _) = harness.pop_action_erased()?;
        action.downcast_ref::<Sorted>().cloned()
    }




    #[test]
    fn an_ink_moves_by_the_keys() {
        const SETS: [(Platform, Modifiers); 3] = [
            (Platform::MacOs, Modifiers::CONTROL.union(Modifiers::META)),
            (Platform::Windows, Modifiers::ALT.union(Modifiers::SHIFT)),
            (Platform::Linux, Modifiers::ALT),
        ];
        let press = |harness: &mut Harness, arrow, modifiers, repeat| {
            let mut told = [KeyState::Down, KeyState::Up].map(|state| {
                let event = KeyboardEvent {
                    state,
                    key: Key::Named(arrow),
                    modifiers,
                    repeat: repeat && state == KeyState::Down,
                    ..KeyboardEvent::default()
                };
                // The scroll around takes a plain arrow, whatever is held with it.
                let before = offset(harness);
                let handled = harness.process_text_event(TextEvent::Keyboard(event));
                let own = handled == Handled::Yes && offset(harness) == before;
                (own, said(harness))
            });
            assert_eq!(told[1], (false, None), "a release");
            std::mem::take(&mut told[0])
        };
        let moved = |row: usize, to| {
            let key = row.to_string();
            (true, Some(Sorted::Moved { key, to }))
        };
        for (platform, keys) in SETS {
            let mut harness = harness_on(platform);
            let row = |harness: &Harness, at: usize| harness.get_widget(LIST).children()[at].id();
            for at in [0, 7, ROWS - 1] {
                let id = row(&harness, at);
                assert!(harness.render_root().focus_on(Some(id)));
                // By the place after its removal, counted from 1.
                let up = match at {
                    0 => (true, None),
                    _ => moved(at, at),
                };
                let down = match at + 1 {
                    ROWS => (true, None),
                    _ => moved(at, at + 2),
                };
                for repeat in [false, true] {
                    let told = press(&mut harness, NamedKey::ArrowUp, keys, repeat);
                    assert_eq!(told, up, "{platform:?} {at}");
                    let told = press(&mut harness, NamedKey::ArrowDown, keys, repeat);
                    assert_eq!(told, down, "{platform:?} {at}");
                }
            }
            let id = row(&harness, 7);
            assert!(harness.render_root().focus_on(Some(id)));
            let all = [
                Modifiers::CONTROL,
                Modifiers::ALT,
                Modifiers::SHIFT,
                Modifiers::META,
            ];
            for more in all.into_iter().filter(|more| !keys.contains(*more)) {
                let told = press(&mut harness, NamedKey::ArrowDown, keys | more, false);
                assert_eq!(told.1, None, "{platform:?} with {more:?}");
            }
            for (other, others) in SETS.into_iter().filter(|(other, _)| *other != platform) {
                let told = press(&mut harness, NamedKey::ArrowDown, others, false);
                assert_eq!(told.1, None, "{other:?}'s on {platform:?}");
            }
            scroll_to(&mut harness, 0.0);
            drag(&mut harness, ROW * 2.5, ROW * 4.25);
            for arrow in [NamedKey::ArrowUp, NamedKey::ArrowDown] {
                assert_eq!(
                    press(&mut harness, arrow, keys, false),
                    (true, None),
                    "a drag"
                );
            }
            assert_eq!(dropped(&mut harness), Some(("2".into(), 4)), "{platform:?}");
        }
    }

    /// a row held near an edge scrolls the panel as far as the list goes, and stays
    /// under the pointer whoever scrolls it.
    #[test]
    fn a_row_dragged_to_the_edge_scrolls() {
        let mut harness = harness();
        // The row 2 from its middle to 10 px inside the lower edge.
        let near = TALL - 10.0;
        drag(&mut harness, ROW * 2.5, near);
        harness.animate_ms(0);
        let mut before = offset(&harness);
        for _ in 0..4 {
            harness.animate_ms(50);
            let now = offset(&harness);
            assert!(now > before, "{now} after {before}");
            under(&harness, near);
            before = now;
        }
        let gap = ((near + before) / ROW).round() as usize;
        let place = dropped(&mut harness).expect("a row let go");
        assert_eq!(place, ("2".to_string(), gap));
        step(&mut harness, 2);
        assert_eq!(offset(&harness), before, "let go");

        // Held on: to the last row, not to the panel's end.
        drag(&mut harness, ROW * 2.5, near);
        step(&mut harness, 200);
        let end = ROW * ROWS as f64 - TALL;
        assert!(
            (offset(&harness) - end).abs() < 0.02,
            "{}",
            offset(&harness)
        );
        under(&harness, near);
        dropped(&mut harness);

        // Taken in the zone and moved away from the edge.
        scroll_to(&mut harness, 0.0);
        drag(&mut harness, TALL - 4.0, TALL - 10.0);
        under(&harness, TALL - 10.0);
        step(&mut harness, 3);
        assert_eq!(offset(&harness), 0.0, "away from the edge");
        dropped(&mut harness);

        // Escape while it scrolls, upward here.
        scroll_to(&mut harness, 400.0);
        drag(&mut harness, 100.0, 10.0);
        step(&mut harness, 2);
        let stopped = offset(&harness);
        assert!(stopped < 400.0, "{stopped}");
        harness.process_text_event(TextEvent::key_down(Key::Named(NamedKey::Escape)));
        step(&mut harness, 3);
        assert_eq!(offset(&harness), stopped, "canceled");
        assert_eq!(dropped(&mut harness), None);
        harness.process_text_event(TextEvent::key_up(Key::Named(NamedKey::Escape)));

        // The wheel under a pointer that holds still.
        scroll_to(&mut harness, 0.0);
        drag(&mut harness, 100.0, 120.0);
        harness.mouse_wheel(Vec2::new(0.0, -60.0));
        assert!(offset(&harness) > 0.0);
        under(&harness, 120.0);
    }
}
