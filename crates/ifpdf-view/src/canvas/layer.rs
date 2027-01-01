//! One layer of a canvas: a widget whose recorded content is kept while it moves.

use std::sync::Arc;

use ifpdf_page::surface::{Piece, piece_rect};
use ifpdf_ui::look::color::FOCUS;
use ifpdf_ui::look::size::{RING, RING_CORNERS};
use ifpdf_view_extension::canvas::{
    Corner, Ground, Line, Named, Path, Picture, Rect as Box4, Role as NamedRole, SizeName, State,
    Step, Text, Thing,
};
use masonry::accesskit::{Action, Node, Role};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction,
    PaintCtx, PropertiesMut, PropertiesRef, RegisterCtx, Widget, WidgetId, WidgetMut, WidgetPod,
    render_text,
};
use masonry::imaging::Painter;
use masonry::kurbo::{
    Affine, Axis, BezPath, Cap, CubicBez, Join, Line as Straight, ParamCurve, ParamCurveArclen,
    PathEl, PathSeg, Point, Rect, RoundedRect, Shape, Size, Stroke, Vec2,
};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::ImageBrush;
use tracing::{Span, trace_span};

use super::look::{Colors, lay, row, size};

/// A layer's map cut into what its recording holds and the shift its widget has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placed {
    pub(super) rest: Affine,
    pub(super) shift: Vec2,
}

impl Placed {
    pub(super) fn of(map: Affine) -> Placed {
        let [a, b, c, d, e, f] = map.as_coeffs();
        Placed {
            rest: Affine::new([a, b, c, d, 0.0, 0.0]),
            shift: Vec2::new(e, f),
        }
    }
}

/// What a layer shows, and the images of it as the toolkit has them, in the order of the things.
#[derive(Clone)]
pub(super) struct Content {
    pub(super) things: Arc<[Thing]>,
    pub(super) images: Vec<Handed>,
    pub(super) colors: Colors,
    /// Its pictures are drawn by their slots.
    pub(super) by_slots: bool,
}

/// An image as the toolkit has it.
#[derive(Clone)]
pub(super) struct Handed {
    pub(super) whole: ImageBrush,
    /// The same cut into the page's slots, once it lay over a page: whole ones as large as the surface
    /// do not fit beside the page's pieces in the one atlas the card has for all images.
    pub(super) slots: Option<Arc<[Piece]>>,
}

/// A slot as it is drawn: the number of its picture in the layer, its own in the picture, and its
/// rectangle in the recording.
type Slot = (usize, usize, Rect);

pub(super) struct LayerView {
    id: u32,
    content: Content,
    placed: Placed,
    named: Vec<(Named, WidgetPod<NamedPart>)>,
    /// The canvas's, in logical pixels.
    size: Size,
    /// Nothing of it is drawn outside this, in the canvas's pixels.
    cut: Option<Rect>,
    /// Where a dashed line of the recording was cut, the shift it was recorded at.
    dashes_cut: Option<Vec2>,
    /// The slots of the recording.
    laid: Vec<Slot>,
}

impl LayerView {
    pub(super) fn new(
        id: u32,
        content: Content,
        placed: Placed,
        cut: Option<Rect>,
        named: Vec<Named>,
    ) -> NewWidget<LayerView> {
        NewWidget::new(LayerView {
            id,
            content,
            placed,
            named: named.into_iter().map(NamedPart::with).collect(),
            size: Size::ZERO,
            cut,
            dashes_cut: None,
            laid: Vec::new(),
        })
        .with_transform(Affine::translate(placed.shift))
    }

    /// Another content is recorded; the same `Arc` is the same.
    pub(super) fn set(this: &mut WidgetMut<'_, Self>, content: Content) {
        let before = &this.widget.content;
        let same = Arc::ptr_eq(&before.things, &content.things)
            && (before.colors, before.by_slots) == (content.colors, content.by_slots);
        if !same {
            this.widget.content = content;
            this.ctx.request_paint_only();
        }
    }

    pub(super) fn cut_to(this: &mut WidgetMut<'_, Self>, cut: Option<Rect>) {
        if std::mem::replace(&mut this.widget.cut, cut) != cut {
            this.ctx.request_paint_only();
        }
    }

    /// The canvas stands elsewhere in the window, whose pixels a cut is taken to.
    pub(super) fn cut_anew(this: &mut WidgetMut<'_, Self>) {
        if this.widget.cut.is_some() {
            this.ctx.request_paint_only();
        }
    }

    /// The layer went with its page: recorded anew only where other slots are in sight now, or their sides
    /// stand otherwise between the pixels of the display. `canvas` is the canvas's corner in the window.
    pub(super) fn slots_anew(this: &mut WidgetMut<'_, Self>, canvas: Point, scale: f64) {
        let now = (this.widget).slots(canvas + this.widget.placed.shift, scale);
        let before = &this.widget.laid;
        let near = |a: Rect, b: Rect| {
            let off = [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1];
            off.iter().all(|off| off.abs() < STILL)
        };
        let same = before.len() == now.len()
            && (before.iter().zip(&now)).all(|(a, b)| (a.0, a.1) == (b.0, b.1) && near(a.2, b.2));
        if !same {
            this.ctx.request_paint_only();
        }
    }

    /// Only a map with another rest is recorded anew, and one that is cut, whose cut stands still; and
    /// one whose dashed lines were cut, once it has gone further than what was kept beside the canvas.
    pub(super) fn place(this: &mut WidgetMut<'_, Self>, placed: Placed) {
        let before = std::mem::replace(&mut this.widget.placed, placed);
        if before.rest != placed.rest {
            this.ctx.request_paint_only();
            if !this.widget.named.is_empty() {
                this.ctx.request_layout();
            }
        }
        if before.shift == placed.shift {
            return;
        }
        this.ctx.set_transform(Affine::translate(placed.shift));
        if this.widget.cut.is_some() {
            return this.ctx.request_paint_only();
        }
        let size = this.widget.size;
        if let Some(from) = this.widget.dashes_cut {
            let gone = placed.shift - from;
            if gone.x.abs() > size.width || gone.y.abs() > size.height {
                this.ctx.request_paint_only();
            }
        }
    }

    pub(super) fn name(this: &mut WidgetMut<'_, Self>, now: Vec<Named>) {
        let before = &this.widget.named;
        let same = before.len() == now.len()
            && (before.iter().zip(&now)).all(|((was, _), now)| was.id == now.id);
        if !same {
            for (_, pod) in std::mem::take(&mut this.widget.named) {
                this.ctx.remove_child(pod);
            }
            this.widget.named = now.into_iter().map(NamedPart::with).collect();
            this.ctx.children_changed();
            return;
        }
        let mut moved = false;
        for ((was, pod), now) in this.widget.named.iter_mut().zip(now) {
            if *was != now {
                moved |= was.rect != now.rect;
                let mut part = this.ctx.get_mut(pod);
                part.widget.named = now.clone();
                part.ctx.request_accessibility_update();
                *was = now;
            }
        }
        if moved {
            this.ctx.request_layout();
        }
    }

    /// The node of its named part with the focus.
    pub(super) fn active(&self) -> Option<WidgetId> {
        let mut named = self.named.iter();
        named
            .find(|(named, _)| named.focus)
            .map(|(_, pod)| pod.id())
    }

    /// What of the recording is in sight, with the canvas's own sides more round it.
    fn sight(&self) -> Rect {
        let Size { width, height } = self.size;
        let canvas = Rect::from_origin_size((-self.placed.shift).to_point(), self.size);
        canvas.inflate(width, height)
    }

    /// The line of `line` along `path`, which is in the recording's pixels.
    fn line(&mut self, painter: &mut Painter<'_>, path: &BezPath, line: Line) {
        let (wide, color) = (size(line.wide), self.content.colors.paint(line.paint));
        if !line.dashed {
            return painter.stroke(path, &Stroke::new(wide), color).draw();
        }
        let dashes = DASHES.map(|part| part * wide);
        let longest = self.size.width.max(self.size.height);
        let pieces = cut(path, self.sight(), longest, dashes.iter().sum());
        let whole = [(path.clone(), 0.0)];
        if pieces.is_some() {
            self.dashes_cut = Some(self.placed.shift);
        }
        for (piece, phase) in pieces.as_deref().unwrap_or(&whole) {
            let stroke = Stroke::new(wide)
                .with_join(Join::Miter)
                .with_caps(Cap::Butt)
                .with_dashes(*phase, dashes);
            painter.stroke(piece, &stroke, color).draw();
        }
    }

    fn rect(&mut self, painter: &mut Painter<'_>, thing: &Box4) {
        let corners = if thing.round {
            size(SizeName::Corners)
        } else {
            0.0
        };
        let (rect, turn) = turned(self.placed.rest, rect_of(thing.rect));
        let path = turn * RoundedRect::from_rect(rect, corners).to_path(FINE);
        if let Some(fill) = thing.fill {
            painter.fill(&path, self.content.colors.paint(fill)).draw();
        }
        if let Some(line) = thing.line {
            self.line(painter, &path, line);
        }
    }

    fn path(&mut self, painter: &mut Painter<'_>, thing: &Path) {
        let path = path_of(&thing.steps, self.placed.rest);
        if path.is_empty() {
            return;
        }
        if let Some(fill) = thing.fill {
            painter.fill(&path, self.content.colors.paint(fill)).draw();
        }
        if let Some(line) = thing.line {
            self.line(painter, &path, line);
        }
    }

    /// The picture of the number `nth` in the layer.
    fn picture(&self, painter: &mut Painter<'_>, thing: &Picture, nth: usize, image: &Handed) {
        let rect = rect_of(thing.rect);
        if rect.is_zero_area() {
            return;
        }
        let map = map_of(thing);
        let Some(slots) = self.slots_of(image) else {
            let fill = painter.fill(rect, &image.whole).brush_transform(Some(map));
            return fill.transform(self.placed.rest).draw();
        };
        for (_, index, rect) in self.laid.iter().filter(|(of, ..)| *of == nth) {
            if let Some(slot) = slots.get(*index) {
                let at = Affine::translate((f64::from(slot.at.0), f64::from(slot.at.1)));
                let map = self.placed.rest * map * at;
                let fill = painter.fill(*rect, &slot.image);
                fill.brush_transform(Some(map)).draw();
            }
        }
    }

    /// The slots `image` is drawn by; none where it is drawn whole: off a page, and turned aslant by the
    /// program, where two slots would let the page through between them.
    fn slots_of<'a>(&self, image: &'a Handed) -> Option<&'a [Piece]> {
        let [a, b, c, d, ..] = self.placed.rest.as_coeffs();
        let least = 1e-6 * a.abs().max(b.abs()).max(c.abs()).max(d.abs());
        let upright = b.abs().max(c.abs()) <= least || a.abs().max(d.abs()) <= least;
        (image.slots.as_deref()).filter(|_| self.content.by_slots && upright)
    }

    /// The slots in sight, in the canvas and in the cut, with the layer's corner at `corner` of the window.
    fn slots(&self, corner: Point, scale: f64) -> Vec<Slot> {
        let canvas = Rect::from_origin_size(Point::ORIGIN, self.size);
        let sight = self.cut.map_or(canvas, |cut| cut.intersect(canvas)) - self.placed.shift;
        // The cut goes to whole pixels of the display.
        let sight = sight.inflate(1.0 / scale, 1.0 / scale);
        let pictures = (self.content.things.iter()).filter_map(|thing| match thing {
            Thing::Picture(thing) => Some(thing),
            _ => None,
        });
        let mut all = Vec::new();
        for (nth, (thing, image)) in pictures.zip(&self.content.images).enumerate() {
            let map = self.placed.rest * map_of(thing);
            let sides = (thing.image.width(), thing.image.height());
            for (index, slot) in self.slots_of(image).unwrap_or_default().iter().enumerate() {
                let rect = piece_rect(map, slot.own, sides, corner, scale);
                if !rect.intersect(sight).is_zero_area() {
                    all.push((nth, index, rect));
                }
            }
        }
        all
    }

    /// Upright at every map.
    fn text(&self, ctx: &mut PaintCtx<'_>, painter: &mut Painter<'_>, thing: &Text) {
        let laid = lay(ctx.text_contexts(), thing.role, &thing.text);
        let (wide, high) = (f64::from(laid.width()), f64::from(laid.height()));
        let back = match thing.from {
            Corner::TopRight => Vec2::new(wide, 0.0),
            Corner::BottomLeft => Vec2::new(0.0, high),
            Corner::BottomRight => Vec2::new(wide, high),
            Corner::Middle => Vec2::new(wide / 2.0, high / 2.0),
            _ => Vec2::ZERO,
        };
        let at = self.placed.rest * point_of(thing.at) - back;
        let color = self.content.colors.paint(thing.paint);
        let to = Affine::translate(at.to_vec2());
        render_text(painter, to, &laid, &[color.into()], true);
    }

    /// The ground of a row, which fills its whole width, and the ring of the one with the focus inside
    /// its edge.
    fn ground(&self, painter: &mut Painter<'_>, thing: &Ground) {
        let (rect, turn) = turned(self.placed.rest, rect_of(thing.rect));
        if let Some(color) = row(thing.state) {
            painter.fill(turn * rect.to_path(FINE), color).draw();
        }
        if thing.focus {
            // The renderer refuses a rectangle the wrong way round with the whole frame.
            let middle = rect.inset(-RING / 2.0).abs();
            let ring = turn * RoundedRect::from_rect(middle, RING_CORNERS).to_path(FINE);
            painter.stroke(&ring, &Stroke::new(RING), FOCUS).draw();
        }
    }
}

/// What a slot's side may go by and still stand where it stood, in logical pixels.
const STILL: f64 = 1e-3;

/// From the pixels of a picture's image to the layer.
fn map_of(thing: &Picture) -> Affine {
    let (rect, image) = (rect_of(thing.rect), &thing.image);
    Affine::translate(rect.origin().to_vec2())
        * Affine::scale_non_uniform(
            rect.width() / f64::from(image.width()),
            rect.height() / f64::from(image.height()),
        )
}

/// How far a path may be from the corner it draws, in logical pixels.
const FINE: f64 = 0.1;

/// A dashed line by its own width, on and off: as the frames over a page are dashed.
const DASHES: [f64; 2] = [4.0, 3.0];

/// The sides in order, whichever way round they were given.
pub(super) fn rect_of([x0, y0, x1, y1]: [f64; 4]) -> Rect {
    Rect::new(x0, y0, x1, y1).abs()
}

fn point_of([x, y]: [f64; 2]) -> Point {
    Point::new(x, y)
}

/// `rect` with the lengths `rest` gives its two sides, and the turn that is left: in the turned frame a
/// corner keeps its radius.
fn turned(rest: Affine, rect: Rect) -> (Rect, Affine) {
    let [a, b, c, d, ..] = rest.as_coeffs();
    let sides = [a.hypot(b), c.hypot(d)].map(|side| if side > 0.0 { side } else { 1.0 });
    let [across, down] = sides;
    let turn = Affine::new([a / across, b / across, c / down, d / down, 0.0, 0.0]);
    let rect = Rect::new(
        rect.x0 * across,
        rect.y0 * down,
        rect.x1 * across,
        rect.y1 * down,
    );
    (rect, turn)
}

fn path_of(steps: &[Step], rest: Affine) -> BezPath {
    let at = |point: [f64; 2]| rest * point_of(point);
    let mut path = BezPath::with_capacity(steps.len());
    for step in steps {
        match *step {
            Step::Move(to) => path.move_to(at(to)),
            // A path that begins with no move is none: kurbo panics on it.
            _ if path.elements().is_empty() => return path,
            Step::Line(to) => path.line_to(at(to)),
            Step::Curve(one, two, to) => path.curve_to(at(one), at(two), at(to)),
            Step::Close => path.close_path(),
            _ => {}
        }
    }
    path
}

/// The pieces of a dashed `path` in `sight`, each with where in the dashes of `period` it begins; none
/// where all of it is in sight, and it is drawn as it is. Else the renderer would cut a line far longer
/// than the canvas into millions of dashes, on the processor.
///
/// Each line and curve is halved until a piece is out of sight or no longer than `longest`. The phase
/// goes along the whole of each subpath, so a dash stands where it would without the cut.
pub(super) fn cut(
    path: &BezPath,
    sight: Rect,
    longest: f64,
    period: f64,
) -> Option<Vec<(BezPath, f64)>> {
    if within(path.control_box(), sight) {
        return None;
    }
    let mut cut = Cut {
        sight,
        longest: longest.max(1.0),
        period,
        pieces: Vec::new(),
        run: 0.0,
        on: false,
    };
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    for element in path.elements() {
        let (piece, to) = match *element {
            PathEl::MoveTo(to) => {
                (cut.run, cut.on) = (0.0, false);
                (start, last) = (to, to);
                continue;
            }
            PathEl::LineTo(to) => (PathSeg::Line(Straight::new(last, to)), to),
            PathEl::QuadTo(one, to) => {
                let curve = masonry::kurbo::QuadBez::new(last, one, to).raise();
                (PathSeg::Cubic(curve), to)
            }
            PathEl::CurveTo(one, two, to) => {
                (PathSeg::Cubic(CubicBez::new(last, one, two, to)), to)
            }
            PathEl::ClosePath => (PathSeg::Line(Straight::new(last, start)), start),
        };
        cut.take(piece);
        last = to;
    }
    Some(cut.pieces)
}

struct Cut {
    sight: Rect,
    longest: f64,
    period: f64,
    pieces: Vec<(BezPath, f64)>,
    /// The length of the subpath so far, within one period.
    run: f64,
    /// The last piece goes on: nothing was left out after it.
    on: bool,
}

impl Cut {
    fn take(&mut self, piece: PathSeg) {
        let hull = match piece {
            PathSeg::Line(line) => Rect::from_points(line.p0, line.p1),
            PathSeg::Quad(quad) => Rect::from_points(quad.p0, quad.p2).union_pt(quad.p1),
            PathSeg::Cubic(cubic) => (Rect::from_points(cubic.p0, cubic.p3))
                .union_pt(cubic.p1)
                .union_pt(cubic.p2),
        };
        let length = piece.arclen(FINE * FINE);
        let seen = hull.x0 <= self.sight.x1
            && hull.x1 >= self.sight.x0
            && hull.y0 <= self.sight.y1
            && hull.y1 >= self.sight.y0;
        if seen && length > self.longest {
            self.take(piece.subsegment(0.0..0.5));
            return self.take(piece.subsegment(0.5..1.0));
        }
        if seen {
            if !self.on {
                let mut path = BezPath::new();
                path.move_to(piece.start());
                self.pieces.push((path, self.run));
            }
            if let Some((path, _)) = self.pieces.last_mut() {
                path.push(piece.as_path_el());
            }
        }
        self.on = seen;
        self.run = (self.run + length).rem_euclid(self.period);
    }
}

fn within(inner: Rect, outer: Rect) -> bool {
    inner.x0 >= outer.x0 && inner.x1 <= outer.x1 && inner.y0 >= outer.y0 && inner.y1 <= outer.y1
}

impl Widget for LayerView {
    type Action = NoAction;

    // The canvas has the pointer.
    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn propagates_pointer_interaction(&self) -> bool {
        false
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for (_, pod) in &mut self.named {
            ctx.register_child(pod);
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        0.0.px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        self.size = size;
        for (named, pod) in &mut self.named {
            let at = (self.placed.rest).transform_rect_bbox(rect_of(named.rect));
            ctx.run_layout(pod, at.size());
            ctx.place_child(pod, at.origin());
        }
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        #[cfg(test)]
        super::COUNTED.with_borrow_mut(|counted| {
            *counted.recorded.entry(self.id).or_default() += 1;
        });
        self.dashes_cut = None;
        if let Some(cut) = self.cut {
            // To whole pixels of the display, in the grid the page's picture stands in.
            let (corner, scale) = (ctx.to_window(Point::ORIGIN).to_vec2(), ctx.scale_factor());
            let in_window = cut + (corner - self.placed.shift);
            let whole = in_window.scale_from_origin(scale).round();
            painter.push_fill_clip(whole.scale_from_origin(1.0 / scale) - corner);
        }
        self.laid = self.slots(ctx.to_window(Point::ORIGIN), ctx.scale_factor());
        let Content { things, images, .. } = self.content.clone();
        let mut images = images.iter().enumerate();
        for thing in &*things {
            match thing {
                Thing::Rect(thing) => self.rect(painter, thing),
                Thing::Path(thing) => self.path(painter, thing),
                Thing::Picture(thing) => {
                    if let Some((nth, image)) = images.next() {
                        self.picture(painter, thing, nth, image);
                    }
                }
                Thing::Text(thing) => self.text(ctx, painter, thing),
                Thing::Ground(thing) => self.ground(painter, thing),
                _ => {}
            }
        }
        if self.cut.is_some() {
            painter.pop_clip();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        self.named.iter().map(|(_, pod)| pod.id()).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("LayerView", id = id.trace(), layer = self.id)
    }
}

/// A screen reader acts on the named part of this id.
#[derive(Debug)]
pub(super) struct NamedPress(pub(super) u32);

/// A named part: a widget that paints nothing, for a screen reader acts on widgets alone.
struct NamedPart {
    named: Named,
}

impl NamedPart {
    fn with(named: Named) -> (Named, WidgetPod<NamedPart>) {
        let part = NamedPart {
            named: named.clone(),
        };
        (named, NewWidget::new(part).to_pod())
    }
}

impl Widget for NamedPart {
    type Action = NamedPress;

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == Action::Click && self.named.state != State::Off {
            ctx.submit_action::<NamedPress>(NamedPress(self.named.id));
            ctx.set_handled();
        }
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        0.0.px()
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        match self.named.role {
            NamedRole::Row => Role::ListItem,
            NamedRole::Image => Role::Image,
            _ => Role::Button,
        }
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.named.name.clone());
        match self.named.state {
            State::Off => node.set_disabled(),
            state => {
                node.add_action(Action::Click);
                if state == State::Chosen {
                    node.set_selected(true);
                }
            }
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("NamedPart", id = id.trace())
    }
}
