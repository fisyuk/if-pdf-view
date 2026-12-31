//! The navigator: the page in small with a frame around
//! what the window shows, and the slider of the zoom under it. Both submit a [`NavigatorAct`],
//! which the shell turns into a command on the view as it is then; both are set in place, so a
//! drag outlives every change it makes, and neither takes the keyboard's focus.

use std::sync::Arc;

use ifpdf_view_commands::{Navigator, NavigatorAct, wheel_pixels};
use ifpdf_view_drawing::{ViewImage, overview};
use masonry::accesskit::{Action, Node, Role};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, CursorIcon, EventCtx, LayoutCtx, MeasureCtx, PaintCtx,
    PointerButton, PointerEvent, PropertiesMut, PropertiesRef, QueryCtx, RegisterCtx, ScrollDelta,
    TextEvent, Update, UpdateCtx, Widget, WidgetId, WidgetMut,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Circle, Join, Line, Point, Rect, Size, Stroke, Vec2};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use crate::surface::{
    BACKGROUND, MEASURE, Piece, SELECTION_TINT, crisp_rect, paint_cut_lines, piece_rect, pieces,
    places_on, seam_lines,
};
use crate::widgets::icon::INK;
use crate::widgets::ring;
use crate::widgets::tip::{self, Side, TipBox};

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
pub(crate) struct NavigatorView {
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
    pub(crate) fn new(drawn: Navigator, name: String) -> NavigatorView {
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
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, now: Navigator) {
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
        painter.fill(ctx.content_box(), BACKGROUND).draw();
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
            painter.stroke(rect, &stroke(UNDER), Color::WHITE).draw();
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
                .stroke(line, &stroke(3.0 * width), Color::WHITE)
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

/// The slider's height, its knob's diameter, the lines right and left of the knob.
const ROW: f64 = 24.0;
const KNOB: f64 = 13.0;
const RAIL: Color = Color::from_rgb8(0x6b, 0x6b, 0x6b);

/// The zoom's slider: its knob at `at`, 0 to 1. The toolkit's own asks for the focus at a press;
/// the keys stay with the document, so this one never does.
pub(crate) struct ZoomSlider {
    at: f64,
    name: String,
    /// The zoom as a text, for a screen reader.
    percent: String,
    /// Whether Tab comes to it and its own keys move it.
    keys: bool,
    /// How far a key or a screen reader moves the knob.
    step: f64,
    /// Its tooltip, if it has one.
    tip: Option<String>,
}

/// How far a key or a screen reader moves the knob, unless the slider has its own.
const STEP: f64 = 0.05;

impl ZoomSlider {
    pub(crate) fn new(at: f64, name: String, percent: String) -> ZoomSlider {
        ZoomSlider {
            at,
            name,
            percent,
            keys: false,
            step: STEP,
            tip: None,
        }
    }

    /// Its keys move the knob by `step` of the rail.
    pub(crate) fn step(self, step: f64) -> ZoomSlider {
        ZoomSlider { step, ..self }
    }

    /// The slider with a tooltip, which [`ZoomSlider::named`] gives: the toolkit asks once,
    /// when a widget is added, whether it has one.
    pub(crate) fn with_tip(self) -> ZoomSlider {
        let tip = Some(String::new());
        ZoomSlider { tip, ..self }
    }

    pub(crate) fn with_keys(self) -> ZoomSlider {
        ZoomSlider { keys: true, ..self }
    }

    fn slide(&self, ctx: &mut EventCtx<'_>, at: f64) {
        ctx.submit_action::<NavigatorAct>(NavigatorAct::Slide(at.clamp(0.0, 1.0)));
        ctx.set_handled();
    }

    /// [`ZoomSlider::set`], its name and its tooltip too.
    /// A tooltip that no longer tells the value goes.
    pub(crate) fn named(this: &mut WidgetMut<'_, Self>, at: f64, [name, shown, tip]: [&str; 3]) {
        if this.widget.tip.as_deref().is_some_and(|old| old != tip) {
            this.widget.tip = Some(tip.to_string());
            if let Some(shown) = this.ctx.get_attached_subwindow::<TipBox>() {
                this.ctx.remove_subwindow(shown);
            }
        }
        if this.widget.name != name {
            this.widget.name = name.to_string();
            this.ctx.request_accessibility_update();
        }
        ZoomSlider::set(this, at, shown.to_string());
    }

    /// Moves the knob; a drag goes on.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, at: f64, percent: String) {
        if this.widget.at != at || this.widget.percent != percent {
            this.widget.at = at;
            this.widget.percent = percent;
            this.ctx.request_render();
            this.ctx.request_accessibility_update();
        }
    }
}

impl Widget for ZoomSlider {
    type Action = NavigatorAct;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let state = match event {
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                ctx.capture_pointer();
                &e.state
            }
            PointerEvent::Move(e) if ctx.is_active() => &e.current,
            _ => return,
        };
        let room = ctx.content_box().width() - KNOB;
        if room > 0.0 {
            let at = (ctx.local_position(state.position).x - KNOB / 2.0) / room;
            ctx.submit_action::<NavigatorAct>(NavigatorAct::Slide(at.clamp(0.0, 1.0)));
        }
        ctx.set_handled();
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
        if !self.keys || !key.state.is_down() {
            return;
        }
        let Key::Named(named) = &key.key else { return };
        let to = match named {
            NamedKey::ArrowRight | NamedKey::ArrowUp => self.at + self.step,
            NamedKey::ArrowLeft | NamedKey::ArrowDown => self.at - self.step,
            NamedKey::Home => 0.0,
            NamedKey::End => 1.0,
            _ => return,
        };
        self.slide(ctx, to);
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        match event.action {
            Action::Increment if self.keys => self.slide(ctx, self.at + self.step),
            Action::Decrement if self.keys => self.slide(ctx, self.at - self.step),
            _ => {}
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, event: &Update) {
        match (event, &self.tip) {
            (Update::FocusChanged(_), _) => ctx.request_render(),
            // Not in a drag held still: the value stands beside the slider.
            (Update::TooltipRequested(_), Some(tip)) if !ctx.is_active() && !ctx.is_stashed() => {
                tip::show_beside(ctx, tip, Side::Under, ctx.content_box());
            }
            _ => {}
        }
    }

    fn accepts_tooltips(&self) -> bool {
        self.tip.is_some()
    }

    fn accepts_focus(&self) -> bool {
        self.keys
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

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
            (Axis::Horizontal, _) => (2.0 * KNOB).px(),
            (Axis::Vertical, _) => ROW.px(),
        }
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let size = ctx.content_box().size();
        let (left, right) = (KNOB / 2.0, (size.width - KNOB / 2.0).max(KNOB / 2.0));
        let (x, y) = (left + (right - left) * self.at, size.height / 2.0);
        let rail = Line::new((left, y + 0.5), (right, y + 0.5));
        painter.stroke(rail, &Stroke::new(1.0), RAIL).draw();
        let gone = Line::new((left, y), (x, y));
        painter.stroke(gone, &Stroke::new(2.0), INK).draw();
        let knob = Circle::new((x, y), KNOB / 2.0);
        painter.fill(knob, INK).draw();
        if ctx.is_focus_target() {
            ring::draw(painter, size.to_rect());
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Slider
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(1.0);
        node.set_numeric_value(self.at);
        node.set_value(self.percent.clone());
        if self.keys {
            node.add_action(Action::Increment);
            node.add_action(Action::Decrement);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("ZoomSlider", id = id.trace())
    }
}
