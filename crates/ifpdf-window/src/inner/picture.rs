//! A picture an extension draws: its latest image, set in place
//! as the navigator is, in a place its `ratio` high. A drag, a click, a double click, the wheel and a
//! pinch are each a [`PictureDo`] the shell gives to the session with the image it was done on
//! ([`Done`]); so is its size in display pixels, at each layout that changes it. It never takes the
//! keyboard's focus.

use std::sync::Arc;

use ifpdf_program::input::{Button, wheel_pixels};
use ifpdf_program::picture::{PanelPicture, PictureDo, PictureSize};
use ifpdf_ui::look::color::page::GROUND;
use ifpdf_view_extension::Image;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, ComposeCtx, EventCtx, LayoutCtx, MeasureCtx, PaintCtx, PointerButton,
    PointerEvent, PointerGesture, PropertiesMut, PropertiesRef, RegisterCtx, ScrollDelta, Widget,
    WidgetId, WidgetMut,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Point, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::{Blob, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use tracing::{Span, trace_span};

/// The width where it is asked for the least.
const WIDTH: f64 = 280.0;
/// A press let go within this many logical pixels of its place is a click.
const SLOP: f64 = 3.0;

/// A press in the picture: where it was, the last place, its button, whether Shift was
/// down, whether it moved past the slop, and the image shown then.
struct Press {
    at: Point,
    last: Point,
    button: Button,
    shift: bool,
    moved: bool,
    image: Option<Arc<Image>>,
}

/// An act and the image the person saw as it began (the `image` of the act given to the session).
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub act: PictureDo,
    pub image: Option<Arc<Image>>,
}

/// An extension's picture.
pub struct PictureView {
    image: Option<Arc<Image>>,
    /// The image's own, made once for each: its pixels go to the card once.
    brush: Option<ImageBrush>,
    ratio: f64,
    name: String,
    press: Option<Press>,
    /// In a row of a list: this high, its width by its ratio, and nothing of it acts.
    still: Option<f64>,
    /// The size last given: display pixels and the scale.
    given: Option<([u32; 2], f64)>,
    /// The brushes made, each of new pixels for the card: the bench's count.
    #[cfg(feature = "testing")]
    pub made: usize,
}

/// The image for the painter, its bytes shared.
fn brush_of(image: &Image) -> ImageBrush {
    ImageBrush::new(ImageData {
        data: Blob::new(image.bytes()),
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::Alpha,
        width: image.width(),
        height: image.height(),
    })
}

impl PictureView {
    pub fn new(shown: &PanelPicture, name: String) -> PictureView {
        PictureView {
            brush: shown.image.as_deref().map(brush_of),
            image: shown.image.clone(),
            ratio: shown.ratio,
            name,
            press: None,
            still: None,
            given: None,
            #[cfg(feature = "testing")]
            made: usize::from(shown.image.is_some()),
        }
    }

    /// In a row, `high`: its presses are the row's, and nobody is told its size.
    pub fn still(self, high: f64) -> PictureView {
        PictureView {
            still: Some(high),
            ..self
        }
    }

    /// An act on the image shown now.
    fn now(&self, act: PictureDo) -> Done {
        let image = self.image.clone();
        Done { act, image }
    }

    /// Another picture takes its place: it is told its size as one built for it would be, and the
    /// press in the one before is over.
    pub fn renew(this: &mut WidgetMut<'_, Self>) {
        this.widget.press = None;
        this.widget.given = None;
        this.ctx.request_compose();
    }

    /// Its window shows another document, which has `has` for this place, or no size yet: from
    /// here that is the size given, so only another one is told, at the next [`tell`](Self::tell)
    /// or layout. The press goes on.
    pub fn turned_to(this: &mut WidgetMut<'_, Self>, has: Option<PictureSize>) {
        this.widget.given = has.map(|has| (has.size, has.scale));
    }

    /// Tells its size once placed, where that is not the one last given.
    pub fn tell(this: &mut WidgetMut<'_, Self>) {
        this.ctx.request_compose();
    }

    /// What it shows now; a drag goes on. The same image again changes nothing.
    pub fn set(this: &mut WidgetMut<'_, Self>, now: &PanelPicture, name: String) {
        if this.widget.image != now.image {
            this.widget.brush = now.image.as_deref().map(brush_of);
            this.widget.image.clone_from(&now.image);
            this.ctx.request_render();
            #[cfg(feature = "testing")]
            {
                this.widget.made += usize::from(now.image.is_some());
            }
        }
        if this.widget.ratio != now.ratio {
            this.widget.ratio = now.ratio;
            this.ctx.request_layout();
        }
        if this.widget.name != name {
            this.widget.name = name;
            this.ctx.request_accessibility_update();
        }
    }
}

impl Widget for PictureView {
    type Action = Done;

    fn accepts_pointer_interaction(&self) -> bool {
        self.still.is_none()
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let scale = ctx.scale_factor();
        let size = ctx.content_box().size();
        match event {
            PointerEvent::Down(e)
                if matches!(
                    e.button,
                    Some(PointerButton::Primary | PointerButton::Auxiliary)
                ) =>
            {
                let at = ctx.local_position(e.state.position);
                if e.state.count >= 2 {
                    self.press = None;
                    let act = PictureDo::Double {
                        at: [at.x * scale, at.y * scale],
                    };
                    ctx.submit_action::<Done>(self.now(act));
                } else {
                    ctx.capture_pointer();
                    self.press = Some(Press {
                        at,
                        last: at,
                        button: match e.button {
                            Some(PointerButton::Auxiliary) => Button::Middle,
                            _ => Button::Primary,
                        },
                        shift: e.state.modifiers.shift(),
                        moved: false,
                        image: self.image.clone(),
                    });
                }
                ctx.set_handled();
            }
            PointerEvent::Move(e) if ctx.is_active() => {
                let at = ctx.local_position(e.current.position);
                if let Some(press) = &mut self.press {
                    let begun = press.moved;
                    press.moved |= (at - press.at).hypot() > SLOP;
                    if press.moved {
                        let step = [at.x - press.last.x, at.y - press.last.y];
                        press.last = at;
                        let act = PictureDo::Drag {
                            step,
                            from: (!begun).then_some([press.at.x * scale, press.at.y * scale]),
                            button: press.button,
                            shift: press.shift,
                        };
                        let image = press.image.clone();
                        ctx.submit_action::<Done>(Done { act, image });
                    }
                }
                ctx.set_handled();
            }
            PointerEvent::Up(e) => {
                if let Some(press) = self.press.take()
                    && !press.moved
                {
                    let at = ctx.local_position(e.state.position);
                    let act = PictureDo::Click {
                        at: [at.x * scale, at.y * scale],
                        button: press.button,
                        shift: press.shift,
                    };
                    let image = press.image;
                    ctx.submit_action::<Done>(Done { act, image });
                }
                ctx.set_handled();
            }
            PointerEvent::Cancel(_) => self.press = None,
            PointerEvent::Scroll(e) => {
                let dy = match e.delta {
                    ScrollDelta::LineDelta(_, y) => {
                        wheel_pixels(f64::from(y), cfg!(target_os = "macos"))
                    }
                    ScrollDelta::PixelDelta(p) => p.y / scale,
                    ScrollDelta::PageDelta(_, y) => f64::from(y) * size.height,
                };
                let at = ctx.local_position(e.state.position);
                let at = [at.x / size.width.max(1.0), at.y / size.height.max(1.0)];
                ctx.submit_action::<Done>(self.now(PictureDo::Wheel { by: dy, at }));
                ctx.set_handled();
            }
            PointerEvent::Gesture(e) => {
                if let PointerGesture::Pinch(delta) = e.gesture {
                    let at = ctx.local_position(e.state.position);
                    let at = [at.x / size.width.max(1.0), at.y / size.height.max(1.0)];
                    let by = f64::from(delta);
                    ctx.submit_action::<Done>(self.now(PictureDo::Pinch { by, at }));
                    ctx.set_handled();
                }
            }
            _ => {}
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
        if let Some(high) = self.still {
            let wide = (high / self.ratio).round();
            return match (axis, len_req) {
                (Axis::Vertical, _) => high.px(),
                (Axis::Horizontal, LenReq::MinContent) => wide.min(high).px(),
                (Axis::Horizontal, LenReq::FitContent(space)) => wide.px().min(space),
                (Axis::Horizontal, LenReq::MaxContent) => wide.px(),
            };
        }
        match (axis, len_req) {
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            // It widens no panel it stands in.
            (Axis::Horizontal, LenReq::MinContent) => Length::ZERO,
            (Axis::Horizontal, LenReq::MaxContent) => WIDTH.px(),
            (Axis::Vertical, _) => {
                let width = cross_length.map_or(WIDTH, |width| width.get());
                (width * self.ratio).round().px()
            }
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.set_clip_path(size.to_rect());
    }

    // The layout knows no display scale: the size is given once placed.
    fn compose(&mut self, ctx: &mut ComposeCtx<'_>) {
        let scale = ctx.scale_factor();
        let size = ctx.content_box().size();
        // Built, but its panel has no width yet: not placed.
        if size.is_zero_area() || self.still.is_some() {
            return;
        }
        let pixels = [size.width, size.height].map(|side| (side * scale).round().max(1.0) as u32);
        if self.given != Some((pixels, scale)) {
            self.given = Some((pixels, scale));
            let [r, g, b] = GROUND.to_rgba8().to_u8_array()[..3] else {
                return;
            };
            ctx.submit_action::<Done>(self.now(PictureDo::Size {
                size: pixels,
                scale,
                behind: [r, g, b],
            }));
        }
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let rect = ctx.content_box();
        painter.fill(rect, GROUND).draw();
        let (Some(brush), Some(image)) = (&self.brush, &self.image) else {
            return;
        };
        // Stretched to the whole place, each side by its own factor: the frames of a drag have
        // fewer pixels, the first ones after a change of size other sides.
        let map = Affine::scale_non_uniform(
            rect.width() / f64::from(image.width()),
            rect.height() / f64::from(image.height()),
        );
        painter.fill(rect, brush).brush_transform(Some(map)).draw();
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
        trace_span!("PictureView", id = id.trace())
    }
}
