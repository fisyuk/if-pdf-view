//! Two lists side by side between which rows are dragged: the first in the order the person
//! gives it, the second in an order of its own, whose rows say where they would stand there. Each is a
//! caption over a box with a scroll of its own.
//!
//! A drag is that of [`super::sortable`]: 4 px from the press, in any direction here, the line at the gap
//! nearest the pointer, a scroll while the pointer is at an edge, Escape. The pair holds it, for a row
//! goes from one list into the other: the row is drawn over both and follows the pointer, its own place
//! dimmed, and the line and the scroll are in the list under the pointer. Let go outside both boxes, or
//! within the second list, it stays where it was. With the focus on a row the system's own keys for a
//! list move it, up and down by [`moves_item`] and into the other list by [`moves_across`].
//!
//! The pair changes nothing of itself: it says what was asked ([`Paired`]) and is given the rows anew.

use masonry::accesskit::{Node, Role};
use masonry::core::keyboard::{Key, KeyState, NamedKey};
use masonry::core::{
    AccessCtx, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx,
    PointerButton, PointerEvent, PointerScrollEvent, PropertiesMut, PropertiesRef, RegisterCtx,
    TextEvent, Update, UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::dpi::{LogicalPosition, PhysicalPosition};
use masonry::imaging::Painter;
use masonry::kurbo::{
    Affine, Axis, BezPath, Line as Segment, Point, Rect, RoundedRect, Size, Stroke, Vec2,
};
use masonry::layout::{AsUnit, LayoutSize, LenReq, Length, SizeDef};
use masonry::widgets::Flex;
use tracing::{Span, trace_span};

use super::elided::Elided;
use super::icon::path_of;
use super::list_row::ListRow;
use super::scroll::Scroll;
use super::sortable::{THRESHOLD, fade, gap, mark, place, pull, pulled};
use crate::look;
use crate::look::color;
use crate::look::size::{
    BUTTON, CORNERS, CORNERS_CELL, GAP, GAP_LARGE, ICON, ICON_BAR, LINE, ROW, STROKE, TEXT_LINE,
    middle,
};
use crate::press::{Platform, moves_across, moves_item};
use crate::root::Tree;

/// Between a caption and its box.
const UNDER_CAPTION: f64 = look::size::GAP_SMALL;
/// Between the two lists.
const BETWEEN: f64 = GAP_LARGE;
/// A line of the wheel while a row is dragged, as [`Scroll`]'s own.
const WHEEL: f64 = 5.0 * ROW;

/// Where a row may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goes {
    /// Within its list and into the other.
    Anywhere,
    /// Only into the other.
    Across,
    /// Only within its own.
    Within,
    Nowhere,
}

impl Goes {
    fn within(self) -> bool {
        matches!(self, Goes::Anywhere | Goes::Within)
    }

    fn across(self) -> bool {
        matches!(self, Goes::Anywhere | Goes::Across)
    }
}

/// What a row has before its name.
#[derive(Clone, Debug, PartialEq)]
pub enum PairFace {
    /// The path of an icon.
    Icon(&'static str),
    /// A word in a field.
    Word(String),
    /// A hairline in place of the name.
    Line,
    /// Nothing: the name alone, in the secondary color.
    Bare,
}

/// A row of either list.
#[derive(Clone, Debug, PartialEq)]
pub struct PairRow {
    pub key: String,
    /// The path of what stands first: the grip it is dragged by, or what says that it is not.
    pub mark: &'static str,
    pub face: PairFace,
    pub name: String,
    /// What a screen reader hears after the name.
    pub note: Option<String>,
    pub goes: Goes,
    /// Of a row of the first list, where it would stand in the second, from 0; none: it would be gone.
    pub back: Option<usize>,
}

/// What a list is called, for the eye and a screen reader, and what it says of its keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PairWords {
    pub name: String,
    pub keys: String,
}

/// What was asked of a row, by the pointer or the keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Paired {
    /// To this place of the first list, from 1, counted without the row; none: last.
    Put { key: String, to: Option<usize> },
    /// Out of the first list.
    Off { key: String },
}

/// What a row shows: its mark, its face and its name.
struct Face {
    mark: Option<BezPath>,
    icon: Option<BezPath>,
    line: bool,
    word: Option<WidgetPod<Elided>>,
    /// The word's place, as of the last layout.
    field: Rect,
    name: Option<WidgetPod<Elided>>,
    said: String,
}

impl Face {
    fn new(row: &PairRow) -> Face {
        // The face is heard as a whole.
        let text = |text: &str| Elided::new(text.to_string()).heard(false);
        let name = match row.face {
            PairFace::Line => None,
            PairFace::Bare => Some(text(&row.name).color(color::SECONDARY)),
            _ => Some(text(&row.name)),
        };
        let said = match &row.note {
            Some(note) => format!("{}, {note}", row.name),
            None => row.name.clone(),
        };
        Face {
            mark: path_of(row.mark),
            icon: match row.face {
                PairFace::Icon(path) => path_of(path),
                _ => None,
            },
            line: row.face == PairFace::Line,
            word: match &row.face {
                PairFace::Word(word) => Some(NewWidget::new(text(word)).to_pod()),
                _ => None,
            },
            field: Rect::ZERO,
            name: name.map(|name| NewWidget::new(name).to_pod()),
            said,
        }
    }

    /// Where what stands after the mark begins.
    const AFTER_MARK: f64 = GAP + ICON + GAP;
}

impl Widget for Face {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for text in self.word.iter_mut().chain(&mut self.name) {
            ctx.register_child(text);
        }
    }

    fn measure(
        &mut self,
        _: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Vertical, _) => ROW.px(),
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, size: Size) {
        let mut x = Face::AFTER_MARK;
        let whole = |ctx: &mut LayoutCtx<'_>, text: &mut WidgetPod<Elided>, room: f64| {
            let room = Size::new(room.max(0.0), ROW);
            let size = ctx.compute_size(text, SizeDef::fit(room), LayoutSize::NONE);
            Size::new(size.width.min(room.width), size.height)
        };
        if let Some(word) = &mut self.word {
            let text = whole(ctx, word, size.width - x);
            ctx.run_layout(word, text);
            let wide = (text.width.ceil() + 2.0 * look::size::GAP_SMALL).max(BUTTON);
            let top = middle(ROW, TEXT_LINE);
            self.field = Rect::new(x, top, x + wide, top + TEXT_LINE);
            let at = Point::new(x + middle(wide, text.width), middle(ROW, text.height));
            ctx.place_child(word, at);
            x += wide + GAP;
        } else if self.icon.is_some() {
            x += BUTTON + GAP;
        }
        if let Some(name) = &mut self.name {
            let text = whole(ctx, name, size.width - x - GAP);
            ctx.run_layout(name, text);
            ctx.place_child(name, Point::new(x, middle(ROW, text.height)));
        }
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let icon = |painter: &mut Painter<'_>, path: &BezPath, x: f64, side: f64, color| {
            let at = Affine::translate((x, middle(ROW, side))) * Affine::scale(side / 24.0);
            let line = Stroke::new(STROKE);
            painter.stroke(at * path.clone(), &line, color).draw();
        };
        if let Some(path) = &self.mark {
            icon(painter, path, GAP, ICON, color::NOTE);
        }
        if let Some(path) = &self.icon {
            let x = Face::AFTER_MARK + middle(BUTTON, ICON_BAR);
            icon(painter, path, x, ICON_BAR, color::INK);
        }
        if self.word.is_some() {
            let field = RoundedRect::from_rect(self.field.inset(-LINE.get() / 2.0), CORNERS);
            painter.fill(field, color::graph::FIELD).draw();
            let line = Stroke::new(LINE.get());
            painter.stroke(field, &line, color::BORDER).draw();
        }
        if self.line {
            let y = middle(ROW, LINE.get()) + LINE.get() / 2.0;
            let line = Segment::new((Face::AFTER_MARK, y), (ctx.content_box().width() - GAP, y));
            painter
                .stroke(line, &Stroke::new(LINE.get()), color::NOTE)
                .draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Label
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_value(self.said.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        let texts = self.word.iter().chain(&self.name);
        texts.map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Face", id = id.trace())
    }
}

/// The dragged row, over both lists.
struct Lifted(WidgetPod<Face>);

impl Widget for Lifted {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.0);
    }

    fn measure(
        &mut self,
        _: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        _: Axis,
        _: LenReq,
        _: Option<Length>,
    ) -> Length {
        ROW.px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.0, size);
        ctx.place_child(&mut self.0, Point::ORIGIN);
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        // Not the color of the line, which is over it.
        let row = RoundedRect::from_rect(ctx.content_box().inset(-LINE.get() / 2.0), CORNERS);
        painter.fill(row, color::ROW_HOVER).draw();
        let line = Stroke::new(LINE.get());
        painter.stroke(row, &line, color::BORDER).draw();
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_hidden();
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.0.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Lifted", id = id.trace())
    }
}

/// The rows of one list, in its scroll. It takes the keys that move a row, before the scroll would.
struct Column {
    rows: Vec<WidgetPod<ListRow>>,
    /// The key of each row and where it may go.
    goes: Vec<(String, Goes)>,
    first: bool,
    platform: Platform,
    words: PairWords,
    /// The row that is dragged.
    dimmed: Option<usize>,
}

impl Column {
    /// The widgets of these rows, each of them one the arrows reach and the first a stop of Tab.
    fn widgets(rows: &[PairRow]) -> Vec<WidgetPod<ListRow>> {
        let row = |(at, row): (u32, &PairRow)| {
            let face = NewWidget::new(Face::new(row));
            let named = vec![face.id()];
            let list = ListRow::new(face.erased(), false, false, false, None);
            let mut list = list.list(Vec::new()).named(named).keys(true).stop(at == 0);
            list.stand(at);
            NewWidget::new(list).to_pod()
        };
        (0..).zip(rows).map(row).collect()
    }

    fn goes(rows: &[PairRow]) -> Vec<(String, Goes)> {
        rows.iter().map(|row| (row.key.clone(), row.goes)).collect()
    }

    fn set(mut column: WidgetMut<'_, dyn Widget>, rows: &[PairRow]) {
        let mut column = column.downcast::<Column>();
        column.widget.goes = Column::goes(rows);
        let old = std::mem::replace(&mut column.widget.rows, Column::widgets(rows));
        for row in old {
            column.ctx.remove_child(row);
        }
        column.ctx.children_changed();
        column.ctx.request_layout();
    }

    fn dim(mut column: WidgetMut<'_, dyn Widget>, row: Option<usize>) {
        let mut column = column.downcast::<Column>();
        column.widget.dimmed = row;
        column.ctx.request_render();
    }
}

impl Widget for Column {
    type Action = Paired;

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let TextEvent::Keyboard(key) = event else {
            return;
        };
        let along = moves_item(key, self.platform);
        let across = moves_across(key, self.platform);
        if along.is_none() && across.is_none() {
            return;
        }
        // Taken where the row does not go too: else the scroll would.
        ctx.set_handled();
        let row = self.rows.iter().position(|row| row.id() == ctx.target());
        let Some((from, (key, goes))) = row.and_then(|row| Some((row, self.goes.get(row)?))) else {
            return;
        };
        let key = key.clone();
        let asked = match (along, across) {
            (Some(down), _) if self.first && goes.within() => {
                // The places are counted from 1.
                let to = if down { from + 2 } else { from };
                let there = (1..=self.rows.len()).contains(&to);
                there.then_some(Paired::Put { key, to: Some(to) })
            }
            (_, Some(true)) if self.first && goes.across() => Some(Paired::Off { key }),
            (_, Some(false)) if !self.first && goes.across() => Some(Paired::Put { key, to: None }),
            _ => None,
        };
        if let Some(asked) = asked {
            ctx.submit_action::<Paired>(asked);
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for row in &mut self.rows {
            ctx.register_child(row);
        }
    }

    fn measure(
        &mut self,
        _: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Vertical, _) => (ROW * self.rows.len() as f64).px(),
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, size: Size) {
        for (at, row) in self.rows.iter_mut().enumerate() {
            ctx.run_layout(row, Size::new(size.width, ROW));
            ctx.place_child(row, Point::new(0.0, ROW * at as f64));
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn post_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        if let Some(row) = self.dimmed {
            let (width, top) = (ctx.content_box().width(), ROW * row as f64);
            fade(painter, Rect::new(0.0, top, width, top + ROW));
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::List
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.words.name.clone());
        node.set_description(self.words.keys.clone());
        node.set_size_of_set(self.rows.len());
    }

    fn children_ids(&self) -> ChildrenIds {
        self.rows.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Column", id = id.trace())
    }
}

/// One of the two lists, as the pair holds it.
struct Side {
    rows: Vec<PairRow>,
    column: WidgetId,
    caption: WidgetPod<Elided>,
    scroll: WidgetPod<Scroll<Flex>>,
    /// The inside of the box, and how far its content is scrolled.
    view: Rect,
    offset: f64,
}

impl Side {
    fn new(rows: Vec<PairRow>, words: PairWords, first: bool, platform: Platform) -> Side {
        // The list has the same name.
        let caption = Elided::new(words.name.clone()).heard(false);
        let column = NewWidget::new(Column {
            rows: Column::widgets(&rows),
            goes: Column::goes(&rows),
            first,
            platform,
            words,
            dimmed: None,
        });
        Side {
            rows,
            column: column.id(),
            caption: NewWidget::new(caption.color(color::CAPTION)).to_pod(),
            scroll: {
                let content = Flex::column().with_fixed(column);
                NewWidget::new(Scroll::new(NewWidget::new(content))).to_pod()
            },
            view: Rect::ZERO,
            offset: 0.0,
        }
    }

    /// Where the first row begins.
    fn top(&self) -> f64 {
        self.view.y0 - self.offset
    }
}

/// A press on a row: the list, the row, the pointer's distance from the row's corner, the pointer's y
/// in the pair and the pointer in the window.
#[derive(Clone, Copy)]
struct Press {
    side: usize,
    row: usize,
    grab: Vec2,
    y: f64,
    window: Point,
}

/// Where a dragged row would go.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    side: usize,
    /// The gap of that list where the line stands; none: the row would be gone.
    gap: Option<usize>,
    /// The place in the first list, from 1, without the row.
    to: usize,
}

/// The two lists.
pub struct SortablePair {
    sides: [Side; 2],
    platform: Platform,
    /// The height of a box.
    high: f64,
    press: Option<Press>,
    /// The pointer while a drag goes on, and the row under it.
    drag: Option<Point>,
    lifted: Option<WidgetPod<Lifted>>,
    /// An Escape canceled a drag: its release is taken too.
    escaped: bool,
}

impl SortablePair {
    /// The two lists with their rows and their words, each in a box of `high` logical pixels.
    pub fn new(
        rows: [Vec<PairRow>; 2],
        words: [PairWords; 2],
        platform: Platform,
        high: f64,
    ) -> SortablePair {
        let ([first, second], [its, others]) = (rows, words);
        SortablePair {
            sides: [
                Side::new(first, its, true, platform),
                Side::new(second, others, false, platform),
            ],
            platform,
            high,
            press: None,
            drag: None,
            lifted: None,
            escaped: false,
        }
    }

    /// The rows anew. What they said before is gone with their widgets, the focus too.
    pub fn set_rows(this: &mut WidgetMut<'_, Self>, rows: [Vec<PairRow>; 2]) {
        for (side, rows) in this.widget.sides.iter_mut().zip(rows) {
            if side.rows == rows {
                continue;
            }
            side.rows.clone_from(&rows);
            (this.ctx).mutate_later(side.column, move |column| Column::set(column, &rows));
        }
    }

    /// The rows of the two lists.
    pub fn rows(&self) -> [&[PairRow]; 2] {
        self.sides.each_ref().map(|side| side.rows.as_slice())
    }

    /// The widgets of the rows of the two lists of the pair `pair`, as of the last edit.
    pub fn widgets(tree: &impl Tree, pair: WidgetId) -> [Vec<WidgetId>; 2] {
        let columns = tree.look(pair, |pair| {
            let pair = pair.downcast::<SortablePair>();
            pair.map(|pair| pair.inner().sides.each_ref().map(|side| side.column))
        });
        let Some(columns) = columns.flatten() else {
            return Default::default();
        };
        columns.map(|column| {
            let rows = tree.look(column, |column| {
                let column = column.downcast::<Column>();
                column.map(|column| column.inner().rows.iter().map(WidgetPod::id).collect())
            });
            rows.flatten().unwrap_or_default()
        })
    }

    /// Whether a row is pressed or dragged.
    pub fn is_pressed(&self) -> bool {
        self.press.is_some()
    }

    fn row(&self, press: Press) -> Option<&PairRow> {
        self.sides.get(press.side)?.rows.get(press.row)
    }

    /// The list whose box `at` is in.
    fn under(&self, at: Point) -> Option<usize> {
        self.sides.iter().position(|side| side.view.contains(at))
    }

    /// Where the row pressed would go, let go at `at`.
    fn target(&self, press: Press, at: Point) -> Option<Target> {
        let over = self.under(at)?;
        let (row, side) = (self.row(press)?, self.sides.get(over)?);
        let (y, count) = (at.y - side.top(), side.rows.len());
        let (gap, to) = match (press.side, over) {
            (0, 0) if row.goes.within() => (Some(gap(y, count)), place(press.row, y, count)),
            (0, 1) if row.goes.across() => (row.back, 0),
            (1, 0) if row.goes.across() => (Some(gap(y, count)), gap(y, count) + 1),
            _ => return None,
        };
        Some(Target {
            side: over,
            gap,
            to,
        })
    }

    /// How the drag scrolls now, and which list: the one the pointer is over or beyond, where the row
    /// may go there.
    fn pull(&self) -> Option<(WidgetId, (f64, f64))> {
        let (press, at) = (self.press?, self.drag?);
        let over =
            (self.sides.iter()).position(|side| (side.view.x0..side.view.x1).contains(&at.x))?;
        let side = self.sides.get(over)?;
        // Past the edge the row would go where it would at the edge.
        let last = side.view.y1 - LINE.get();
        self.target(press, Point::new(at.x, at.y.clamp(side.view.y0, last)))?;
        let pressed = (press.side == over).then_some(press.y);
        let pull = pull(side.view, side.top(), side.rows.len(), pressed, at.y)?;
        Some((side.scroll.id(), pull))
    }

    /// The press or the drag ended: every row back in its place; whether a drag ran.
    fn stop(&mut self, ctx: &mut EventCtx<'_>) -> bool {
        let press = self.press.take();
        let ran = self.drag.take().is_some();
        if let Some(lifted) = self.lifted.take() {
            ctx.remove_child(lifted);
        }
        if let Some(side) = press
            .filter(|_| ran)
            .and_then(|press| self.sides.get(press.side))
        {
            ctx.mutate_later(side.column, |column| Column::dim(column, None));
        }
        if ran {
            ctx.children_changed();
            ctx.request_layout();
            ctx.request_render();
        }
        ran
    }

    /// The press or the drag ended; a drag gives back the focus it took.
    fn end(&mut self, ctx: &mut EventCtx<'_>) {
        if self.stop(ctx) && ctx.has_focus_target() {
            ctx.resign_focus();
        }
    }

    /// The row pressed is lifted, and the keys are the pair's, for Escape.
    fn lift(&mut self, ctx: &mut EventCtx<'_>, press: Press) {
        let (Some(row), Some(side)) = (self.row(press), self.sides.get(press.side)) else {
            return;
        };
        let face = NewWidget::new(Face::new(row)).to_pod();
        ctx.mutate_later(side.column, move |column| {
            Column::dim(column, Some(press.row))
        });
        self.lifted = Some(NewWidget::new(Lifted(face)).to_pod());
        ctx.children_changed();
        ctx.request_focus();
    }

    /// The pointer went on to `at`. As it comes into the second list, the place where the row will stand
    /// is brought into view, for it is not where the pointer is.
    fn drag_to(&mut self, ctx: &mut EventCtx<'_>, press: Press, at: Point) {
        let over = |pair: &SortablePair, at| Some(pair.target(press, at)?.side);
        let before = self.drag.and_then(|before| over(self, before));
        self.drag = Some(at);
        if let Some(Target {
            side: 1,
            gap: Some(gap),
            ..
        }) = self.target(press, at)
            && before != Some(1)
            && let Some(side) = self.sides.get(1)
        {
            let (y, high) = (gap as f64 * ROW, side.view.height());
            if !(side.offset..=side.offset + high).contains(&y) {
                ctx.mutate_later(side.scroll.id(), move |mut scroll| {
                    let mut scroll = scroll.downcast::<Scroll<Flex>>();
                    Scroll::to(&mut scroll, y - (high / 2.0).round());
                });
            }
        }
        if self.pull().is_some() {
            ctx.request_anim_frame();
        }
        ctx.request_layout();
        ctx.request_render();
    }

    /// Told by the scroll of the list `SIDE` how far it is scrolled, whoever scrolled it.
    fn told<const SIDE: usize>(mut pair: WidgetMut<'_, dyn Widget>, _: Rect, offset: f64) {
        let mut pair = pair.downcast::<SortablePair>();
        let Some(side) = pair.widget.sides.get_mut(SIDE) else {
            return;
        };
        if std::mem::replace(&mut side.offset, offset) != offset && pair.widget.drag.is_some() {
            pair.ctx.request_render();
            pair.ctx.request_anim_frame();
        }
    }
}

impl Widget for SortablePair {
    type Action = Paired;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(e)
                if e.button == Some(PointerButton::Primary) && !e.state.modifiers.ctrl() =>
            {
                self.end(ctx);
                let at = ctx.local_position(e.state.position);
                let found = self.under(at).and_then(|over| {
                    let side = self.sides.get(over)?;
                    let y = at.y - side.top();
                    let row = (y / ROW).floor() as usize;
                    let goes = side.rows.get(row)?.goes != Goes::Nowhere;
                    goes.then_some(Press {
                        side: over,
                        row,
                        grab: Vec2::new(at.x - side.view.x0, y - row as f64 * ROW),
                        y: at.y,
                        window: ctx.to_window(at),
                    })
                });
                if found.is_some() {
                    self.press = found;
                    ctx.capture_pointer();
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
                if self.drag.is_none() {
                    // By the pointer's own way in the window, as in one list.
                    if (ctx.to_window(at) - press.window).hypot() <= THRESHOLD {
                        return;
                    }
                    self.lift(ctx, press);
                }
                self.drag_to(ctx, press, at);
                ctx.set_handled();
            }
            PointerEvent::Scroll(PointerScrollEvent { delta, .. }) if self.drag.is_some() => {
                // The pair has the pointer, so the list under it does not see the wheel.
                let over = self.drag.and_then(|at| self.sides.get(self.under(at)?));
                if let Some(side) = over {
                    let scale = ctx.scale_factor();
                    let of = |x: f64, y: f64| PhysicalPosition {
                        x: x * scale,
                        y: y * scale,
                    };
                    let page = of(side.view.width(), side.view.height());
                    let delta = delta.to_pixel_delta(of(WHEEL, WHEEL), page);
                    let LogicalPosition { y, .. } = delta.to_logical::<f64>(scale);
                    ctx.mutate_later(side.scroll.id(), move |mut scroll| {
                        Scroll::by(&mut scroll.downcast::<Scroll<Flex>>(), -y);
                    });
                }
                ctx.set_handled();
            }
            PointerEvent::Up(e) => {
                let (Some(press), Some(_)) = (self.press, self.drag) else {
                    self.press = None;
                    return;
                };
                let at = ctx.local_position(e.state.position);
                let key = self.row(press).map(|row| row.key.clone());
                let asked = key.zip(self.target(press, at));
                let asked = asked.and_then(|(key, target)| match target.side {
                    0 if press.side == 0 && target.to == press.row + 1 => None,
                    0 => Some(Paired::Put {
                        key,
                        to: Some(target.to),
                    }),
                    _ => Some(Paired::Off { key }),
                });
                if let Some(asked) = asked {
                    ctx.submit_action::<Paired>(asked);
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
        _: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let TextEvent::Keyboard(key) = event else {
            return;
        };
        let moves = moves_item(key, self.platform).or(moves_across(key, self.platform));
        if self.drag.is_some() && moves.is_some() {
            ctx.set_handled();
        }
        if key.key != Key::Named(NamedKey::Escape) {
            return;
        }
        // The drag canceled; Escape goes no further, its release neither: the focus is given back at
        // the release.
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

    fn on_anim_frame(&mut self, ctx: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, interval: u64) {
        let Some((scroll, pull)) = self.pull() else {
            return;
        };
        let by = pulled(pull, interval);
        ctx.mutate_later(scroll, move |mut scroll| {
            Scroll::by(&mut scroll.downcast::<Scroll<Flex>>(), by);
        });
        ctx.request_anim_frame();
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, event: &Update) {
        if let Update::WidgetAdded = event {
            let own = ctx.widget_id();
            let [first, second] = self.sides.each_ref().map(|side| side.scroll.id());
            for (scroll, told) in [
                (first, SortablePair::told::<0> as super::scroll::Told),
                (second, SortablePair::told::<1>),
            ] {
                ctx.mutate_later(scroll, move |mut scroll| {
                    let mut scroll = scroll.downcast::<Scroll<Flex>>();
                    Scroll::tell(&mut scroll, Some((own, told)));
                });
            }
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for side in &mut self.sides {
            ctx.register_child(&mut side.caption);
            ctx.register_child(&mut side.scroll);
        }
        if let Some(lifted) = &mut self.lifted {
            ctx.register_child(lifted);
        }
    }

    fn measure(
        &mut self,
        _: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Vertical, _) => (TEXT_LINE + UNDER_CAPTION + self.high).px(),
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, size: Size) {
        let wide = ((size.width - BETWEEN) / 2.0).floor().max(0.0);
        let top = TEXT_LINE + UNDER_CAPTION;
        let mut x = 0.0;
        for side in &mut self.sides {
            let room = Size::new(wide, TEXT_LINE);
            let caption = ctx.compute_size(&mut side.caption, SizeDef::fit(room), LayoutSize::NONE);
            let caption = Size::new(caption.width.min(wide), caption.height);
            ctx.run_layout(&mut side.caption, caption);
            let y = middle(TEXT_LINE, caption.height);
            ctx.place_child(&mut side.caption, Point::new(x, y));
            side.view = Rect::new(x, top, x + wide, top + self.high).inset(-LINE.get());
            ctx.run_layout(&mut side.scroll, side.view.size());
            ctx.place_child(&mut side.scroll, side.view.origin());
            x = size.width - wide;
        }
        let row = self
            .press
            .and_then(|press| Some((press, self.sides.get(press.side)?)));
        if let (Some(lifted), Some(at), Some((press, side))) = (&mut self.lifted, self.drag, row) {
            ctx.run_layout(lifted, Size::new(side.view.width(), ROW));
            ctx.place_child(lifted, at - press.grab);
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        for side in &self.sides {
            let edge = RoundedRect::from_rect(side.view.inset(LINE.get() / 2.0), CORNERS_CELL);
            painter.fill(edge, color::keys::GROUND).draw();
            let line = Stroke::new(LINE.get());
            painter.stroke(edge, &line, color::HAIRLINE).draw();
        }
    }

    fn post_paint(
        &mut self,
        _: &mut PaintCtx<'_>,
        _: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let (Some(press), Some(at)) = (self.press, self.drag) else {
            return;
        };
        let target = self.target(press, at);
        let Some((gap, side)) = target.and_then(|target| {
            let gap = target.gap?;
            Some((gap, self.sides.get(target.side)?))
        }) else {
            return;
        };
        let (y, view) = (side.top() + gap as f64 * ROW, side.view);
        if (view.y0 - LINE.get()..=view.y1 + LINE.get()).contains(&y) {
            mark(painter, [view.x0, view.x1], y.clamp(view.y0, view.y1));
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        let sides = self.sides.iter();
        let ids = sides.flat_map(|side| [side.caption.id(), side.scroll.id()]);
        ids.chain(self.lifted.iter().map(WidgetPod::id)).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("SortablePair", id = id.trace())
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]
mod tests {
    use masonry::core::{KeyboardEvent, Modifiers, WidgetTag};
    use masonry_testing::{TestHarness, TestHarnessParams};

    use super::*;
    use crate::testing::properties;

    const PAIR: WidgetTag<SortablePair> = WidgetTag::named("pair");
    const ROWS: usize = 40;
    /// The rows a box shows.
    const SEEN: f64 = 10.0;
    /// The rows of the first list that are not as the others.
    const FIXED: usize = 0;
    const HELD: usize = 1;
    const WITHIN: usize = 5;
    /// Where a row of the first list would stand in the second.
    const BACK: usize = 4;

    type Harness = TestHarness<SortablePair>;

    /// Two lists of [`ROWS`] rows by the keys a0, a1 and b0, b1.
    fn harness(platform: Platform) -> Harness {
        let row = |list: &str, at: usize| PairRow {
            key: format!("{list}{at}"),
            mark: "M9 6H9.1",
            face: PairFace::Bare,
            name: format!("{list}{at}"),
            note: None,
            goes: match (list, at) {
                ("b", _) | (_, HELD) => Goes::Across,
                (_, FIXED) => Goes::Nowhere,
                (_, WITHIN) => Goes::Within,
                _ => Goes::Anywhere,
            },
            back: (list == "a").then_some(BACK),
        };
        let rows = ["a", "b"].map(|list| (0..ROWS).map(|at| row(list, at)).collect());
        let high = SEEN * ROW + 2.0 * LINE.get();
        let pair = SortablePair::new(rows, Default::default(), platform, high);
        let mut params = TestHarnessParams::default();
        params.window_size = (400, 400).into();
        TestHarness::create_with(properties(), NewWidget::new(pair).with_tag(PAIR), params)
    }

    /// The point `y` rows under the top of the box of the list `side`.
    fn spot(harness: &Harness, side: usize, y: f64) -> Point {
        let view = harness.get_widget(PAIR).inner().sides[side].view;
        Point::new(view.center().x, view.y0 + y * ROW)
    }

    fn offsets(harness: &Harness) -> [f64; 2] {
        let pair = harness.get_widget(PAIR);
        pair.inner().sides.each_ref().map(|side| side.offset)
    }

    /// The button pressed at `from` and the pointer moved to `to`.
    fn drag(harness: &mut Harness, from: Point, to: Point) {
        harness.mouse_move(from);
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_move(to);
    }

    fn said(harness: &mut Harness) -> Vec<Paired> {
        let actions = std::iter::from_fn(|| harness.pop_action_erased());
        let asked = actions.filter_map(|(action, _)| action.downcast_ref::<Paired>().cloned());
        asked.collect()
    }

    fn dropped(harness: &mut Harness) -> Vec<Paired> {
        harness.mouse_button_release(Some(PointerButton::Primary));
        said(harness)
    }

    fn put(key: &str, to: usize) -> Vec<Paired> {
        let (key, to) = (key.to_string(), Some(to));
        vec![Paired::Put { key, to }]
    }

    fn off(key: &str) -> Vec<Paired> {
        let key = key.to_string();
        vec![Paired::Off { key }]
    }

    /// Whether the line of the drag is drawn at the gap `gap` of the list `side`.
    fn lined(harness: &mut Harness, side: usize, gap: usize) -> bool {
        let y = gap as f64 - offsets(harness)[side] / ROW;
        // Beside the name of the row that follows the pointer.
        let at = spot(harness, side, y) + Vec2::new(60.0, 0.0);
        let drawn = harness.render();
        let pixel = drawn.get_pixel(at.x as u32, at.y as u32).0;
        let under = drawn.get_pixel(at.x as u32, at.y as u32 + 6).0;
        pixel != under
    }

    /// the pointer, one case for each way a row goes or does not.
    #[test]
    fn a_row_goes_between_the_lists() {
        let mut harness = harness(Platform::Linux);
        let at = |harness: &Harness, side, y| spot(harness, side, y);

        // Within the first list, by the place without the row.
        let (from, to) = (at(&harness, 0, 2.5), at(&harness, 0, 4.25));
        drag(&mut harness, from, to);
        assert!(lined(&mut harness, 0, 4) && !lined(&mut harness, 1, 4));
        assert_eq!(dropped(&mut harness), put("a2", 4));

        // Out of it: the line is where the row will stand, wherever the pointer is.
        let to = at(&harness, 1, 7.5);
        drag(&mut harness, from, to);
        assert!(lined(&mut harness, 1, BACK) && !lined(&mut harness, 0, 7));
        assert_eq!(dropped(&mut harness), off("a2"));

        // From the second into the first, which is scrolled.
        harness.mouse_move(from);
        harness.mouse_wheel(Vec2::new(0.0, -12.0 * ROW));
        assert_eq!(offsets(&harness), [12.0 * ROW, 0.0]);
        let (other, to) = (at(&harness, 1, 1.5), at(&harness, 0, 3.25));
        drag(&mut harness, other, to);
        assert!(lined(&mut harness, 0, 15));
        assert_eq!(dropped(&mut harness), put("b1", 16));

        // At the edge of the first list it is the first that scrolls.
        let to = at(&harness, 0, SEEN - 0.4);
        drag(&mut harness, other, to);
        harness.animate_ms(0);
        for _ in 0..4 {
            harness.animate_ms(50);
        }
        let [first, second] = offsets(&harness);
        assert!(first > 12.0 * ROW && second == 0.0, "{first}, {second}");
        let gap = ((first + (SEEN - 0.4) * ROW) / ROW).round() as usize;
        assert_eq!(dropped(&mut harness), put("b1", gap + 1));

        // Out of both, within the second list, and after Escape nothing is said.
        let below = Point::new(from.x, 390.0);
        for to in [below, at(&harness, 1, 6.5)] {
            drag(&mut harness, other, to);
            assert_eq!(dropped(&mut harness), [], "let go at {to}");
        }
        drag(&mut harness, other, from);
        harness.process_text_event(TextEvent::key_down(Key::Named(NamedKey::Escape)));
        assert_eq!(dropped(&mut harness), [], "canceled");
        harness.process_text_event(TextEvent::key_up(Key::Named(NamedKey::Escape)));
    }

    /// a fixed row, a held one, and one that stays in its list.
    #[test]
    fn a_row_goes_only_where_it_may() {
        let mut harness = harness(Platform::Linux);
        let [own, other] = [(0, 7.25), (1, 7.25)].map(|(side, y)| spot(&harness, side, y));
        for (row, within, across) in [
            (FIXED, vec![], vec![]),
            (HELD, vec![], off("a1")),
            (WITHIN, put("a5", 7), vec![]),
        ] {
            let from = spot(&harness, 0, row as f64 + 0.5);
            for (to, asked) in [(own, within), (other, across)] {
                drag(&mut harness, from, to);
                let lifted = harness.get_widget(PAIR).inner().drag.is_some();
                assert_eq!(lifted, row != FIXED, "a{row}");
                assert_eq!(dropped(&mut harness), asked, "a{row} to {to}");
            }
        }
    }

    /// by the keys up, down and across, a row that may not go nowhere.
    #[test]
    fn a_row_goes_by_the_keys() {
        for (platform, modifiers) in [
            (Platform::MacOs, Modifiers::CONTROL.union(Modifiers::META)),
            (Platform::Windows, Modifiers::ALT.union(Modifiers::SHIFT)),
            (Platform::Linux, Modifiers::ALT),
        ] {
            let mut harness = harness(platform);
            let mut told = |side: usize, row: usize| {
                let pair = harness.get_widget(PAIR).id();
                let id = SortablePair::widgets(harness.render_root(), pair)[side][row];
                assert!(harness.render_root().focus_on(Some(id)));
                use NamedKey::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp};
                [ArrowUp, ArrowDown, ArrowLeft, ArrowRight].map(|arrow| {
                    let event = KeyboardEvent {
                        state: KeyState::Down,
                        key: Key::Named(arrow),
                        modifiers,
                        ..KeyboardEvent::default()
                    };
                    harness.process_text_event(TextEvent::Keyboard(event));
                    said(&mut harness)
                })
            };
            let none = Vec::new;
            let on = |key: &str| {
                let (key, to) = (key.to_string(), None);
                vec![Paired::Put { key, to }]
            };
            let case = format!("{platform:?}");
            assert_eq!(
                told(0, 7),
                [put("a7", 7), put("a7", 9), none(), off("a7")],
                "{case}"
            );
            let last = ROWS - 1;
            assert_eq!(
                told(0, last),
                [put("a39", last), none(), none(), off("a39")],
                "{case}"
            );
            assert_eq!(told(0, FIXED), [none(), none(), none(), none()], "{case}");
            assert_eq!(told(0, HELD), [none(), none(), none(), off("a1")], "{case}");
            assert_eq!(
                told(0, WITHIN),
                [put("a5", 5), put("a5", 7), none(), none()],
                "{case}"
            );
            assert_eq!(told(1, 3), [none(), none(), on("b3"), none()], "{case}");
        }
    }
}
