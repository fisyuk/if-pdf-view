//! A graph in a tool's settings: a line over two axes in
//! percent and the white marks that a press within [`NEAR`] takes. Dragged, a mark submits a
//! [`GraphAct`] for each new tenth of a percent under the pointer, as it is there and not added
//! up; the command's answer comes back by [`GraphView::set`], in place, so the drag outlives it.
//! It never takes the keyboard's focus: the same numbers stand in the fields above it.

use ifpdf_view_commands::{Graph, GraphMark};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, CursorIcon, EventCtx, LayoutCtx, MeasureCtx, NewWidget, PaintCtx,
    PointerButton, PointerEvent, PropertiesMut, PropertiesRef, QueryCtx, RegisterCtx,
    StyleProperty, Update, UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, BezPath, Circle, Join, Line, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length, SizeDef};
use masonry::peniko::Color;
use masonry::properties::ContentColor;
use masonry::widgets::Label;
use tracing::{Span, trace_span};

use crate::content::SECONDARY;
use crate::widgets::amount;

/// The field: from the left, where the numbers of the axis up stand, from the top, its height,
/// and the room under it for the numbers of the axis across.
const LEFT: f64 = 26.0;
const TOP: f64 = 2.0;
const HIGH: f64 = 112.0;
const UNDER: f64 = 18.0;
/// The widget's width where it is asked for the least.
const WIDTH: f64 = 120.0;
const FONT: f32 = 12.0;
/// A number's distance from the field, and an axis's name's from its corner.
const NUMBER: f64 = 5.0;
const NAME: f64 = 6.0;
/// The numbers' boxes are higher than their digits by this, above and below.
const OVER: f64 = 3.0;
/// A mark's radius to the middle of its ring, and how near to its middle a press takes it.
const MARK: f64 = 5.5;
/// The radius of a measured point's dot.
const DOT: f64 = 2.5;
const NEAR: f64 = 12.0;

const FIELD: Color = Color::from_rgb8(0x1b, 0x1b, 0x1b);
const EDGE: Color = Color::from_rgb8(0x55, 0x55, 0x55);
const GRID: Color = Color::from_rgb8(0x33, 0x33, 0x33);
const SAME: Color = Color::from_rgb8(0x77, 0x77, 0x77);
const LINE: Color = Color::from_rgb8(0x6e, 0xa0, 0xf0);
const RING: Color = Color::from_rgb8(0x2f, 0x5f, 0x9e);

/// The mark with this index asks for `percent`, a whole number of tenths within its limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GraphAct {
    pub mark: usize,
    pub percent: f64,
}

/// A mark under a drag: its index and the last percent asked for, in tenths.
struct Taken {
    mark: usize,
    asked: f64,
}

pub(crate) struct GraphView {
    drawn: Graph,
    name: String,
    /// The numbers of the axis up from 0, those of the axis across, then the axes' names, across
    /// and up.
    labels: Vec<WidgetPod<Label>>,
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

impl GraphView {
    /// The graph `name`, its axes named `axes`, across and up.
    pub(crate) fn new(drawn: Graph, name: String, axes: [String; 2]) -> GraphView {
        let number = |part: f64| amount::shown(drawn.most * part, 1);
        let up = [0.0, 0.5, 1.0].map(number);
        let across = [number(0.0), number(0.5), format!("{} %", number(1.0))];
        let label = |text: String| {
            let label = Label::new(text).with_style(StyleProperty::FontSize(FONT));
            let label = NewWidget::new(label).with_props(ContentColor::new(SECONDARY));
            label.to_pod()
        };
        let texts = up.into_iter().chain(across).chain(axes);
        GraphView {
            labels: texts.map(label).collect(),
            drawn,
            name,
            quiet: Rect::ZERO,
            taken: None,
            last: Point::ZERO,
        }
    }

    /// Sets the line and the marks; a drag goes on while its mark is shown.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, now: Graph) {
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
    fn near(&self, field: Rect, at: Point) -> Option<(usize, &GraphMark)> {
        let away = |mark: &GraphMark| self.place(field, mark.at).distance(at);
        (self.drawn.marks.iter().enumerate())
            .filter(|(_, mark)| mark.shown && away(mark) <= NEAR)
            .min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)))
    }

    /// The tenths of a percent under the pointer along the mark's axis, within its limits.
    fn under(&self, field: Rect, at: Point, mark: &GraphMark) -> f64 {
        let part = if mark.up {
            (field.y1 - at.y) / field.height()
        } else {
            (at.x - field.x0) / field.width()
        };
        let percent = (part * self.drawn.most).min(mark.most).max(mark.least);
        (percent * 10.0).round()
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
    }

    fn update(&mut self, _: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, event: &Update) {
        if matches!(event, Update::ActiveChanged(false)) {
            self.taken = None;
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
        for label in &mut self.labels {
            ctx.register_child(label);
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
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => WIDTH.px(),
            (Axis::Vertical, _) => (TOP + HIGH + UNDER).px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let field = field(size);
        for (index, label) in self.labels.iter_mut().enumerate() {
            let own = ctx.compute_size(label, SizeDef::fit(size), size.into());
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
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let field = field(ctx.content_box().size());
        let thin = Stroke::new(1.0);
        painter.fill(field, FIELD).draw();
        for part in [0.25, 0.5, 0.75] {
            let x = (field.x0 + part * field.width()).floor() + 0.5;
            let y = (field.y1 - part * field.height()).floor() + 0.5;
            for line in [
                Line::new((x, field.y0), (x, field.y1)),
                Line::new((field.x0, y), (field.x1, y)),
            ] {
                painter.stroke(line, &thin, GRID).draw();
            }
        }
        let same = Line::new((field.x0, field.y1), (field.x1, field.y0));
        let dashed = Stroke::new(1.0).with_dashes(0.0, [3.0, 3.0]);
        painter.stroke(same, &dashed, SAME).draw();
        painter.fill(self.quiet, FIELD).draw();
        painter.stroke(field.inset(-0.5), &thin, EDGE).draw();

        let mut line = BezPath::new();
        for at in &self.drawn.line {
            let at = self.place(field, *at);
            if line.elements().is_empty() {
                line.move_to(at);
            } else {
                line.line_to(at);
            }
        }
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
        });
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
            painter.fill(circle, Color::WHITE).draw();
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
        self.labels.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("GraphView", id = id.trace())
    }
}
