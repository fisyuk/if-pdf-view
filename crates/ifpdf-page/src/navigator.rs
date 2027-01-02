//! The navigator: the page in small with a frame around
//! what the window shows, over the slider of the zoom. It submits a [`NavigatorAct`], which the
//! program above turns into a command on the view as it is then; it is set in place, so a drag
//! outlives every change it makes, and it never takes the keyboard's focus.

use std::sync::Arc;

use ifpdf_ui::look::color;
use ifpdf_view_commands::{Navigator, NavigatorAct, wheel_pixels};
use ifpdf_view_drawing::{ViewImage, overview};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, CursorIcon, EventCtx, LayoutCtx, MeasureCtx, PaintCtx, PointerButton,
    PointerEvent, PropertiesMut, PropertiesRef, QueryCtx, RegisterCtx, ScrollDelta, Update,
    UpdateCtx, Widget, WidgetId, WidgetMut,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Join, Point, Rect, Size, Stroke, Vec2};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use crate::surface::{
    MEASURE, Piece, SELECTION_TINT, corners_by, crisp_rect, paint_cut_lines, paint_off_page,
    piece_rect, pieces, places_on, seam_lines,
};

/// The gray box's height over its width, and the least room between the page and its edge.
const RATIO: f64 = 138.0 / 260.0;
const MARGIN: f64 = 6.0;
/// The box's width where it is asked for the least.
const WIDTH: f64 = 120.0;
/// The frame's line and the white one under it.
const FRAME: f64 = 2.0;
const UNDER: f64 = 4.0;
/// The frame's least side, and the side of the square about its middle that takes it.
const LEAST: f64 = 8.0;
const TAKES: f64 = 16.0;
/// A press let go within this of its place is a click; the wheel is taken once the pointer has
/// moved farther.
const STILL: f64 = 3.0;

/// A press in the picture, the pointer in the widget's pixels.
enum Press {
    /// Of the frame, its middle `grip` from the pointer, shown points.
    Frame {
        from: Point,
        grip: Vec2,
        moved: bool,
    },
    /// Of the page outside it: a rectangle to the pointer, once it has moved.
    Page { from: Point, to: Point, moved: bool },
}

/// The picture cut for the renderer: what it was made of, its longer side in device pixels, its
/// own sides, its pieces.
struct Cut {
    source: Arc<ViewImage>,
    most: u32,
    raster: (u32, u32),
    pieces: Vec<Piece>,
}

/// The page in small with the frame.
pub struct NavigatorView {
    drawn: Navigator,
    name: String,
    cut: Option<Cut>,
    press: Option<Press>,
    /// The pointer's last place in the widget.
    last: Point,
    /// Where the pointer was first seen over the widget, window pixels: a wheel turned before it
    /// moves from there is the panel's, which may have brought the widget under it.
    came: Option<Point>,
    moved_in: bool,
}

/// The page's place in the widget and its scale, pixels per shown point.
#[derive(Clone, Copy)]
struct Place {
    rect: Rect,
    scale: [f64; 2],
    sides: [f64; 2],
}

impl Place {
    /// The page of `sides` in a box of `size`, as large as fits, centered, its edges on whole
    /// device pixels; `origin` the box's place in the window, `display` device pixels a pixel.
    fn of(sides: [f64; 2], size: Size, origin: Point, display: f64) -> Option<Place> {
        let [width, height] = sides;
        let room = Size::new(size.width - 2.0 * MARGIN, size.height - 2.0 * MARGIN);
        let scale = (room.width / width).min(room.height / height);
        if !(scale.is_finite() && scale > 0.0) {
            return None;
        }
        let side = |side: f64| (side * scale * display).round().max(1.0) / display;
        let drawn = Size::new(side(width), side(height));
        let start = |room: f64, side: f64, origin: f64| {
            ((origin + (room - side) / 2.0) * display).round() / display - origin
        };
        let at = Point::new(
            start(size.width, drawn.width, origin.x),
            start(size.height, drawn.height, origin.y),
        );
        Some(Place {
            rect: Rect::from_origin_size(at, drawn),
            scale: [drawn.width / width, drawn.height / height],
            sides,
        })
    }

    /// The widget's pixel of a shown point.
    fn pixel(&self, [x, y]: [f64; 2]) -> Point {
        let [sx, sy] = self.scale;
        Point::new(self.rect.x0 + x * sx, self.rect.y0 + y * sy)
    }

    /// The shown point of the widget's pixel, off the page too.
    fn point(&self, at: Point) -> [f64; 2] {
        let [sx, sy] = self.scale;
        [(at.x - self.rect.x0) / sx, (at.y - self.rect.y0) / sy]
    }

    /// The frame as drawn: at least [`LEAST`] a side about its middle. `None` while the whole
    /// page is in the window: it has nowhere to go.
    fn frame(&self, [x0, y0, x1, y1]: [f64; 4]) -> (Rect, bool) {
        let (a, b) = (self.pixel([x0, y0]), self.pixel([x1, y1]));
        let grow = |side: f64| ((LEAST - side) / 2.0).max(0.0);
        let rect = Rect::from_points(a, b);
        let rect = rect.inflate(grow(rect.width()), grow(rect.height()));
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6 * b.max(1.0);
        let whole = x0 <= 0.0 && y0 <= 0.0 && near(x1, self.sides[0]) && near(y1, self.sides[1]);
        (rect, whole)
    }
}

impl NavigatorView {
    pub fn new(drawn: Navigator, name: String) -> NavigatorView {
        NavigatorView {
            drawn,
            name,
            cut: None,
            press: None,
            last: Point::ZERO,
            came: None,
            moved_in: false,
        }
    }

    /// Sets what is drawn; a press goes on.
    pub fn set(this: &mut WidgetMut<'_, Self>, now: Navigator) {
        if this.widget.drawn != now {
            this.widget.drawn = now;
            this.ctx.request_render();
        }
    }

    /// The page's place, with the frame and whether it takes a press at `at`.
    fn takes(&self, place: &Place, at: Point) -> Option<Vec2> {
        let frame = self.drawn.frame?;
        let (rect, whole) = place.frame(frame);
        let near = Rect::from_center_size(rect.center(), (TAKES, TAKES));
        if whole || !(rect.contains(at) || near.contains(at)) {
            return None;
        }
        let [x, y] = place.point(at);
        let middle = Point::new((frame[0] + frame[2]) / 2.0, (frame[1] + frame[3]) / 2.0);
        Some(Point::new(x, y) - middle)
    }

    /// The picture reduced to the page's drawn pixels and cut, made again only when the picture
    /// or those pixels change: never at a pan.
    fn cut(&mut self, place: &Place, display: f64) -> Option<&Cut> {
        let source = self.drawn.picture.as_ref()?;
        let longer = place.rect.width().max(place.rect.height());
        let most = (longer * display).round() as u32;
        let is = |cut: &Cut| Arc::ptr_eq(&cut.source, source) && cut.most == most;
        if !self.cut.as_ref().is_some_and(is) {
            let small = overview(source, most);
            self.cut = Some(Cut {
                source: Arc::clone(source),
                most,
                raster: small.raster,
                pieces: pieces(&small),
            });
        }
        self.cut.as_ref()
    }
}

/// The page's place in a widget of `size` whose context is `ctx`.
macro_rules! place {
    ($widget:expr, $ctx:expr) => {{
        let (size, origin) = ($ctx.content_box().size(), $ctx.to_window(Point::ZERO));
        let sides = $widget.drawn.sides;
        sides.and_then(|sides| Place::of(sides, size, origin, $ctx.scale_factor()))
    }};
}

impl Widget for NavigatorView {
    type Action = NavigatorAct;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let state = match event {
            PointerEvent::Down(e) | PointerEvent::Up(e) => &e.state,
            PointerEvent::Move(e) => &e.current,
            PointerEvent::Scroll(e) => &e.state,
            PointerEvent::Cancel(_) => {
                self.press = None;
                ctx.request_render();
                return;
            }
            _ => return,
        };
        let scale = ctx.scale_factor();
        let window = Point::new(state.position.x / scale, state.position.y / scale);
        let came = *self.came.get_or_insert(window);
        self.moved_in |= came.distance(window) > STILL;
        let at = ctx.local_position(state.position);
        self.last = at;
        let Some(place) = place!(self, ctx) else {
            return;
        };
        match event {
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                ctx.capture_pointer();
                let moved = false;
                self.press = Some(match self.takes(&place, at) {
                    Some(grip) => Press::Frame {
                        from: at,
                        grip,
                        moved,
                    },
                    None => Press::Page {
                        from: at,
                        to: at,
                        moved,
                    },
                });
                ctx.set_handled();
            }
            PointerEvent::Move(_) => {
                match &mut self.press {
                    Some(Press::Frame { from, grip, moved }) => {
                        *moved |= from.distance(at) > STILL;
                        if *moved {
                            // From the grip, not step by step: past the page's edge and back the
                            // frame is under the pointer again.
                            let [x, y] = place.point(at);
                            let to = NavigatorAct::Center([x - grip.x, y - grip.y]);
                            ctx.submit_action::<NavigatorAct>(to);
                        }
                    }
                    Some(Press::Page { from, to, moved }) => {
                        *moved |= from.distance(at) > STILL;
                        *to = at;
                        ctx.request_render();
                    }
                    None => {}
                }
                ctx.request_cursor_icon_change();
            }
            PointerEvent::Up(e) if e.button == Some(PointerButton::Primary) => {
                let act = match self.press.take() {
                    Some(Press::Page {
                        from, moved: true, ..
                    }) => {
                        let rect = Rect::from_points(from, at);
                        let a = place.point(rect.origin());
                        let b = place.point(Point::new(rect.x1, rect.y1));
                        Some(NavigatorAct::Rect([a[0], a[1], b[0], b[1]]))
                    }
                    Some(Press::Frame { moved: true, .. }) | None => None,
                    Some(_) => Some(NavigatorAct::Center(place.point(at))),
                };
                if let Some(act) = act {
                    ctx.submit_action::<NavigatorAct>(act);
                }
                ctx.request_cursor_icon_change();
                ctx.request_render();
                ctx.set_handled();
            }
            PointerEvent::Scroll(e) if self.moved_in => {
                let size = ctx.content_box().size();
                let by = match e.delta {
                    ScrollDelta::LineDelta(x, y) => {
                        wheel_pixels(f64::from(y) - f64::from(x), cfg!(target_os = "macos"))
                    }
                    ScrollDelta::PixelDelta(p) => (p.y - p.x) / scale,
                    ScrollDelta::PageDelta(x, y) => {
                        f64::from(y) * size.height - f64::from(x) * size.width
                    }
                };
                ctx.submit_action::<NavigatorAct>(NavigatorAct::Wheel(by));
                ctx.set_handled();
            }
            _ => {}
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::HoveredChanged(_) => {
                self.came = None;
                self.moved_in = false;
            }
            Update::ActiveChanged(false) => {
                self.press = None;
                ctx.request_render();
            }
            _ => {}
        }
    }

    fn get_cursor(&self, ctx: &QueryCtx<'_>, _pos: Point) -> CursorIcon {
        let over = place!(self, ctx).is_some_and(|place| self.takes(&place, self.last).is_some());
        match self.press {
            Some(Press::Frame { .. }) => CursorIcon::Grabbing,
            None if over => CursorIcon::Grab,
            _ => CursorIcon::Crosshair,
        }
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => WIDTH.px(),
            (Axis::Vertical, _) => {
                let width = cross_length.map_or(WIDTH, |width| width.get());
                (width * RATIO).round().px()
            }
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.set_clip_path(size.to_rect());
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        painter.fill(ctx.content_box(), color::page::GROUND).draw();
        let display = ctx.scale_factor();
        let origin = ctx.to_window(Point::ZERO);
        let Some(place) = place!(self, ctx) else {
            return;
        };
        let [r, g, b] = self.drawn.paper;
        painter.fill(place.rect, Color::from_rgb8(r, g, b)).draw();
        let orientation = self.drawn.orientation;
        if let Some(cut) = self.cut(&place, display) {
            let raster = [f64::from(cut.raster.0), f64::from(cut.raster.1)];
            let [width, height] = orientation.sides(raster);
            let map = Affine::translate(place.rect.origin().to_vec2())
                * Affine::scale_non_uniform(
                    place.rect.width() / width,
                    place.rect.height() / height,
                )
                * Affine::new(orientation.affine(raster));
            for piece in &cut.pieces {
                let rect = piece_rect(map, piece.own, cut.raster, origin, display);
                let at = Vec2::new(f64::from(piece.at.0), f64::from(piece.at.1));
                painter
                    .fill(rect, &piece.image)
                    .brush_transform(Some(map * Affine::translate(at)))
                    .draw();
            }
        }
        // Of a page at an angle what of its box is no page, as in the window.
        if let Some(askew) = self.drawn.askew {
            let shown = orientation.affine(askew.tilt.size(askew.sides));
            let map = Affine::translate(place.rect.origin().to_vec2())
                * Affine::scale_non_uniform(place.scale[0], place.scale[1])
                * Affine::new(shown)
                * Affine::new(askew.tilt.affine(askew.sides));
            let [width, height] = askew.sides;
            paint_off_page(painter, &corners_by(map, width, height), ctx.content_box());
        }
        if let Some([r, g, b]) = self.drawn.seams {
            let color = Color::from_rgb8(r, g, b);
            if let (Some((cut, to)), Some([width, height])) =
                (&self.drawn.seam_cut, self.drawn.sides)
            {
                // Along the staggered cut's outline, the stage's points onto its place.
                let map = Affine::translate(place.rect.origin().to_vec2())
                    * Affine::scale_non_uniform(
                        place.rect.width() / width,
                        place.rect.height() / height,
                    )
                    * Affine::new(*to);
                paint_cut_lines(painter, cut, map, (origin.to_vec2(), display), color);
            } else if let (Some((places, to)), Some([width, height])) =
                (&self.drawn.seam_places, self.drawn.sides)
            {
                // At the lattice's places, the stage's points onto its place.
                let map = Affine::translate(place.rect.origin().to_vec2())
                    * Affine::scale_non_uniform(
                        place.rect.width() / width,
                        place.rect.height() / height,
                    )
                    * Affine::new(*to);
                let places = places_on(map, places);
                for line in seam_lines(place.rect, &places, (origin.to_vec2(), display)) {
                    painter.fill(line, color).draw();
                }
            }
        }
        if let Some(frame) = self.drawn.frame {
            let (rect, _) = place.frame(frame);
            let stroke = |width: f64| Stroke::new(width).with_join(Join::Miter);
            painter
                .stroke(rect, &stroke(UNDER), color::page::LIGHT)
                .draw();
            painter.stroke(rect, &stroke(FRAME), MEASURE).draw();
        }
        if let Some(Press::Page {
            from,
            to,
            moved: true,
        }) = self.press
        {
            // As the Magnifier's, cut to the page.
            let rect = Rect::from_points(from, to).intersect(place.rect);
            let (line, width) = crisp_rect(rect, display);
            let fill = line.inflate(width / 2.0, width / 2.0);
            painter
                .fill(fill, MEASURE.with_alpha(SELECTION_TINT))
                .draw();
            let stroke = |width: f64| Stroke::new(width).with_join(Join::Miter);
            painter
                .stroke(line, &stroke(3.0 * width), color::page::LIGHT)
                .draw();
            painter.stroke(line, &stroke(width), MEASURE).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Image
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("NavigatorView", id = id.trace())
    }
}
