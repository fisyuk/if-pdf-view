//! A graph in a tool's settings: a line over two axes in
//! percent and the white marks that a press within [`NEAR`] takes. Dragged, a mark submits a
//! [`GraphAct`] for each new tenth of a percent under the pointer, as it is there and not added
//! up; the command's answer comes back by [`GraphView::set`], in place, so the drag outlives it.
//! It never takes the keyboard's focus: the same numbers stand in the fields above it.
//!
//! In the place of the line it may have lines with names, listed under the numbers of
//! the axis across: a name under the pointer shows its line over the others, paled.

use crate::look;
use crate::look::size::{CORNERS_SMALL, LINE_HEIGHT, by_small};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, CursorIcon, EventCtx, LayoutCtx, MeasureCtx, NewWidget, PaintCtx,
    PointerButton, PointerEvent, PropertiesMut, PropertiesRef, QueryCtx, RegisterCtx, Update,
    UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, BezPath, Circle, Join, Line, Point, Rect, Size, Stroke, Vec2};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length, SizeDef};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use super::amount;
use super::elided::Elided;

/// The field: from the left, where the numbers of the axis up stand, from the top, its height,
/// and the room under it for the numbers of the axis across.
const LEFT: f64 = NUMBER + by_small(21.0);
const TOP: f64 = 2.0;
const HIGH: f64 = 112.0;
const UNDER: f64 = OVER + ((FONT * LINE_HEIGHT) as f64).ceil();
/// The widget's width where it is asked for the least.
const WIDTH: f64 = 120.0;
const FONT: f32 = look::size::TEXT_SMALL;
/// A number's distance from the field, and an axis's name's from its corner.
const NUMBER: f64 = by_small(5.0);
const NAME: f64 = 6.0;
/// The numbers' boxes are higher than their digits by this, above and below.
const OVER: f64 = 3.0;
/// A mark's radius to the middle of its ring, and how near to its middle a press takes it.
const MARK: f64 = 5.5;
/// The radius of a measured point's dot.
const DOT: f64 = 2.5;
const NEAR: f64 = 12.0;
/// A name of the list: its dash, the room beside the dash and at both sides, above and under, and
/// its corners; the room between two names, across and down.
const DASH: Size = Size::new(14.0, 4.0);
const SIDE: f64 = 6.0;
const AIR: f64 = 1.0;
const CORNER: f64 = CORNERS_SMALL;
const APART: Size = Size::new(6.0, 2.0);
/// How seen the other lines stay while one is pointed at.
const PALE: f32 = 0.22;
/// The width of a thin line.
const THIN: f64 = look::size::LINE.get();

const FIELD: Color = look::color::graph::FIELD;
const EDGE: Color = look::color::BORDER;
const GRID: Color = look::color::graph::GRID;
const SAME: Color = look::color::graph::SAME;
const LINE: Color = look::color::graph::LINE;
const RING: Color = look::color::CURRENT;
const POINTED: Color = look::color::graph::POINTED;

/// What a graph shows, its numbers in percent, a place across and then up. What a mark runs is for who
/// made it to know, by its index.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    /// The end of both axes.
    pub most: f64,
    /// The line's points, from left to right.
    pub line: Vec<[f64; 2]>,
    pub marks: Vec<Mark>,
    /// Points drawn as dots on the line.
    pub dots: Vec<[f64; 2]>,
    /// In the place of `line`, the lines with names.
    pub lines: Vec<NamedLine>,
}

/// A mark that is dragged.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub at: [f64; 2],
    /// Moved up and down, else across.
    pub up: bool,
    /// The limits of a drag; `least` is at most `most` for a shown mark alone.
    pub least: f64,
    pub most: f64,
    /// Not shown, it is not drawn and not taken.
    pub shown: bool,
}

/// A line with a name, which [`GraphView::new`] is told beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedLine {
    pub color: [u8; 3],
    /// Its points, from left to right.
    pub at: Vec<[f64; 2]>,
}

/// The mark with this index asks for `percent`, a whole number of tenths within its limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphAct {
    pub mark: usize,
    pub percent: f64,
}

/// A mark under a drag: its index and the last percent asked for, in tenths.
struct Taken {
    mark: usize,
    asked: f64,
}

pub struct GraphView {
    drawn: Drawing,
    name: String,
    /// The numbers of the axis up from 0, those of the axis across, then the axes' names, across
    /// and up.
    labels: Vec<WidgetPod<Elided>>,
    /// The names of the named lines, in their order, and where each stands with its dash.
    names: Vec<WidgetPod<Elided>>,
    items: Vec<Rect>,
    /// The named line pointed at in the list.
    pointed: Option<usize>,
    /// Where the name of the axis across stands: no grid under it.
    quiet: Rect,
    taken: Option<Taken>,
    /// The pointer's last place in the widget.
    last: Point,
}

/// The field in a widget of `size`.
fn field(size: Size) -> Rect {
    Rect::new(LEFT, TOP, size.width.max(LEFT + 1.0), TOP + HIGH)
}

/// Where the names stand whose texts are of these sizes, with their dashes and the room around, as
/// many a line as fit in `width`, from the top of the list.
fn listed(texts: &[Size], width: f64) -> Vec<Rect> {
    let mut at = Point::ZERO;
    let place = |text: &Size| {
        let size = Size::new(
            3.0 * SIDE + DASH.width + text.width,
            text.height.max(DASH.height) + 2.0 * AIR,
        );
        if at.x > 0.0 && at.x + size.width > width {
            at = Point::new(0.0, at.y + size.height + APART.height);
        }
        let item = Rect::from_origin_size(at, size);
        at.x = item.x1 + APART.width;
        item
    };
    texts.iter().map(place).collect()
}

impl GraphView {
    /// The graph `name`, its axes named `axes`, across and up, its lines `names`.
    pub fn new(drawn: Drawing, name: String, axes: [String; 2], names: Vec<String>) -> GraphView {
        let number = |part: f64| amount::shown(drawn.most * part, 1);
        let up = [0.0, 0.5, 1.0].map(number);
        let across = [number(0.0), number(0.5), format!("{} %", number(1.0))];
        let label = |text: String| {
            let label = Elided::told(text)
                .open()
                .size(FONT)
                .color(look::color::SECONDARY);
            NewWidget::new(label).to_pod()
        };
        let texts = up.into_iter().chain(across).chain(axes);
        GraphView {
            labels: texts.map(label).collect(),
            names: (names.into_iter())
                .map(|name| NewWidget::new(Elided::told(name).open()).to_pod())
                .collect(),
            items: Vec::new(),
            pointed: None,
            drawn,
            name,
            quiet: Rect::ZERO,
            taken: None,
            last: Point::ZERO,
        }
    }

    /// Sets the lines and the marks; a drag goes on while its mark is shown.
    pub fn set(this: &mut WidgetMut<'_, Self>, now: Drawing) {
        if this.widget.drawn == now {
            return;
        }
        let shown = |taken: &Taken| now.marks.get(taken.mark).is_some_and(|mark| mark.shown);
        if !this.widget.taken.as_ref().is_some_and(shown) {
            this.widget.taken = None;
        }
        this.widget.drawn = now;
        this.ctx.request_render();
    }

    /// The place of `[across, up]`, percent.
    fn place(&self, field: Rect, [x, y]: [f64; 2]) -> Point {
        let most = self.drawn.most;
        Point::new(
            field.x0 + x / most * field.width(),
            field.y1 - y / most * field.height(),
        )
    }

    /// The nearest mark that a press at `at` takes: one not shown has no place.
    fn near(&self, field: Rect, at: Point) -> Option<(usize, &Mark)> {
        let away = |mark: &Mark| self.place(field, mark.at).distance(at);
        (self.drawn.marks.iter().enumerate())
            .filter(|(_, mark)| mark.shown && away(mark) <= NEAR)
            .min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)))
    }

    /// The tenths of a percent under the pointer along the mark's axis, within its limits.
    fn under(&self, field: Rect, at: Point, mark: &Mark) -> f64 {
        let part = if mark.up {
            (field.y1 - at.y) / field.height()
        } else {
            (at.x - field.x0) / field.width()
        };
        let percent = (part * self.drawn.most).min(mark.most).max(mark.least);
        (percent * 10.0).round()
    }

    /// Points at the named line `at` in the list, or at none.
    fn point(&mut self, at: Option<usize>) -> bool {
        std::mem::replace(&mut self.pointed, at) != at
    }

    /// The path of a line through its points.
    fn path(&self, field: Rect, points: &[[f64; 2]]) -> BezPath {
        let mut path = BezPath::new();
        for at in points {
            let at = self.place(field, *at);
            if path.elements().is_empty() {
                path.move_to(at);
            } else {
                path.line_to(at);
            }
        }
        path
    }
}

impl Widget for GraphView {
    type Action = GraphAct;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let state = match event {
            PointerEvent::Down(e) | PointerEvent::Up(e) => &e.state,
            PointerEvent::Move(e) => &e.current,
            PointerEvent::Cancel(_) => {
                self.taken = None;
                return;
            }
            _ => return,
        };
        let at = ctx.local_position(state.position);
        self.last = at;
        let field = field(ctx.content_box().size());
        match event {
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                let near = self.near(field, at);
                self.taken = near.map(|(index, mark)| {
                    let [across, up] = mark.at;
                    let at = if mark.up { up } else { across };
                    Taken {
                        mark: index,
                        asked: (at * 10.0).round(),
                    }
                });
                if self.taken.is_some() {
                    ctx.capture_pointer();
                    ctx.set_handled();
                }
            }
            PointerEvent::Move(_) => {
                let taken = self.taken.as_ref();
                let mark = taken.and_then(|taken| self.drawn.marks.get(taken.mark));
                let now = mark.map(|mark| self.under(field, at, mark));
                if let (Some(taken), Some(now)) = (&mut self.taken, now)
                    && taken.asked != now
                {
                    taken.asked = now;
                    ctx.submit_action::<GraphAct>(GraphAct {
                        mark: taken.mark,
                        percent: now / 10.0,
                    });
                }
                ctx.request_cursor_icon_change();
            }
            PointerEvent::Up(e) if e.button == Some(PointerButton::Primary) => {
                if self.taken.take().is_some() {
                    ctx.set_handled();
                }
                ctx.request_cursor_icon_change();
            }
            _ => {}
        }
        let under = self.items.iter().position(|item| item.contains(at));
        if self.point(under.filter(|_| self.taken.is_none())) {
            ctx.request_render();
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, event: &Update) {
        if matches!(event, Update::ActiveChanged(false)) {
            self.taken = None;
        }
        // Of the widget and of a name in it, as `ListRow` has it.
        let left = match event {
            Update::ChildHoveredChanged(on) => !on,
            Update::HoveredChanged(_) => !ctx.has_hovered(),
            _ => false,
        };
        if left && self.point(None) {
            ctx.request_render();
        }
    }

    fn get_cursor(&self, ctx: &QueryCtx<'_>, _pos: Point) -> CursorIcon {
        let mark = match &self.taken {
            Some(taken) => self.drawn.marks.get(taken.mark),
            None => (self.near(field(ctx.content_box().size()), self.last)).map(|(_, mark)| mark),
        };
        match mark.map(|mark| mark.up) {
            Some(true) => CursorIcon::NsResize,
            Some(false) => CursorIcon::EwResize,
            None => CursorIcon::Default,
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for label in self.labels.iter_mut().chain(&mut self.names) {
            ctx.register_child(label);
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
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, LenReq::MinContent) => (LEFT + 2.0 * NAME).px(),
            (Axis::Horizontal, LenReq::MaxContent) => WIDTH.px(),
            (Axis::Vertical, _) => {
                let mut length = |name: &mut _, axis| {
                    let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
                    ctx.compute_length(name, whole, none, axis, None).get()
                };
                let texts: Vec<Size> = (self.names.iter_mut())
                    .map(|name| {
                        let width = length(name, Axis::Horizontal);
                        Size::new(width, length(name, Axis::Vertical))
                    })
                    .collect();
                let width = cross_length.map_or(f64::INFINITY, |width| width.get());
                let list = listed(&texts, width).last().map_or(0.0, |last| last.y1);
                (TOP + HIGH + UNDER + list).px()
            }
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let field = field(size);
        // An axis's name stands in the field.
        let inside = Size::new((field.width() - 2.0 * NAME).max(0.0), size.height);
        for (index, label) in self.labels.iter_mut().enumerate() {
            let room = if index < 6 { size } else { inside };
            let own = ctx.compute_size(label, SizeDef::fit(room), room.into());
            ctx.run_layout(label, own);
            let part = (index % 3) as f64 / 2.0;
            let at = match index {
                0..3 => {
                    let y = field.y1 - part * field.height() - own.height / 2.0;
                    let (top, bottom) = (field.y0 - OVER, field.y1 + OVER - own.height);
                    Point::new(field.x0 - NUMBER - own.width, y.max(top).min(bottom))
                }
                3..6 => {
                    let x = field.x0 + part * (field.width() - own.width);
                    Point::new(x, field.y1 + OVER)
                }
                6 => Point::new(
                    field.x1 - NAME - own.width,
                    field.y1 - NAME + OVER - own.height,
                ),
                _ => Point::new(field.x0 + NAME, field.y0 + NAME - OVER),
            };
            ctx.place_child(label, at);
            if index == 6 {
                self.quiet = Rect::from_origin_size(at, own);
            }
        }
        let texts: Vec<Size> = (self.names.iter_mut())
            .map(|name| {
                let own = ctx.compute_size(name, SizeDef::MAX, LayoutSize::NONE);
                let room = size.width - 3.0 * SIDE - DASH.width;
                let own = Size::new(own.width.min(room.max(0.0)), own.height);
                ctx.run_layout(name, own);
                own
            })
            .collect();
        let under = Vec2::new(0.0, TOP + HIGH + UNDER);
        let items = listed(&texts, size.width).into_iter();
        self.items = items.map(|item| item + under).collect();
        for (name, item) in self.names.iter_mut().zip(&self.items) {
            let at = Vec2::new(2.0 * SIDE + DASH.width, AIR);
            ctx.place_child(name, item.origin() + at);
        }
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let field = field(ctx.content_box().size());
        let thin = Stroke::new(THIN);
        painter.fill(field, FIELD).draw();
        for part in [0.25, 0.5, 0.75] {
            let x = (field.x0 + part * field.width()).floor() + THIN / 2.0;
            let y = (field.y1 - part * field.height()).floor() + THIN / 2.0;
            for line in [
                Line::new((x, field.y0), (x, field.y1)),
                Line::new((field.x0, y), (field.x1, y)),
            ] {
                painter.stroke(line, &thin, GRID).draw();
            }
        }
        let same = Line::new((field.x0, field.y1), (field.x1, field.y0));
        let dashed = Stroke::new(THIN).with_dashes(0.0, [3.0, 3.0]);
        painter.stroke(same, &dashed, SAME).draw();
        painter.fill(self.quiet, FIELD).draw();
        painter.stroke(field.inset(-THIN / 2.0), &thin, EDGE).draw();

        let line = self.path(field, &self.drawn.line);
        // The print may go over the part shown; along zero the line keeps its whole width.
        let room = Rect::new(field.x0, field.y0, field.x1, field.y1 + 2.0);
        let wide = Stroke::new(2.2).with_join(Join::Round);
        painter.with_fill_clip(room, |painter| {
            painter.stroke(&line, &wide, LINE).draw();
            // The measured points as dots on the line.
            for at in &self.drawn.dots {
                painter
                    .fill(Circle::new(self.place(field, *at), DOT), LINE)
                    .draw();
            }
            // The named lines, the first over the last, the one pointed at over all.
            let order = (0..self.drawn.lines.len()).rev();
            let order = order.filter(|index| Some(*index) != self.pointed);
            for index in order.chain(self.pointed) {
                let Some(line) = self.drawn.lines.get(index) else {
                    continue;
                };
                let [r, g, b] = line.color;
                let color = Color::from_rgb8(r, g, b);
                let (width, color) = match self.pointed {
                    Some(pointed) if pointed == index => (2.6, color),
                    Some(_) => (2.0, color.with_alpha(PALE)),
                    None => (2.0, color),
                };
                let wide = Stroke::new(width).with_join(Join::Round);
                let path = self.path(field, &line.at);
                painter.stroke(&path, &wide, color).draw();
            }
        });
        for (index, (line, item)) in self.drawn.lines.iter().zip(&self.items).enumerate() {
            if self.pointed == Some(index) {
                painter.fill(item.to_rounded_rect(CORNER), POINTED).draw();
            }
            let [r, g, b] = line.color;
            let at = Point::new(item.x0 + SIDE, item.center().y - DASH.height / 2.0);
            let dash = Rect::from_origin_size(at, DASH);
            painter.fill(dash, Color::from_rgb8(r, g, b)).draw();
        }
    }

    /// The marks, over the numbers too.
    fn post_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let field = field(ctx.content_box().size());
        for mark in self.drawn.marks.iter().filter(|mark| mark.shown) {
            let circle = Circle::new(self.place(field, mark.at), MARK);
            painter.fill(circle, look::color::graph::MARK_FILL).draw();
            painter.stroke(circle, &Stroke::new(2.0), RING).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Image
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        (self.labels.iter().chain(&self.names))
            .map(WidgetPod::id)
            .collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("GraphView", id = id.trace())
    }
}
